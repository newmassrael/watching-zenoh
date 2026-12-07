// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's link over a byte stream (TCP), written once for every stack that has BSD-style
//! sockets under a cooperative loop, as `udp_link` is for datagrams.
//!
//! A platform supplies a [`StreamDial`], which opens a connection, and the [`StreamSocket`] it
//! yields: write, wait, read what is queued. Everything above the socket is here:
//! [`StreamFlow`] is the stream flow of the one link body every stack opens
//! (`crate::link_body::LinkBody`), which answers the session's outbound [`BoxedLinkDriver`] and
//! the drive loop's [`SessionDatagramLink`] over one connection through it.
//!
//! ## The framing
//!
//! A stream keeps no message boundaries, so zenoh writes every batch behind its length, a
//! little-endian `u16` counted inside the batch size ([`STREAM_BATCH_LENGTH_BYTES`]). The receive
//! gathers what the socket has into the driver's buffer and hands the session one whole batch at a
//! time, where the buffer holds it, and leaves it there until the next receive; the bytes of the
//! next batch, however the stream cut them, stay behind it, and are moved to the front of the
//! buffer only when the stream must be read for the rest of one.
//! The send writes the length into the headroom the driver asked the session to leave in front of
//! the frame, so length and batch leave in one write from the slot the session encoded into.
//! That is [`StreamFraming::LengthPrefix`]; a protocol that frames its messages itself (a
//! WebSocket) runs the same driver under a [`StreamFraming`] of its own.
//!
//! ## What the stream does not take
//!
//! No call waits for the stream to take bytes. A send writes what the stream takes now, and the
//! part of a frame it did not take is owed in the frame's slot and written by the next step that
//! finds the stream room (a send, a question of room, the loop's service); a question of room
//! answers at once, from the slots the link has left. A send is made under the session's holds of
//! its link (the conduit's lock, the face's send place, the link's send half), and the read that
//! steps the link takes them too to answer its peer: a send that waited there for its peer to read
//! would keep the read from reading, and two peers so held would wait on each other. zenoh-pico's
//! link write waits in its socket's send under its transmit lock, and its read waits behind it; a
//! message that may not be dropped and finds no slot here is the sender's to wait for, with none of
//! those holds, and never the link's.
//!
//! ## The end of the stream
//!
//! A datagram link has no connection to lose; this one does. A stream the peer closed, a read
//! that failed, or a length the buffer cannot hold (a batch larger than the one negotiated: the
//! tokio stream reader reads that as the peer's end too) ends the link: the receive stops and
//! [`SessionDatagramLink::lost`] says so, after everything that arrived before the end has been
//! handed over, and the loop tells the session.

use core::cell::{Cell, RefCell};
use core::ffi::c_int;
use core::fmt::Debug;
use core::mem::MaybeUninit;
use core::net::{IpAddr, SocketAddr};

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use alloc::vec;

use wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES;
use wz_session_core::link::{
    LinkDropCause, LinkEnds, LinkRoom, LinkSendOutcome, LostCause, RoomAnswer, RoomWait, TxLent,
    TxSlot, DEFAULT_LINK_MTU, SESSION_TX_SLOTS, STREAM_BATCH_LENGTH_BYTES,
};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;

use crate::atomic::{AtomicU8, Ordering};
use crate::erased_socket::{ErasedSocket, HoldsSocket, SocketFault};
use crate::link_storage::{RxRegion, TxRegion};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::session_drive::WaitOn;
use crate::session_drive::{LinkProto, PostedRead};
use crate::udp_link::{ends_fit, SERVICE_WAIT_MS};
use wz_session_core::transport_refusal::LinkOpenError;
// The traits the docs name: a flow answers them through the link body it is a variant of.
#[cfg(doc)]
use crate::session_drive::SessionDatagramLink;
#[cfg(doc)]
use wz_session_core::link::BoxedLinkDriver;

use wz_session_core::byte_cells::CellFlag;
use wz_session_core::byte_cells::CountCell;
#[cfg(feature = "transport-lowlatency")]
use wz_session_core::runtime_cell::FlagCell;

/// The receive buffer of a link that takes the largest batch zenoh can negotiate: its length and
/// the batch behind it.
pub const STREAM_RX_CAPACITY: usize = u16::MAX as usize + STREAM_BATCH_LENGTH_BYTES;

/// A wall clock: the seconds and nanoseconds since the Unix epoch, `None` when it reads no time.
/// What a stream that closes at a date reads the date against ([`StreamSocket::expiry_left_ms`]):
/// the clock its certificates' dates were verified on, which is not the session's, a monotonic
/// one that a date set on the host does not move.
pub type WallClock = fn() -> Option<(u64, u32)>;

/// How long, in milliseconds, until `wall` reads the Unix second `at_unix`: 0 once it does, so
/// the instant itself is past, as upstream zenoh judges a chain expired
/// (`io/zenoh-link-commons/src/tls.rs` @ `if wakeup_time <= now {`). Never less than what is
/// left: the clock's reading is cut to its millisecond. A clock that reads no time answers
/// `u64::MAX`, which whoever asks reads as "ask again".
pub fn ms_until_unix(at_unix: u64, wall: WallClock) -> u64 {
    match wall() {
        Some((secs, nanos)) => {
            let now_ms = secs
                .saturating_mul(1_000)
                .saturating_add(u64::from(nanos / 1_000_000));
            at_unix.saturating_mul(1_000).saturating_sub(now_ms)
        }
        None => u64::MAX,
    }
}

/// One connected byte stream, IPv4 or IPv6: a platform's TCP socket, or a channel over one. A
/// link's read and a send on it may reach the stream from two threads at once (a session's read
/// task beside a thread that publishes), and each half is serialized: [`Self::try_read`] is made
/// by the link's receive, one at a time, and [`Self::write`] by the holder of the link's send half
/// (`TxHalf`), one at a time, while the waits ([`Self::wait_readable`], [`Self::wait_writable`])
/// may come beside either. So a stream takes a read beside a write, and what it keeps that both
/// reach (a secure channel's session) it guards itself, never across a wait on the connection,
/// which would keep the other half from the progress that wait is for. [`Self::connected`] has
/// the stream to itself. How the stream came to be connected is a
/// [`StreamDial`]'s to say, so a stream that needs more than an address to open (a secure channel
/// needs its identity and its peer's) is a stream like any other here.
pub trait StreamSocket: Sized {
    /// Why a call failed, as the platform reports it. `Copy`, because the driver keeps the last
    /// failure for the deploy to report.
    type Error: Copy + Debug;

    /// What a link ended by `error` lost its link for: the host's own number for it, where the
    /// stream has one ([`LostCause::OsError`]), or what the stack under it said
    /// ([`LostCause::Stated`]). The provided form gives no number.
    fn lost_cause_of(error: &Self::Error) -> LostCause {
        let _ = error;
        LostCause::OsError(0)
    }

    /// The two ends of the connection, in the form the kind of link it is names them
    /// ([`StreamEnds`]): a connection over IP by its protocol and its two addresses and ports, a
    /// secure channel over one by the connection's addresses under its own protocol, a link over
    /// named FIFOs by the two FIFOs. What the link reports of its ends and of itself is read off
    /// them, and whether the rows of the build name them.
    fn ends(&self) -> StreamEnds<'_>;

    /// Name to `each` the NICs that hold `address`, this stream's own end, as the stack the
    /// stream lives in knows them, and answer whether the stack could say: asked once, when the
    /// link over the stream is made, for the subject the link reports (`link-interfaces`). A
    /// stack that answers `true` and names none says no NIC holds the address; `false` is
    /// undetermined, which a rule narrowed by `interfaces` reads as matching. A stream over
    /// another names its own's answer. The provided answer is `false`.
    fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        let _ = (address, each);
        false
    }

    /// Whether [`Self::write`] returns without waiting for the stream to take its bytes, as a
    /// non-blocking write does. A link over such a stream is not asked for room before every
    /// frame: a write taken whole says the stream had room, and only one it did not take whole
    /// makes the next frame ask ([`Self::wait_writable`]). A stream whose write waits is asked
    /// before every frame, its write saying nothing of the room left.
    const WRITES_NOW: bool = false;

    /// Write `bytes`, in order, as far as the stream takes them: how many it took. A stream that
    /// writes without waiting ([`Self::WRITES_NOW`]) takes what it has room for, `0` when
    /// it has none and fewer than all when it has some; one that does not returns once it has
    /// taken them all.
    fn write(&self, bytes: &[u8]) -> Result<usize, Self::Error>;

    /// [`Self::write`] of a frame the session sends at the priority `lane`: a connection that
    /// carries each priority apart (a QUIC link's stream per priority) writes it where that
    /// priority goes. The link hands each frame over whole, its rest after a write that took part
    /// of it, and the frames of one lane in the order the session sent them. The provided form is
    /// the one stream's write.
    #[cfg(feature = "quic")]
    fn write_lane(&self, bytes: &[u8], lane: Priority) -> Result<usize, Self::Error> {
        let _ = lane;
        self.write(bytes)
    }

    /// The longest best-effort frame the connection carries apart from its streams, each on a
    /// datagram of its own with no length before it ([`Self::send_apart`]), `None` for one that
    /// carries every frame on its streams: a QUIC connection whose handshake agreed on the
    /// datagram companion (`zenoh-mr`, `zenoh-ms-mr`) answers the size both ends batch to. The
    /// link then sizes, writes and keeps alive its best-effort frames by it. Fixed once the
    /// connection is made. The provided form carries none.
    #[cfg(feature = "quic")]
    fn apart_mtu(&self) -> Option<usize> {
        None
    }

    /// Send `frame`, a best-effort batch whole, on a datagram of its own: `true` once the
    /// connection took it, `false` for one it cannot carry (longer than the path takes now),
    /// which is lost as a best-effort frame may be. A failure ends the link, as upstream ends the
    /// pair on its companion's failed write. Asked only of a connection that carries frames apart
    /// ([`Self::apart_mtu`]); the provided form takes none.
    #[cfg(feature = "quic")]
    fn send_apart(&self, frame: &[u8]) -> Result<bool, Self::Error> {
        let _ = frame;
        Ok(false)
    }

    /// Whether the connection carries every frame apart, of either class, and has no stream to
    /// carry one on: a QUIC connection of datagrams alone, as upstream's link of QUIC datagrams
    /// writes each frame on a datagram of its own. Its [`Self::apart_mtu`] then bounds every
    /// frame. Fixed once the connection is made. The provided form carries frames on its stream.
    #[cfg(feature = "quic")]
    fn apart_only(&self) -> bool {
        false
    }

    /// How long ago, in milliseconds, the connection last took a frame of [`Self::send_apart`],
    /// `None` before the first: the companion's last word, which the session keeps alive by its
    /// own clock since the peer leases it apart. The provided form never sent one.
    #[cfg(feature = "quic")]
    fn ms_since_apart(&self) -> Option<u64> {
        None
    }

    /// Write every byte of `bytes`, waiting for room whenever the stream takes none: for a writer
    /// that has nowhere to keep what a write leaves (a secure channel's records over the stream).
    /// A link keeps the rest of a frame itself and never waits here.
    fn write_all(&self, bytes: &[u8]) -> Result<(), Self::Error> {
        let mut rest = bytes;
        while !rest.is_empty() {
            let taken = self.write(rest)?;
            if taken == 0 {
                self.wait_writable(SERVICE_WAIT_US);
            }
            rest = rest.get(taken..).unwrap_or_default();
        }
        Ok(())
    }

    /// Block until bytes are queued or `timeout_ms` has passed, and return at once when some
    /// already are. A failed wait is the same as a quiet socket here: the read that follows
    /// reports the error.
    fn wait_readable(&self, timeout_ms: c_int);

    /// Wait up to `timeout_us` microseconds for the stack to take more bytes: whether it will (or
    /// the stream has failed, which the write that follows reports) or still would not when the
    /// time is up, and how long the wait took in microseconds. This is the link's room: zenoh's
    /// queue that has no batch for a message within its deadline, here a stream whose peer has
    /// not read what it was sent. The time is what a question of the link's room reports it
    /// spent, so a sender that keeps one deadline across several questions keeps the right one;
    /// a stream with no clock counts room found as found at once and none as the whole wait.
    ///
    /// A stream that cannot tell answers room at once, and a send to it waits in the write.
    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        let _ = timeout_us;
        (true, 0)
    }

    /// Have the stream answer room ([`Self::wait_writable`]) only while it can take `bytes`
    /// more: the most one frame of its link takes, which the link learns once its session has
    /// negotiated its batch (`BoxedLinkDriver::shape_tx_queue`), as a socket's send low-water
    /// mark (`SO_SNDLOWAT`) is the room its writability asks for. A stream whose room its
    /// platform answers keeps nothing, the provided form.
    fn set_send_low_water(&self, bytes: usize) {
        let _ = bytes;
    }

    /// Read what is queued into `buf` without blocking: `Ok(Some(n))` for `n` bytes, `Ok(Some(0))`
    /// when the peer has closed the stream, `Ok(None)` when nothing is queued.
    fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, Self::Error>;

    /// Whether a read of this stream by its link is posted into the buffer it is given and
    /// completes there after the call returns, as a socket on a completion port does
    /// (docs/win-budget/win-io-structure.md section 4.1), in place of a read of what is queued:
    /// the link then reads through [`Self::read_posted`], keeps its buffer where it is while a read
    /// is posted ([`Self::posted_read`]), and takes a completed read as input it holds. The
    /// provided answer is no; a build whose streams all answer so leaves out the `posted-reads`
    /// feature and compiles none of it, and such a build refuses a stream that says yes.
    ///
    /// A stack whose streams say so lends its links receive buffers that lie apart from the link
    /// (a table's, the heap's), so that no move of the link moves the bytes a posted read writes.
    const COMPLETES_INTO_BUFFER: bool = false;

    /// Take what a read posted into `buf` completed with, or post one: `Ok(Some(n))` for `n`
    /// bytes at the front of `buf` (a read that completed, in the call that posted it or since),
    /// `Ok(Some(0))` when the peer has closed the stream, `Ok(None)` while a read of `buf` is
    /// posted and has not completed. A call that answers otherwise leaves no read posted: the next
    /// call posts the next one. Asked only of a stream that completes into the buffer
    /// ([`Self::COMPLETES_INTO_BUFFER`]); the provided form is [`Self::try_read`].
    ///
    /// # Safety
    ///
    /// After a call that answers `Ok(None)`, the stream may write `buf` until a later call
    /// answers otherwise or the stream is dropped. Until then the caller hands the next call the
    /// same `buf`, the same address and length, reads and writes none of its bytes, keeps them
    /// where they lie and lets them go only after the stream is dropped; the stream's drop ends a
    /// read still posted before it returns.
    unsafe fn read_posted(&self, buf: &mut [u8]) -> Result<Option<usize>, Self::Error> {
        self.try_read(buf)
    }

    /// Where the read the stream last posted ([`Self::read_posted`]) stands. The provided answer
    /// is that none is, which a stream whose reads complete in the call answers always.
    fn posted_read(&self) -> PostedRead {
        PostedRead::None
    }

    /// Whether a connection begun without waiting ([`StreamDial::dial_started`]) has been made:
    /// `Ok(true)` once it carries bytes, `Ok(false)` while it is still being made, the failure once
    /// the other end or the stack refused it. Asked without waiting. Once made, the stream is read
    /// and written as a dialled one is and names its two ends as they are. A stream whose dial
    /// waited is made from the start.
    fn connected(&mut self) -> Result<bool, Self::Error> {
        Ok(true)
    }

    /// End the connection in both directions. The peer reads the end of the stream.
    fn shutdown(&self);

    /// The zid of the key the peer proved when the stream was opened, for a stream that is a
    /// secure channel (decision D1); `None` for a plain connection, which proves nobody.
    fn peer_credential_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        None
    }

    /// How long, in milliseconds, until the certificate chain the peer presented is no longer
    /// valid, on the wall clock the stream was given to read that date against
    /// ([`ms_until_unix`]): 0 once it has expired. `None`, the provided form, for a stream that
    /// closes at no date: a plain connection, a secure channel that was not told to close at its
    /// peer's expiry, and one whose peer presented no chain. The session of a link over the
    /// stream asks it when the last answer has run out, never more than
    /// `session_drive::EXPIRY_LOOK_MAX_MS` apart, and ends the link at 0.
    fn expiry_left_ms(&self) -> Option<u64> {
        None
    }

    /// What a thread other than the link's waits on for this stream's input
    /// ([`SessionDatagramLink::input_wait`]); `None` when the platform gives none, and then a
    /// link over the stream waits in its own loop whatever it was asked. A stream that holds
    /// input of its own the wait does not see (a secure channel's records) tells of it in
    /// [`Self::holds_unread`].
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn input_wait(&self) -> Option<WaitOn> {
        None
    }

    /// Whether the stream holds input it took off what it reads and no read has taken yet, where
    /// no wait on [`Self::input_wait`] finds it: a secure channel's records the stream below
    /// delivered and its session did not open, or bytes it opened. A link whose owner waits on
    /// the stream reads it without a wait then, in a build that asks (`secure-stream`, which a
    /// crate that makes such a stream turns on). The provided form holds none.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn holds_unread(&self) -> bool {
        false
    }

    /// What a thread other than the link's waits on for room on this stream
    /// ([`SessionDatagramLink::room_wait`]): the stream's own handle, a value a wait copies. By
    /// default the handle [`Self::input_wait`] names, since a handle names the stream and the wait
    /// made on it ([`crate::session_drive::LinkWaits::wait_room`]) asks for room; a stream that
    /// withholds its input's handle (a secure channel) names its room apart. `None` when the
    /// platform gives none, and then a sender that finds the session held waits for it.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn room_wait(&self) -> Option<WaitOn> {
        self.input_wait()
    }

    /// How long, in milliseconds and rounded up, until the stream is to be read whatever comes in:
    /// a stream over a protocol with timers of its own (a QUIC connection's acknowledgement, loss
    /// and idle timers) runs them in its calls, so an owner that waits on its input
    /// ([`Self::input_wait`]) ends its wait by then. `None`, the provided form, for a stream that
    /// has no timer, which input alone wakes.
    #[cfg(all(feature = "quic", not(feature = "session-slot")))]
    fn step_due_ms(&self) -> Option<u64> {
        None
    }
}

/// Who a dial reaches besides the address it connects to: the endpoint whose dial it is, as the
/// session's row of endpoints wrote it, and through it the host name that endpoint names. A dial
/// of one of a host's addresses is still a dial of that host, so a secure channel checks the
/// server's certificate against the name written and sends it, as zenoh-pico's does with the host
/// of its locator (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @
/// `mbedret = mbedtls_ssl_set_hostname(&sock->_tls_ctx->_ssl, hostname);`), and finds the
/// material of the endpoint and not of whichever endpoint shares its address.
///
/// The row is the endpoint's identity among the session's own: the text a row holds is what the
/// link reads, and two endpoints the config states apart (two locators that differ only in the
/// config a link's material was read from) can hold one text, each with material of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DialPeer<'a> {
    endpoint: &'a str,
    row: Option<usize>,
}

impl<'a> DialPeer<'a> {
    /// A dial no endpoint of a session names: a link opened at an address alone.
    pub const NONE: DialPeer<'static> = DialPeer {
        endpoint: "",
        row: None,
    };

    /// The dial of `endpoint`, which no row of the session's own endpoints holds: one the
    /// session was handed apart from its config, or found.
    pub const fn of(endpoint: &'a str) -> Self {
        Self {
            endpoint,
            row: None,
        }
    }

    /// The dial of the session's own endpoint in `row` of those it dials, whose text is
    /// `endpoint`.
    pub const fn in_row(endpoint: &'a str, row: usize) -> Self {
        Self {
            endpoint,
            row: Some(row),
        }
    }

    /// The endpoint dialled; empty for [`Self::NONE`].
    pub fn endpoint(&self) -> &'a str {
        self.endpoint
    }

    /// The row of the session's own endpoints the dial is of; `None` for one no row holds.
    pub fn row(&self) -> Option<usize> {
        self.row
    }

    /// The host name the endpoint names, read as the dial reads it for the resolver
    /// (`crate::locator_text::dial_host_name`): `None` for an endpoint that names an address, so
    /// a dial of it checks the address it connects to.
    pub fn host_name(&self) -> Option<&'a str> {
        crate::locator_text::dial_host_name(self.endpoint)
    }
}

/// The two buffers `endpoint`'s config span states for its stream (`stream-socket-buffers`): what a
/// dial that sizes its socket lays over its link kind's, and what one that does not refuses. The
/// reader of an endpoint's text refused a value the grammar refuses as the text naming no link, so
/// one met here is refused as a key no dial applies.
#[cfg(feature = "stream-socket-buffers")]
pub fn endpoint_buffers(
    endpoint: &str,
) -> Result<wz_session_core::locator_grammar::StreamBuffers, LinkOpenError> {
    let config = wz_session_core::endpoint::read_endpoint(endpoint).config;
    wz_session_core::locator_grammar::stream_buffers(config).map_err(|_| LinkOpenError::Unsupported)
}

/// [`LinkOpenError::Unsupported`] for `endpoint` where it states a buffer of its stream
/// ([`endpoint_buffers`]): the answer of a stack, a dial or a listener that sizes no socket, so none
/// opens a link and leaves a key the endpoint states unapplied.
#[cfg(feature = "stream-socket-buffers")]
pub fn refuse_stated_buffers(endpoint: &str) -> Result<(), LinkOpenError> {
    match endpoint_buffers(endpoint)? {
        wz_session_core::locator_grammar::StreamBuffers::NONE => Ok(()),
        _ => Err(LinkOpenError::Unsupported),
    }
}

/// How a stack opens the connected streams its `tcp/` links run over: a value the stack holds,
/// so whatever a dial needs besides the address (a secure channel's identity, its context
/// table) is the dial's, and the stack and the link stay written once.
pub trait StreamDial {
    /// The stream a dial yields.
    type Stream: StreamSocket;

    /// The listener [`Self::listen`] hands back, held by value where the session keeps its
    /// ports, so a port listened on after the open takes nothing of the heap. A dial that never
    /// listens names [`NoListen`].
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    type Listener: StreamListen<Stream = Self::Stream>;

    /// Connect to `to`, over a socket of its family, blocking until the stream can carry a
    /// session or the dial has failed: [`LinkOpenError::Refused`] when the other end did not take
    /// it, [`LinkOpenError::Exhausted`] when the platform had no socket to give,
    /// [`LinkOpenError::Unsupported`] when it has no socket of that family at all.
    fn dial(&self, to: SocketAddr) -> Result<Self::Stream, LinkOpenError>;

    /// Begin a connection to `to` without waiting for it to be made: the stream, whose
    /// [`StreamSocket::connected`] tells when it is, so whoever holds a session is not held by
    /// a connect the other end is slow to answer or to refuse. A dial that cannot begin one
    /// without waiting makes it here, as [`Self::dial`] does, and its stream is made from the start.
    fn dial_started(&self, to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
        self.dial(to)
    }

    /// [`Self::dial`] of `to` as one address of `peer`, the endpoint the stack dials: what the
    /// stack calls for every stream it dials. A stream that names no peer of its own (a plain
    /// connection) is the dial of the address; a secure channel checks the server by the host
    /// `peer` names, and takes the material of that endpoint. A dial that sizes no socket refuses
    /// an endpoint that states a buffer (`stream-socket-buffers`, [`refuse_stated_buffers`]).
    fn dial_for(&self, to: SocketAddr, peer: DialPeer<'_>) -> Result<Self::Stream, LinkOpenError> {
        #[cfg(feature = "stream-socket-buffers")]
        refuse_stated_buffers(peer.endpoint())?;
        #[cfg(not(feature = "stream-socket-buffers"))]
        let _ = peer;
        self.dial(to)
    }

    /// [`Self::dial_started`] of `to` as one address of `peer`, as [`Self::dial_for`] is.
    fn dial_started_for(
        &self,
        to: SocketAddr,
        peer: DialPeer<'_>,
    ) -> Result<Self::Stream, LinkOpenError> {
        #[cfg(feature = "stream-socket-buffers")]
        refuse_stated_buffers(peer.endpoint())?;
        #[cfg(not(feature = "stream-socket-buffers"))]
        let _ = peer;
        self.dial_started(to)
    }

    /// Whether the dial opens streams at all. A stack asks before it claims any buffer, so a
    /// protocol it does not carry is [`LinkOpenError::Unsupported`] (permanent) and never
    /// [`LinkOpenError::Exhausted`] (retried) when its tables happen to be full.
    const CARRIED: bool = true;

    /// Whether the dial connects to an IPv6 end: `false` on a stack built without IPv6, whose
    /// dial of one is [`LinkOpenError::Unsupported`]. The datagram twin is
    /// `DatagramSocket::IPV6`, and a stack's own answer is the union of its protocols'.
    const IPV6: bool = true;

    /// Listen on `at` (port 0: the platform picks one, read back with [`StreamListen::local`])
    /// for the connections of the protocol this dial opens. A stack that listens overrides it;
    /// the answer of one that does not is [`LinkOpenError::Unsupported`], as a dial it does not
    /// carry is.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn listen(&self, at: SocketAddr) -> Result<Self::Listener, LinkOpenError> {
        let _ = at;
        Err(LinkOpenError::Unsupported)
    }

    /// [`Self::listen`] on `at` for `endpoint`, the text the session listens on: what the stack
    /// calls for every port it listens on, as [`Self::dial_for`] is for a dial. A listener that
    /// sizes no socket refuses an endpoint that states a buffer (`stream-socket-buffers`).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn listen_for(&self, at: SocketAddr, endpoint: &str) -> Result<Self::Listener, LinkOpenError> {
        #[cfg(feature = "stream-socket-buffers")]
        refuse_stated_buffers(endpoint)?;
        #[cfg(not(feature = "stream-socket-buffers"))]
        let _ = endpoint;
        self.listen(at)
    }
}

/// How a stack takes the connections that arrive on a port it listens on: the other half of
/// [`StreamDial`], and for the same reason a value the stack holds. What it yields is a
/// [`StreamSocket`] like a dial's, because a connection is the same thing from either end: the
/// [`StreamFlow`] over it has no binding to make, since "the peer is the other end of the
/// connection", so nothing above the socket knows which end opened it.
pub trait StreamListen {
    /// The stream an accept yields.
    type Stream: StreamSocket;

    /// The address and port the listener is bound to.
    fn local(&self) -> SocketAddr;

    /// The connection waiting on the listener, taken without blocking: `Ok(None)` when none waits
    /// (or when the one that did gave up before it was taken, which leaves nothing to take).
    /// [`LinkOpenError::Exhausted`] when the platform had no descriptor to give it: the
    /// connection stays queued and the next call tries again. [`LinkOpenError::Unsupported`]
    /// when the listener itself is broken, which no later call mends.
    fn accept(&self) -> Result<Option<Self::Stream>, LinkOpenError>;

    /// What a thread other than the one that accepts waits on for a connection
    /// ([`StreamSocket::input_wait`] is the stream's): ready when a connection is queued.
    /// `None` when the platform gives none, and then the owner looks for a connection at a pace
    /// of its own.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn input_wait(&self) -> Option<WaitOn> {
        None
    }

    /// How long, in milliseconds and rounded up, until the listener is to be asked for a
    /// connection whatever comes in: a listener over a protocol with timers of its own (a QUIC
    /// endpoint, which sends a handshake's lost flight again when its timer comes due) runs them
    /// in its calls, so an owner that waits on its input ([`Self::input_wait`]) ends its wait by
    /// then. `None`, the provided form, for a listener that input alone wakes.
    #[cfg(all(feature = "quic", not(feature = "session-slot")))]
    fn step_due_ms(&self) -> Option<u64> {
        None
    }

    /// Whether a connection lies on the listener only while its wait ([`Self::input_wait`])
    /// finds it ready, as a port's is asked for (`LinkListener::asked_when_ready`): `true`, the
    /// provided form, for a listener whose accept takes what a queue holds. One whose accept has
    /// work of its own under way at times (a secure channel's handshake, a QUIC endpoint's)
    /// answers `false` while it has. Only a build with such a listener asks (`secure-stream`):
    /// every listener of one other is asked once its wait found it ready.
    #[cfg(feature = "secure-stream")]
    fn asked_when_ready(&self) -> bool {
        true
    }

    /// Wake `waker` from now on whenever the listener's work moves where no wait on its input
    /// finds it (`LinkListener::wake_on_progress`). The provided form keeps nothing.
    #[cfg(feature = "secure-stream")]
    fn wake_on_progress(&self, waker: &core::task::Waker) {
        let _ = waker;
    }

    /// Whether the listener's wait ([`Self::input_wait`]) ends for room as well as for input
    /// (`LinkListener::waits_for_room`): a handshake under way whose flight the stream below had
    /// no room for. The provided form waits for input alone.
    #[cfg(feature = "secure-stream")]
    fn waits_for_room(&self) -> bool {
        false
    }
}

/// A boxed listener is a listener, so a provider that wraps the one a [`StreamDial::listen`] hands
/// back (a secure channel's handshake runs between the accept and the link) names it by trait and
/// not by the platform's own type.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<L: StreamListen + ?Sized> StreamListen for alloc::boxed::Box<L> {
    type Stream = L::Stream;

    fn local(&self) -> SocketAddr {
        (**self).local()
    }

    fn accept(&self) -> Result<Option<Self::Stream>, LinkOpenError> {
        (**self).accept()
    }

    fn input_wait(&self) -> Option<WaitOn> {
        (**self).input_wait()
    }

    #[cfg(all(feature = "quic", not(feature = "session-slot")))]
    fn step_due_ms(&self) -> Option<u64> {
        (**self).step_due_ms()
    }

    #[cfg(feature = "secure-stream")]
    fn asked_when_ready(&self) -> bool {
        (**self).asked_when_ready()
    }

    #[cfg(feature = "secure-stream")]
    fn wake_on_progress(&self, waker: &core::task::Waker) {
        (**self).wake_on_progress(waker);
    }

    #[cfg(feature = "secure-stream")]
    fn waits_for_room(&self) -> bool {
        (**self).waits_for_room()
    }
}

/// Whether a stream link over `stream` names both its ends in the rows of the build
/// ([`StreamEnds::fit`]), asked of the stream before a link is made over it.
pub fn stream_ends_fit<S: StreamSocket>(stream: &S) -> bool {
    stream.ends().fit()
}

/// The family of a connected socket a stream link runs over besides IP's: the scheme its ends
/// are written under and the kind of link it reports.
#[cfg(any(feature = "unixsock-stream", feature = "vsock"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SockFamily {
    /// A Unix-domain stream socket on this host (`unixsock-stream/`).
    #[cfg(feature = "unixsock-stream")]
    UnixsockStream,
    /// A vsock socket (`vsock/`).
    #[cfg(feature = "vsock")]
    Vsock,
}

#[cfg(any(feature = "unixsock-stream", feature = "vsock"))]
impl SockFamily {
    /// The kind of link a socket of the family carries.
    pub const fn kind(self) -> wz_session_core::link::LinkKind {
        match self {
            #[cfg(feature = "unixsock-stream")]
            Self::UnixsockStream => wz_session_core::link::LinkKind::UnixsockStream,
            #[cfg(feature = "vsock")]
            Self::Vsock => wz_session_core::link::LinkKind::Vsock,
        }
    }

    /// The scheme the ends of the family's links are written under.
    pub const fn scheme(self) -> &'static str {
        match self {
            #[cfg(feature = "unixsock-stream")]
            Self::UnixsockStream => crate::session_drive::UNIXSOCK_STREAM_SCHEME,
            #[cfg(feature = "vsock")]
            Self::Vsock => crate::session_drive::VSOCK_SCHEME,
        }
    }

    /// What a link of the family reports of itself to a connectivity plane: its kind, on no
    /// interface this engine names.
    #[cfg(feature = "alloc")]
    pub fn subject(self) -> &'static wz_session_core::link::LinkSubject {
        use wz_session_core::link::{LinkKind, LinkSubject};
        match self {
            #[cfg(feature = "unixsock-stream")]
            Self::UnixsockStream => {
                static UNIXSOCK: LinkSubject = LinkSubject {
                    kind: Some(LinkKind::UnixsockStream),
                    ..LinkSubject::UNKNOWN
                };
                &UNIXSOCK
            }
            #[cfg(feature = "vsock")]
            Self::Vsock => {
                static VSOCK: LinkSubject = LinkSubject {
                    kind: Some(LinkKind::Vsock),
                    ..LinkSubject::UNKNOWN
                };
                &VSOCK
            }
        }
    }

    /// The NICs a link of the family states it sits on, which no stack is asked for: none for a
    /// Unix socket, and upstream's pseudo-interface for a vsock
    /// (`io/zenoh-links/zenoh-link-vsock/src/unicast.rs` @ `vec!["vsock".to_string()]`).
    #[cfg(feature = "link-interfaces")]
    fn interfaces(self) -> alloc::vec::Vec<alloc::string::String> {
        match self {
            #[cfg(feature = "unixsock-stream")]
            Self::UnixsockStream => alloc::vec::Vec::new(),
            #[cfg(feature = "vsock")]
            Self::Vsock => alloc::vec::Vec::from([alloc::string::String::from("vsock")]),
        }
    }
}

/// The two ends of a connected stream, each kind of link in the form its locators take: the
/// branches of [`Locator`](crate::session_drive::Locator) a stream link can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamEnds<'a> {
    /// A connection over IP: the protocol the link speaks over it (`tcp/`, or `tls/` for a
    /// secure channel), this end's address and port, then the peer's.
    Ip {
        /// The protocol the link speaks.
        proto: LinkProto,
        /// This end's address and port.
        local: SocketAddr,
        /// The other end's.
        peer: SocketAddr,
    },
    /// A link over a pair of named FIFOs: the FIFO this end reads, then the one it writes, as
    /// upstream names a unixpipe link's two ends
    /// (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @ `dedicated_donlink_path`).
    #[cfg(feature = "unixpipe")]
    Unixpipe {
        /// The FIFO this end reads.
        local: &'a str,
        /// The FIFO this end writes.
        peer: &'a str,
    },
    /// A link over a connected socket of a family other than IP's: the family, then this end's
    /// name and the peer's, each the text its locator is written with after the family's scheme,
    /// as upstream names a unixsock-stream link's two ends
    /// (`io/zenoh-links/zenoh-link-unixsock_stream/src/unicast.rs`
    /// @ `fn new(socket: UnixStream, src_path: &str, dst_path: &str) -> LinkUnicastUnixSocketStream {`).
    #[cfg(any(feature = "unixsock-stream", feature = "vsock"))]
    Socket {
        /// The socket's family.
        family: SockFamily,
        /// This end's name.
        local: &'a str,
        /// The peer's.
        peer: &'a str,
    },
    /// A QUIC connection: this end's address and port, then the peer's, and whether it carries
    /// its frames on its datagrams alone. Its locators are written under `quic/`
    /// (`crate::session_drive::quic_ends`): a streamed link's with no keys, as upstream writes a
    /// QUIC link's ends, the streams a link offers being its dial's and its listener's; a link of
    /// datagrams writes `rel=0`, as upstream's link of datagrams writes its own.
    #[cfg(feature = "quic")]
    Quic {
        /// This end's address and port.
        local: SocketAddr,
        /// The other end's.
        peer: SocketAddr,
        /// Whether the connection carries its frames on its datagrams alone.
        datagrams: bool,
    },
    /// No value: it holds the lifetime of the branches a build without them does not carry.
    #[cfg(not(any(feature = "unixpipe", feature = "unixsock-stream", feature = "vsock")))]
    #[doc(hidden)]
    Never(core::convert::Infallible, core::marker::PhantomData<&'a ()>),
}

impl<'a> StreamEnds<'a> {
    /// The ends as the link reports them, lent as they are: a reader that reports the link
    /// writes its locators.
    pub fn link_ends(self) -> LinkEnds<'a> {
        match self {
            Self::Ip { proto, local, peer } => LinkEnds::ip(proto.kind(), local, peer),
            #[cfg(feature = "unixpipe")]
            Self::Unixpipe { local, peer } => {
                LinkEnds::named(wz_session_core::link::LinkKind::Unixpipe, local, peer)
            }
            #[cfg(any(feature = "unixsock-stream", feature = "vsock"))]
            Self::Socket {
                family,
                local,
                peer,
            } => LinkEnds::named(family.kind(), local, peer),
            #[cfg(feature = "quic")]
            Self::Quic {
                local,
                peer,
                datagrams,
            } => crate::session_drive::quic_ends(datagrams, local, peer),
            #[cfg(not(any(feature = "unixpipe", feature = "unixsock-stream", feature = "vsock")))]
            Self::Never(never, _) => match never {},
        }
    }

    /// Whether the build names both ends where it keeps them: an IP end as [`ends_fit`] asks of
    /// the build's pair of locators, a FIFO by the length of its locator, `unixpipe/` and its
    /// path, which a face's row holds as text.
    pub fn fit(self) -> bool {
        match self {
            Self::Ip { proto, local, peer } => ends_fit(proto, local, peer),
            #[cfg(feature = "unixpipe")]
            Self::Unixpipe { local, peer } => [local, peer].into_iter().all(|path| {
                wz_session_core::locator_grammar::UNIXPIPE_SCHEME
                    .len()
                    .saturating_add(1)
                    .saturating_add(path.len())
                    <= wz_session_core::caps::MAX_LOCATOR_LEN
            }),
            #[cfg(any(feature = "unixsock-stream", feature = "vsock"))]
            Self::Socket {
                family,
                local,
                peer,
            } => [local, peer].into_iter().all(|name| {
                family
                    .scheme()
                    .len()
                    .saturating_add(1)
                    .saturating_add(name.len())
                    <= wz_session_core::caps::MAX_LOCATOR_LEN
            }),
            #[cfg(feature = "quic")]
            Self::Quic {
                local,
                peer,
                datagrams,
            } => crate::session_drive::quic_ends_fit(datagrams, local, peer),
            #[cfg(not(any(feature = "unixpipe", feature = "unixsock-stream", feature = "vsock")))]
            Self::Never(never, _) => match never {},
        }
    }

    /// This end's address and port and the peer's, for a connection over IP; `None` for ends of
    /// another kind.
    pub fn ip(self) -> Option<(SocketAddr, SocketAddr)> {
        match self {
            Self::Ip { local, peer, .. } => Some((local, peer)),
            #[cfg(feature = "unixpipe")]
            Self::Unixpipe { .. } => None,
            #[cfg(any(feature = "unixsock-stream", feature = "vsock"))]
            Self::Socket { .. } => None,
            #[cfg(feature = "quic")]
            Self::Quic { local, peer, .. } => Some((local, peer)),
            #[cfg(not(any(feature = "unixpipe", feature = "unixsock-stream", feature = "vsock")))]
            Self::Never(never, _) => match never {},
        }
    }

    /// The ends of a secure channel that speaks `proto` over a connection with these ends: an IP
    /// connection's two addresses under the channel's protocol; ends of another kind as they are.
    pub fn speaking(self, proto: LinkProto) -> Self {
        match self {
            Self::Ip { local, peer, .. } => Self::Ip { proto, local, peer },
            #[cfg(feature = "unixpipe")]
            unixpipe @ Self::Unixpipe { .. } => unixpipe,
            #[cfg(any(feature = "unixsock-stream", feature = "vsock"))]
            socket @ Self::Socket { .. } => socket,
            #[cfg(feature = "quic")]
            quic @ Self::Quic { .. } => quic,
            #[cfg(not(any(feature = "unixpipe", feature = "unixsock-stream", feature = "vsock")))]
            Self::Never(never, _) => match never {},
        }
    }

    /// The NICs a link over the stream sits on: for ends with an address, what `ask` names of
    /// this end's, `None` when it cannot say; for ends with none, what the family states.
    #[cfg(feature = "link-interfaces")]
    fn interfaces(
        self,
        ask: impl FnOnce(IpAddr, &mut dyn FnMut(&str)) -> bool,
    ) -> Option<alloc::vec::Vec<alloc::string::String>> {
        use crate::erased_socket::interface_names;
        match self {
            Self::Ip { local, .. } => interface_names(|each| ask(local.ip(), each)),
            // Upstream's unixpipe link states no NIC
            // (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @ `vec![]`).
            #[cfg(feature = "unixpipe")]
            Self::Unixpipe { .. } => Some(alloc::vec::Vec::new()),
            #[cfg(any(feature = "unixsock-stream", feature = "vsock"))]
            Self::Socket { family, .. } => Some(family.interfaces()),
            #[cfg(feature = "quic")]
            Self::Quic { local, .. } => interface_names(|each| ask(local.ip(), each)),
            #[cfg(not(any(feature = "unixpipe", feature = "unixsock-stream", feature = "vsock")))]
            Self::Never(never, _) => match never {},
        }
    }

    /// What a link over the stream reports of itself to a connectivity plane: its kind, which
    /// says whether it is streamed and how reliable.
    #[cfg(feature = "alloc")]
    pub fn subject(self) -> &'static wz_session_core::link::LinkSubject {
        match self {
            Self::Ip { proto, .. } => proto.subject(),
            #[cfg(feature = "unixpipe")]
            Self::Unixpipe { .. } => {
                use wz_session_core::link::{LinkKind, LinkSubject};
                static UNIXPIPE: LinkSubject = LinkSubject {
                    kind: Some(LinkKind::Unixpipe),
                    ..LinkSubject::UNKNOWN
                };
                &UNIXPIPE
            }
            #[cfg(any(feature = "unixsock-stream", feature = "vsock"))]
            Self::Socket { family, .. } => family.subject(),
            #[cfg(feature = "quic")]
            Self::Quic { datagrams, .. } => {
                use wz_session_core::link::{LinkKind, LinkSubject};
                static QUIC: LinkSubject = LinkSubject {
                    kind: Some(LinkKind::Quic),
                    ..LinkSubject::UNKNOWN
                };
                static QUIC_DATAGRAM: LinkSubject = LinkSubject {
                    kind: Some(LinkKind::QuicDatagram),
                    ..LinkSubject::UNKNOWN
                };
                if datagrams {
                    &QUIC_DATAGRAM
                } else {
                    &QUIC
                }
            }
            #[cfg(not(any(feature = "unixpipe", feature = "unixsock-stream", feature = "vsock")))]
            Self::Never(never, _) => match never {},
        }
    }
}

/// The link a stack holds over the connected `socket` in the place `P`, receiving into `rx` and
/// building its frames in `tx`.
pub fn link_over<S, P, C>(socket: S, rx: RxRegion<C>, tx: TxRegion<C>) -> StreamFlow<P, C>
where
    S: StreamSocket + 'static,
    C: CellFlag + HoldsSocket<S>,
{
    StreamFlow::framed(socket, rx, 0, tx, StreamFraming::LengthPrefix)
}

/// [`link_over`] written in `place`, where the link stays, and lent
/// ([`StreamFlow::framed_in`]).
pub fn link_over_in<S, P, C>(
    place: &mut MaybeUninit<StreamFlow<P, C>>,
    socket: S,
    rx: RxRegion<C>,
    tx: TxRegion<C>,
) -> &mut StreamFlow<P, C>
where
    S: StreamSocket + 'static,
    C: CellFlag + HoldsSocket<S>,
{
    StreamFlow::framed_in(place, socket, rx, 0, tx, StreamFraming::LengthPrefix)
}

/// The dial of a stream protocol a stack does not carry: an image with no secure channel names
/// it for `tls/`, and every dial is [`LinkOpenError::Unsupported`].
#[derive(Debug, Clone, Copy, Default)]
pub struct NoDial;

/// The stream [`NoDial`] would yield: there is none.
#[derive(Debug)]
pub enum NoStream {}

impl StreamSocket for NoStream {
    type Error = core::convert::Infallible;

    fn ends(&self) -> StreamEnds<'_> {
        match *self {}
    }

    fn write(&self, _bytes: &[u8]) -> Result<usize, Self::Error> {
        match *self {}
    }

    fn wait_readable(&self, _timeout_ms: c_int) {
        match *self {}
    }

    fn try_read(&self, _buf: &mut [u8]) -> Result<Option<usize>, Self::Error> {
        match *self {}
    }

    fn shutdown(&self) {
        match *self {}
    }
}

/// The listener of a dial that never listens ([`StreamDial::Listener`]): no value of it exists,
/// so a port over it is never made and its calls are never reached.
pub struct NoListen<S>(
    core::convert::Infallible,
    core::marker::PhantomData<fn() -> S>,
);

impl<S: StreamSocket> StreamListen for NoListen<S> {
    type Stream = S;

    fn local(&self) -> SocketAddr {
        match self.0 {}
    }

    fn accept(&self) -> Result<Option<S>, LinkOpenError> {
        match self.0 {}
    }
}

impl StreamDial for NoDial {
    type Stream = NoStream;
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    type Listener = NoListen<NoStream>;

    const CARRIED: bool = false;

    fn dial(&self, _to: SocketAddr) -> Result<NoStream, LinkOpenError> {
        Err(LinkOpenError::Unsupported)
    }
}

/// What the front of a receive buffer holds, as the framing reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Front {
    /// Not yet a whole unit of the framing: some of it is still to come, and the front answers so
    /// until the bytes from the unit's start are `need` or more, as far as the framing can tell
    /// (zenoh's framing once it has the length; another, one byte more than were read).
    Partial {
        /// The fewest bytes from the unit's start before the front answers otherwise: more than
        /// were read.
        need: usize,
    },
    /// A whole batch of `len` bytes, `at` bytes into what was read, in a unit of the framing that
    /// ends `used` bytes in.
    Batch {
        /// Where the batch starts.
        at: usize,
        /// The bytes of the batch.
        len: usize,
        /// Where the unit that carried it ends, and the next one starts.
        used: usize,
    },
    /// A whole unit of this many bytes that carries no batch: passed over.
    Skip(usize),
    /// A unit that does not fit a buffer of this capacity.
    TooLong,
    /// The peer ended the link inside the framing.
    Closed,
}

/// How batches lie on a stream: what a receive finds at the front of the bytes it read, and what
/// a send writes in front of a batch. zenoh's own framing is [`Self::LengthPrefix`]; a protocol
/// that frames its messages itself (a WebSocket, zenoh's serial line) has a variant of its own,
/// and the link over it is
/// the same driver, its writes, its waits and its owed frames, with the framing alone changed. A
/// value of the link's, asked by a match: no body of the driver is made again for a framing.
// The link is placed whole where its session keeps it, so a framing that keeps state of its own
// (a WebSocket's control frame) is held there by value rather than behind an allocation.
#[allow(clippy::large_enum_variant)]
pub enum StreamFraming {
    /// zenoh's framing of a stream: every batch behind its length, a little-endian `u16`
    /// ([`STREAM_BATCH_LENGTH_BYTES`]), an empty batch passed over.
    LengthPrefix,
    /// RFC 6455's framing, for one end of one link ([`crate::ws_link::WsFraming`]).
    #[cfg(feature = "ws")]
    Ws(crate::ws_link::WsFraming),
    /// zenoh's framing of a serial line, for one link over one line
    /// ([`crate::serial_link::SerialFraming`]).
    #[cfg(feature = "serial")]
    Serial(crate::serial_link::SerialFraming),
}

impl StreamFraming {
    /// The most bytes the frame of a batch of `batch` bytes takes on the stream: the batch itself
    /// behind its length, which the batch counts ([`STREAM_BATCH_LENGTH_BYTES`]), and a WebSocket
    /// message with the head in front of it. `None` for a serial line, whose frame grows with the
    /// bytes it stuffs.
    fn frame_bound(&self, batch: usize) -> Option<usize> {
        match self {
            Self::LengthPrefix => Some(batch),
            #[cfg(feature = "ws")]
            Self::Ws(_) => Some(batch.saturating_add(crate::ws_link::WsFraming::HEADROOM)),
            #[cfg(feature = "serial")]
            Self::Serial(_) => None,
        }
    }

    /// The room a send asks the session to leave in front of a batch.
    fn headroom(&self) -> usize {
        match self {
            Self::LengthPrefix => STREAM_BATCH_LENGTH_BYTES,
            #[cfg(feature = "ws")]
            Self::Ws(_) => crate::ws_link::WsFraming::HEADROOM,
            #[cfg(feature = "serial")]
            Self::Serial(_) => crate::serial_link::SerialFraming::HEADROOM,
        }
    }

    /// Whether the batch is counted with a length the session leaves room for
    /// ([`BoxedLinkDriver::batch_length_prefixed`]).
    fn length_prefixed(&self) -> bool {
        matches!(self, Self::LengthPrefix)
    }

    /// Whether the link awaits the answer to the opening request its end wrote, before which it
    /// writes nothing of its own (a WebSocket client's, `crate::ws_link::WsFraming::opening`).
    #[inline(always)]
    fn opening(&self) -> bool {
        #[cfg(feature = "ws")]
        if let Self::Ws(ws) = self {
            return ws.opening();
        }
        false
    }

    /// Read the answer to the opening request at the front of `held`, the bytes the link read so
    /// far (`crate::ws_link::WsFraming::open`); `None` on a framing that awaits none.
    #[cfg(feature = "ws")]
    fn open(&self, held: &[u8]) -> Option<Result<usize, ()>> {
        match self {
            Self::Ws(ws) => ws.open(held),
            _ => None,
        }
    }

    /// Read the unit at the front of `held`, the bytes a buffer of `capacity` bytes read. With
    /// `consume` the unit is the receive's to hand over, and the framing may change its bytes
    /// where they lie (unmask them, join the parts of a message); without it the receive only asks
    /// whether a whole unit is there, and nothing changes.
    ///
    /// A front that answers [`Front::Partial`] changes nothing, and answers so again until its
    /// `need` lies behind the unit's start: a receive that found the part of a batch reads the
    /// stream for the rest without asking again.
    pub fn front(&self, held: &mut [u8], capacity: usize, consume: bool) -> Front {
        match self {
            Self::LengthPrefix => {
                let _ = consume;
                front(held, capacity)
            }
            #[cfg(feature = "ws")]
            Self::Ws(ws) => ws.front(held, capacity, consume),
            #[cfg(feature = "serial")]
            Self::Serial(serial) => serial.front(held, capacity, consume),
        }
    }

    /// How many bytes `part`, the front of a unit a receive holds part of, lacks, as far as the
    /// part tells: the rest of the unit, or of the head that says how long it is while the head
    /// has not all arrived, so a read for them never passes the unit's end. `None` once the unit
    /// is whole, and for bytes the framing reads as no unit, which the receive's front answers. A
    /// link that shares its receive buffer reads no more than that (`StreamFlow::room_end`).
    #[cfg(feature = "session-unicast-accept")]
    fn rest(&self, part: &[u8]) -> Option<usize> {
        match self {
            Self::LengthPrefix => {
                let whole = part.first_chunk::<STREAM_BATCH_LENGTH_BYTES>().map_or(
                    STREAM_BATCH_LENGTH_BYTES,
                    |prefix| {
                        usize::from(u16::from_le_bytes(*prefix))
                            .saturating_add(STREAM_BATCH_LENGTH_BYTES)
                    },
                );
                whole.checked_sub(part.len()).filter(|&rest| rest > 0)
            }
            #[cfg(feature = "ws")]
            Self::Ws(_) => crate::ws_link::WsFraming::rest(part),
            #[cfg(feature = "serial")]
            Self::Serial(_) => crate::serial_link::SerialFraming::rest(part),
        }
    }

    /// The batch the last consuming [`Self::front`] answered has been passed over: the bytes
    /// behind it are the next unit's.
    fn passed(&self) {
        match self {
            Self::LengthPrefix => {}
            #[cfg(feature = "ws")]
            Self::Ws(ws) => ws.passed(),
            #[cfg(feature = "serial")]
            Self::Serial(serial) => serial.passed(),
        }
    }

    /// Seal a batch for the stream in its slot. `slot` is the whole slot: the batch is
    /// `slot[start..end]` and the headroom in front of it is the framing's room. What goes in
    /// front of the batch is written into that room and the batch's bytes are changed as the
    /// framing changes them (a client's WebSocket masks them), or, for a framing whose unit is
    /// not the batch behind a head (a serial line's stuffed frame), the unit is written over the
    /// slot. The answer is where the bytes to write lie in the slot. `None` when no unit carries
    /// a batch that long or the slot has no room for its unit; the caller gives the slot back.
    pub fn seal(&self, slot: &mut [u8], start: usize, end: usize) -> Option<(usize, usize)> {
        match self {
            Self::LengthPrefix => seal_length(slot.get_mut(..end)?, start).map(|from| (from, end)),
            #[cfg(feature = "ws")]
            Self::Ws(ws) => ws.seal(slot.get_mut(..end)?, start).map(|from| (from, end)),
            #[cfg(feature = "serial")]
            Self::Serial(serial) => serial.seal(slot, start, end),
        }
    }

    /// The ends a link over a stream with `ends` reports, which name the kind of link it is: the
    /// stream's own ([`StreamEnds::link_ends`]), unless the framing makes the link a kind of its
    /// own over them, or names them itself (a serial line's, which has no ends of its own).
    fn link_ends<'a>(&'a self, ends: Option<StreamEnds<'a>>) -> Option<LinkEnds<'a>> {
        match self {
            Self::LengthPrefix => ends.map(StreamEnds::link_ends),
            #[cfg(feature = "ws")]
            Self::Ws(_) => ends.map(crate::ws_link::WsFraming::link_ends),
            #[cfg(feature = "serial")]
            Self::Serial(serial) => serial.link_ends(),
        }
    }

    /// What such a link reports of itself ([`StreamEnds::subject`]).
    #[cfg(feature = "alloc")]
    fn subject(
        &self,
        ends: Option<StreamEnds<'_>>,
    ) -> Option<&'static wz_session_core::link::LinkSubject> {
        match self {
            Self::LengthPrefix => ends.map(StreamEnds::subject),
            #[cfg(feature = "ws")]
            Self::Ws(_) => ends.map(|_| crate::ws_link::WsFraming::subject()),
            #[cfg(feature = "serial")]
            Self::Serial(_) => Some(crate::serial_link::SerialFraming::subject()),
        }
    }

    /// The subject a link over a stream with `ends` keeps from its making: its kind
    /// ([`Self::subject`]) and the NICs it sits on, which `ask` names of an end with an address
    /// (`StreamSocket::interfaces_of`) and a link with none states itself.
    #[cfg(feature = "link-interfaces")]
    fn made_subject(
        &self,
        ends: Option<StreamEnds<'_>>,
        ask: impl FnOnce(IpAddr, &mut dyn FnMut(&str)) -> bool,
    ) -> Option<wz_session_core::link::LinkSubject> {
        let kind = self.subject(ends)?;
        let interfaces = match self {
            Self::LengthPrefix => ends.and_then(|ends| ends.interfaces(ask)),
            #[cfg(feature = "ws")]
            Self::Ws(_) => ends.and_then(|ends| ends.interfaces(ask)),
            #[cfg(feature = "serial")]
            Self::Serial(serial) => Some(serial.interfaces()),
        };
        Some(wz_session_core::link::LinkSubject {
            interfaces,
            ..kind.clone()
        })
    }

    /// The largest batch a slot of `slot_len` bytes carries.
    fn mtu(&self, slot_len: usize) -> usize {
        match self {
            Self::LengthPrefix => slot_len,
            #[cfg(feature = "ws")]
            Self::Ws(_) => crate::ws_link::WsFraming::mtu(slot_len),
            #[cfg(feature = "serial")]
            Self::Serial(_) => crate::serial_link::SerialFraming::mtu(slot_len),
        }
    }

    /// The largest batch a receive buffer of `rx_len` bytes takes.
    fn rx_capacity(&self, rx_len: usize) -> usize {
        match self {
            Self::LengthPrefix => rx_len,
            #[cfg(feature = "ws")]
            Self::Ws(_) => crate::ws_link::WsFraming::rx_capacity(rx_len),
            #[cfg(feature = "serial")]
            Self::Serial(_) => crate::serial_link::SerialFraming::rx_capacity(rx_len),
        }
    }

    /// Whether the framing has a unit of its own to write (an answer to the peer).
    fn owes_control(&self) -> bool {
        match self {
            Self::LengthPrefix => false,
            #[cfg(feature = "ws")]
            Self::Ws(ws) => ws.owes_control(),
            #[cfg(feature = "serial")]
            Self::Serial(_) => false,
        }
    }

    /// Whether the stream has taken part of a unit of the framing's own and not the rest: no
    /// frame may start before that unit ends.
    fn control_begun(&self) -> bool {
        match self {
            Self::LengthPrefix => false,
            #[cfg(feature = "ws")]
            Self::Ws(ws) => ws.control_begun(),
            #[cfg(feature = "serial")]
            Self::Serial(_) => false,
        }
    }

    /// Write what the framing owes, as far as `write` (the stream's write) takes it: `true`
    /// once nothing is owed. Called only between frames, so its bytes never land inside one.
    fn write_control(
        &self,
        write: &mut dyn FnMut(&[u8]) -> Result<usize, SocketFault>,
    ) -> Result<bool, SocketFault> {
        match self {
            Self::LengthPrefix => {
                let _ = write;
                Ok(true)
            }
            #[cfg(feature = "ws")]
            Self::Ws(ws) => ws.write_control(write),
            // A serial line has no unit of its own between frames.
            #[cfg(feature = "serial")]
            Self::Serial(_) => {
                let _ = write;
                Ok(true)
            }
        }
    }

    /// The link is closing: what the framing writes before the stream ends.
    fn closing(&self) {
        match self {
            Self::LengthPrefix => {}
            #[cfg(feature = "ws")]
            Self::Ws(ws) => ws.closing(),
            #[cfg(feature = "serial")]
            Self::Serial(_) => {}
        }
    }
}

/// Write the length of the batch `bytes[start..]` in the room in front of it, as zenoh frames a
/// stream: where the bytes to write start, `None` when the batch is longer than a length counts or
/// the room is too short.
fn seal_length(bytes: &mut [u8], start: usize) -> Option<usize> {
    let length = u16::try_from(bytes.len().checked_sub(start)?).ok()?;
    let from = start.checked_sub(STREAM_BATCH_LENGTH_BYTES)?;
    bytes
        .get_mut(from..start)?
        .copy_from_slice(&length.to_le_bytes());
    Some(from)
}

/// The length the lean transport writes in front of each batch on a stream, a little-endian
/// `u32` (`wz_session_core::stream_window::prefix_width`), as upstream's lean transport frames a
/// streamed link (`io/zenoh-transport/src/unicast/lowlatency/link.rs` @
/// `let mut buffer = vec![0, 0, 0, 0];`).
#[cfg(feature = "transport-lowlatency")]
const LEAN_LENGTH_BYTES: usize = wz_session_core::stream_window::prefix_width(true);

/// The length the lean transport's head `prefix` states.
#[cfg(feature = "transport-lowlatency")]
fn lean_length(prefix: [u8; LEAN_LENGTH_BYTES]) -> usize {
    usize::try_from(u32::from_le_bytes(prefix)).unwrap_or(usize::MAX)
}

/// [`front`] of a stream the lean transport frames: the batch behind a length of
/// [`LEAN_LENGTH_BYTES`]. A length past what a buffer of `capacity` bytes holds is a unit that
/// does not fit, as upstream refuses one past its buffer (`Batch len is invalid`), read from the
/// head alone, before anything of the batch arrives.
#[cfg(feature = "transport-lowlatency")]
fn front_lean(held: &[u8], capacity: usize) -> Front {
    let Some(&prefix) = held.first_chunk::<LEAN_LENGTH_BYTES>() else {
        return Front::Partial {
            need: LEAN_LENGTH_BYTES,
        };
    };
    let len = lean_length(prefix);
    let whole = len.saturating_add(LEAN_LENGTH_BYTES);
    if whole > capacity {
        Front::TooLong
    } else if held.len() < whole {
        Front::Partial { need: whole }
    } else if len == 0 {
        Front::Skip(whole)
    } else {
        Front::Batch {
            at: LEAN_LENGTH_BYTES,
            len,
            used: whole,
        }
    }
}

/// [`StreamFraming::rest`] of a stream the lean transport frames.
#[cfg(all(feature = "transport-lowlatency", feature = "session-unicast-accept"))]
fn rest_lean(part: &[u8]) -> Option<usize> {
    let whole = part
        .first_chunk::<LEAN_LENGTH_BYTES>()
        .map_or(LEAN_LENGTH_BYTES, |prefix| {
            lean_length(*prefix).saturating_add(LEAN_LENGTH_BYTES)
        });
    whole.checked_sub(part.len()).filter(|&rest| rest > 0)
}

/// [`seal_length`] at the lean transport's length: where the bytes to write start, `None` when the
/// room in front of the batch is shorter than the length, which a slot lent before the link framed
/// as the lean transport does leaves, or the batch is longer than a stream's batch is.
#[cfg(feature = "transport-lowlatency")]
fn seal_lean(bytes: &mut [u8], start: usize) -> Option<usize> {
    let len = bytes.len().checked_sub(start)?;
    if len > wz_session_core::stream_window::MAX_FRAME_PAYLOAD {
        return None;
    }
    let length = u32::try_from(len).ok()?;
    let from = start.checked_sub(LEAN_LENGTH_BYTES)?;
    bytes
        .get_mut(from..start)?
        .copy_from_slice(&length.to_le_bytes());
    Some(from)
}

/// How long a service turn waits for room to write, in microseconds.
const SERVICE_WAIT_US: u64 = SERVICE_WAIT_MS as u64 * 1_000;

/// The length of a bare Close: its header and its reason.
const CLOSE_BYTES: usize = 2;

/// The lease a link bounds its waits for the stream by until its session states the one it
/// adopted: upstream's default (`commons/zenoh-config/src/defaults.rs` @ `lease: 10_000,`).
const DEFAULT_LEASE_MS: u32 = 10_000;

/// What a stream link owes its stream: bytes `from .. end` of a slot of the link's, held out of
/// its pool until they are written. A frame is begun only once nothing is owed
/// ([`StreamFlow::tx_offer`]), and owed from its hand-over until the stream took all of it,
/// written from here ([`StreamFlow::write_owed`]): a stream link owes one frame at most, the
/// one whose rest only it can write, as it sealed the frame where it lies. A frame it cannot
/// begin stays its sender's, whose send place keeps it.
#[derive(Clone, Copy)]
struct Owed {
    slot: TxSlot,
    from: usize,
    end: usize,
    /// The priority the session sent the frame at, which a stream that carries each apart writes
    /// it by ([`StreamSocket::write_lane`]).
    #[cfg(feature = "quic")]
    lane: Priority,
}

impl Owed {
    /// Bytes `from .. end` of `slot`, sent at the priority `lane`.
    fn new(slot: TxSlot, from: usize, end: usize, lane: Priority) -> Self {
        #[cfg(not(feature = "quic"))]
        let _ = lane;
        Self {
            slot,
            from,
            end,
            #[cfg(feature = "quic")]
            lane,
        }
    }
}

/// Read the front of `held`, the bytes a buffer of `capacity` bytes holds.
fn front(held: &[u8], capacity: usize) -> Front {
    let Some(&prefix) = held.first_chunk::<STREAM_BATCH_LENGTH_BYTES>() else {
        return Front::Partial {
            need: STREAM_BATCH_LENGTH_BYTES,
        };
    };
    let len = usize::from(u16::from_le_bytes(prefix));
    let whole = len.saturating_add(STREAM_BATCH_LENGTH_BYTES);
    if whole > capacity {
        Front::TooLong
    } else if held.len() < whole {
        Front::Partial { need: whole }
    } else if len == 0 {
        Front::Skip(whole)
    } else {
        Front::Batch {
            at: STREAM_BATCH_LENGTH_BYTES,
            len,
            used: whole,
        }
    }
}

/// The session's link over one connected stream socket, held as an [`ErasedSocket`] whatever its
/// platform, with its receive buffer and its outbound frames in regions of flags `C`: regions of
/// the heap on the heap profile, of the image's byte tables on the fixed one. A session reads it
/// as the stream flow of its link ([`LinkBody::Stream`](crate::link_body::LinkBody::Stream)).
///
/// The peer is the other end of the connection, so the link has no binding to make: what arrives
/// is the peer's. The receive buffer bounds the batch the link takes, and so the batch the session
/// advertises ([`BoxedLinkDriver::link_rx_capacity`]).
///
/// Who waits for the link's input is a fact of the link, set where the stack made it
/// (`Self::wait_by_owner`, on the heap profile): a link its owner waits for has no wait of its
/// own, and its service writes what it owes and nothing else.
///
/// The socket is held in the place `P` its composer states ([`crate::erased_socket`]): every
/// stream of the links that compose it, so one body of the link serves them all.
pub struct StreamFlow<P, C: CellFlag = Cell<bool>> {
    /// Dropped before the receive buffer (`rx`): a read the stream posted into the buffer
    /// ([`StreamSocket::read_posted`]) ends in the stream's drop, before its bytes go.
    socket: ErasedSocket<P, C>,
    /// How batches lie on the stream.
    framing: StreamFraming,
    /// What the link's receive keeps ([`RxHalf`]).
    rx: RxHalf<C>,
    /// What the link's sends keep ([`TxHalf`]).
    tx: TxHalf<C>,
    /// Why the link is gone, once it is: written by a receive that reads the stream's end or fails
    /// a read, and by a send that fails a write, and read by both, which may be two threads.
    lost: Lost,
    /// The failure the socket reported first, kept for the deploy to report.
    error: FirstError<SocketFault>,
    /// Whether the link's owner waits on its stream ([`Self::wait_by_owner`]), so its loop does
    /// not.
    owner_waits: bool,
    /// Whether the link's session established the lean transport, which frames each batch behind
    /// a length of four bytes ([`SessionDatagramLink::lean_framing`]): set by the receive's lend,
    /// read by it and by a send, which may be two threads (`transport-lowlatency`).
    #[cfg(feature = "transport-lowlatency")]
    lean: C,
    /// What the link reports of itself (`StreamFraming::made_subject`), read once where it was
    /// made, so a rule reads a field and not the stack (`link-interfaces`).
    #[cfg(feature = "link-interfaces")]
    subject: Option<wz_session_core::link::LinkSubject>,
}

/// The half of a [`StreamFlow`] a receive reaches: the buffer the stream is read into and what
/// of it was handed to the session. Nothing that sends reaches it, so a receive that holds it lends
/// a batch from it while a send runs beside the lend; the one way the receive reaches the send half
/// is the write of what the link owes before it answers the peer's end inside the framing.
struct RxHalf<C: CellFlag> {
    buf: RefCell<RxRegion<C>>,
    /// The length of `buf`: a batch's length and the batch behind it.
    len: usize,
    /// How many bytes at the front of `buf` were received.
    held: Cell<usize>,
    /// How many of those bytes the session was handed already: the batch the last receive lent,
    /// which lies where it is until the next receive, and the empty batches before it. The next
    /// receive starts behind them, and moves what follows them to the front only when it must
    /// read the stream for the rest of a batch.
    spent: Cell<usize>,
    /// What lies behind the spent bytes, as the last receive left the buffer: a whole batch, which
    /// the next receive hands over without a read, or the part of one, for which it reads the
    /// stream without reading the front again. Kept apart from the buffer so that asking it does
    /// not touch the bytes a lent batch may still be read from.
    behind: Cell<Behind>,
    /// The bytes the receive moved within its buffer, which the tests count.
    #[cfg(test)]
    moved: Cell<usize>,
    /// How many times the receive read the front of its buffer, which the tests count.
    #[cfg(test)]
    fronts: Cell<usize>,
    /// How many times the receive moved bytes within its buffer, which the tests count.
    #[cfg(test)]
    moves: Cell<usize>,
    /// How many times the receive left a buffer a payload shared for another, which the tests
    /// count.
    #[cfg(test)]
    switches: Cell<usize>,
    /// Whether the session asked, while a batch is lent, to keep it
    /// ([`SessionDatagramLink::keep`]): it then stays at the front, lent again by the next receive.
    keeping: Cell<bool>,
}

/// What a receive found behind the bytes it spent, for the next receive, as zenoh-pico's peer
/// keeps the state of its stream and the size it read between two reads
/// (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `case _Z_FLOW_STATE_PENDING_SIZE:`): the
/// front not read ([`Self::UNREAD`]), a whole batch ([`Self::WHOLE`]), or the part of a unit and
/// the bytes it needs ([`Self::part`]). One `u16`, so the state takes the room the receive's
/// flags leave in the link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Behind(u16);

impl Behind {
    /// Not read, or read as what no receive goes on from (a length past the buffer, the peer's
    /// end inside the framing): the next receive reads the front.
    const UNREAD: Self = Self(0);
    /// A whole batch, an empty one included: the next receive hands it over with no read.
    const WHOLE: Self = Self(u16::MAX);

    /// The part of a unit, or nothing, that holds `need` bytes from its start once the front can
    /// answer otherwise ([`Front::Partial`]): the next receive reads the stream for the rest, and
    /// asks the front again only once that many lie behind the spent bytes. A need past what the
    /// state holds is held as the most it holds, a bound below the need and so a front asked once
    /// more, never one skipped.
    fn part(need: usize) -> Self {
        Self(u16::try_from(need).unwrap_or(u16::MAX).clamp(1, 0xFFFE))
    }

    /// The bytes the part of a unit needs, `None` when the state is no part.
    fn need(self) -> Option<usize> {
        (self != Self::UNREAD && self != Self::WHOLE).then_some(usize::from(self.0))
    }
}

use tx_half::{TxHalf, TxHold};

/// The half of a [`StreamFlow`] a send reaches, apart in a module of its own so that what it
/// keeps is reached only through a hold of it ([`TxHold`]).
mod tx_half {
    use core::cell::Cell;

    use super::{Owed, CLOSE_BYTES, DEFAULT_LEASE_MS};
    use crate::atomic::{AtomicBool, Ordering};
    use crate::link_storage::TxRegion;
    use wz_session_core::byte_cells::CellFlag;

    /// The memory the session encodes its frames into and what of it the stream still owes. A
    /// send, a question of room and a service's write reach it, and a receive reaches it to write
    /// what is owed before the peer's end. A session whose read steps its link on one thread while
    /// another sends on it reaches it from both, so each reach holds it first: the read only by a
    /// try, which leaves what is owed to the send that holds it, and a send by waiting for the
    /// holder. No holder waits for its stream inside its hold: what the stream does not take is
    /// owed, so a hold is let go of within the writes it makes.
    pub(super) struct TxHalf<C: CellFlag> {
        /// Whether a [`TxHold`] of the half stands.
        held: AtomicBool,
        /// The memory the session encodes its frames into, and which of it is out.
        region: TxRegion<C>,
        /// What the link owes the stream: the rest of the one frame it has begun and the stream
        /// has not taken all of. Written by the next step that finds the stream room (an offer, a
        /// question of room, the loop's service), never by waiting inside a call.
        owed: Cell<Option<Owed>>,
        /// The one frame that waits behind `owed`, sealed and not begun: a frame whose sender
        /// keeps nothing (a KeepAlive, a Close, a frame handed over as bytes), which the link
        /// writes once the rest of the frame before it is written.
        waiting: Cell<Option<Owed>>,
        /// The Close the session handed over, its bytes kept here and no slot held: the link's
        /// last write, behind `owed`, `waiting` and what `hold_last` holds it behind.
        last: Cell<Option<[u8; CLOSE_BYTES]>>,
        /// Whether a send place may keep a batch the link refused to begin: `last` waits until the
        /// session says none is kept, so the Close leaves behind those batches too.
        hold_last: Cell<bool>,
        /// The lease of the link's session, in milliseconds: the longest a frame waits for the
        /// stream to take none of what is before it (`StreamFlow::begin`).
        lease_ms: Cell<u32>,
        /// How many bytes the stream has taken of what the link wrote it, wrapping: a frame that
        /// waits for the stream with the half let go of reads the stream's progress here, which a
        /// write on another thread makes as well as its own.
        taken: Cell<usize>,
    }

    impl<C: CellFlag> TxHalf<C> {
        /// The half of a link whose frames are built in `tx`, nothing lent and nothing owed.
        pub(super) fn new(tx: TxRegion<C>) -> Self {
            Self {
                held: AtomicBool::new(false),
                region: tx,
                owed: Cell::new(None),
                waiting: Cell::new(None),
                last: Cell::new(None),
                hold_last: Cell::new(false),
                lease_ms: Cell::new(DEFAULT_LEASE_MS),
                taken: Cell::new(0),
            }
        }

        /// The half, held, when no other holder has it now. Out of line: every reach of the half
        /// that does not wait for it takes it here, one body for all.
        #[inline(never)]
        pub(super) fn try_hold(&self) -> Option<TxHold<'_, C>> {
            self.held
                .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
                .ok()
                .map(|_| TxHold { half: self })
        }

        /// The half, held, once a holder that has it now lets go: no holder waits for its stream
        /// while it holds the half (a frame that waits for the stream lets go of it for each
        /// wait, `StreamFlow::begin`), so this waits for writes that do not wait. No reach of the
        /// half is made from inside another's hold on the same thread: each step under a hold is
        /// handed that hold. Out of line: every reach of the half takes it here, one body for all.
        #[inline(never)]
        pub(super) fn hold(&self) -> TxHold<'_, C> {
            loop {
                if let Some(held) = self.try_hold() {
                    return held;
                }
                core::hint::spin_loop();
            }
        }

        /// Whether there is storage to lend: a fact of the store, which no hold changes.
        pub(super) fn lends(&self) -> bool {
            self.region.lends()
        }

        /// The length of every slot.
        pub(super) fn slot_len(&self) -> usize {
            self.region.slot_len()
        }

        /// How many slots the link lends a send that may not take its reserved slot.
        pub(super) fn shared_slots(&self) -> usize {
            self.region.shared_slots()
        }

        // The two below read what a slot of a pool the link holds, which a service of the link
        // on another thread changes under its hold as it writes what the link owes and gives the
        // slot back: each is read under a hold of its own, never inside another on this thread.

        /// Whether a slot the link holds may stay held past the call that holds it.
        #[cfg(feature = "session-unicast-accept")]
        pub(super) fn spare(&self) -> bool {
            self.hold().region().spare()
        }

        /// Whether the store has the memory for a slot now, as far as a pool goes
        /// ([`TxRegion::claimable`]).
        #[cfg(feature = "session-unicast-accept")]
        pub(super) fn claimable(&self) -> bool {
            self.hold().region().claimable()
        }
    }

    /// A hold of a link's [`TxHalf`], the one way to what it keeps: the book of its slots and
    /// what the stream owes. Let go of as it drops.
    pub(super) struct TxHold<'a, C: CellFlag> {
        half: &'a TxHalf<C>,
    }

    impl<C: CellFlag> TxHold<'_, C> {
        /// The book of the link's slots.
        pub(super) fn region(&self) -> &TxRegion<C> {
            &self.half.region
        }

        /// What the link owes the stream.
        pub(super) fn owed(&self) -> &Cell<Option<Owed>> {
            &self.half.owed
        }

        /// The frame that waits behind what the link owes.
        pub(super) fn waiting(&self) -> &Cell<Option<Owed>> {
            &self.half.waiting
        }

        /// The Close the link writes last.
        pub(super) fn last(&self) -> &Cell<Option<[u8; CLOSE_BYTES]>> {
            &self.half.last
        }

        /// Whether the Close waits for the session's kept batches.
        pub(super) fn hold_last(&self) -> &Cell<bool> {
            &self.half.hold_last
        }

        /// Whether the Close is held for a batch a send place keeps: never in a build whose
        /// sessions keep no batch their link refused, where no offer is refused.
        pub(super) fn last_held(&self) -> bool {
            wz_session_core::link::SESSION_KEEPS_REFUSED && self.half.hold_last.get()
        }

        /// The lease of the link's session, in milliseconds.
        pub(super) fn lease_ms(&self) -> &Cell<u32> {
            &self.half.lease_ms
        }

        /// How many bytes the stream has taken of the link's writes, wrapping.
        pub(super) fn taken(&self) -> usize {
            self.half.taken.get()
        }

        /// The stream took `bytes` more of a write.
        pub(super) fn took(&self, bytes: usize) {
            self.half
                .taken
                .set(self.half.taken.get().wrapping_add(bytes));
        }
    }

    impl<C: CellFlag> Drop for TxHold<'_, C> {
        fn drop(&mut self) {
            self.half.held.store(false, Ordering::Release);
        }
    }
}

/// Why a link is gone, once it is: the first end's cause, written once by whichever reach met it
/// (a receive or a send, which may be two threads) and read by every reach once it is whole, the
/// host's number of an `OsError` and a stated cause with it.
struct Lost(FirstError<LostCause>);

impl Lost {
    /// A link that stands.
    const fn standing() -> Self {
        Self(FirstError::none())
    }

    /// Why the link is gone; `None` while it stands.
    fn get(&self) -> Option<LostCause> {
        self.0.get()
    }

    /// Whether the link is gone, its cause not read.
    fn gone(&self) -> bool {
        self.0.held()
    }

    /// The link is gone for `cause`, unless it is gone already: the first cause is kept.
    fn end(&self, cause: LostCause) {
        self.0.set(cause);
    }
}

/// A [`FirstError`] that holds no failure.
const NO_ERROR: u8 = 0;
/// A [`FirstError`] whose one writer is writing its failure.
const WRITING_ERROR: u8 = 1;
/// A [`FirstError`] that holds its failure.
const HELD_ERROR: u8 = 2;

/// The first failure a link's socket reported, written once by whichever reach met it (a receive
/// or a send, which may be two threads) and read once it is whole.
struct FirstError<E> {
    state: AtomicU8,
    error: core::cell::UnsafeCell<MaybeUninit<E>>,
}

impl<E: Copy> FirstError<E> {
    /// No failure yet.
    const fn none() -> Self {
        Self {
            state: AtomicU8::new(NO_ERROR),
            error: core::cell::UnsafeCell::new(MaybeUninit::uninit()),
        }
    }

    /// Keep `error`, unless a failure is kept already. Out of line: every way a link ends comes
    /// here, one body for all of them.
    #[inline(never)]
    fn set(&self, error: E) {
        if self
            .state
            .compare_exchange(
                NO_ERROR,
                WRITING_ERROR,
                Ordering::Acquire,
                Ordering::Relaxed,
            )
            .is_ok()
        {
            // SAFETY: the exchange made this call the one writer, and no reader reads the failure
            // before the store below says it is whole.
            unsafe { (*self.error.get()).write(error) };
            self.state.store(HELD_ERROR, Ordering::Release);
        }
    }

    /// Whether a failure is kept, whole.
    fn held(&self) -> bool {
        self.state.load(Ordering::Acquire) == HELD_ERROR
    }

    /// The failure kept, once it is whole.
    fn get(&self) -> Option<E> {
        if !self.held() {
            return None;
        }
        // SAFETY: the state says the one write of the failure ended before it was stored, and
        // nothing writes the failure again.
        Some(unsafe { (*self.error.get()).assume_init() })
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<P> StreamFlow<P> {
    /// The link over `socket`, receiving a batch of up to `rx_capacity` bytes with its length (the
    /// largest zenoh negotiates is [`STREAM_RX_CAPACITY`]) and encoding into the slots of `tx`.
    pub fn with_buffers<S: StreamSocket + 'static>(
        socket: S,
        rx_capacity: usize,
        tx: TxRegion,
    ) -> Self {
        Self::over(socket, RxRegion::own(vec![0u8; rx_capacity]), tx)
    }
}

impl<P, C: CellFlag> StreamFlow<P, C> {
    /// The link over the connected `socket`, receiving into `rx_buf` and building its frames in
    /// `tx`.
    pub fn over<S: StreamSocket + 'static>(socket: S, rx_buf: RxRegion<C>, tx: TxRegion<C>) -> Self
    where
        C: HoldsSocket<S>,
    {
        Self::framed(socket, rx_buf, 0, tx, StreamFraming::LengthPrefix)
    }

    /// [`Self::over`] written in `place`, where the link stays, and lent
    /// ([`Self::framed_in`]).
    pub fn over_in<S: StreamSocket + 'static>(
        place: &mut MaybeUninit<Self>,
        socket: S,
        rx_buf: RxRegion<C>,
        tx: TxRegion<C>,
    ) -> &mut Self
    where
        C: HoldsSocket<S>,
    {
        Self::framed_in(place, socket, rx_buf, 0, tx, StreamFraming::LengthPrefix)
    }

    /// The link over the connected `socket`, its batches framed by `framing`, receiving into
    /// `rx_buf`, whose first `held` bytes were read off the stream already (what followed a
    /// handshake the link's maker ran in it), and building its frames in `tx`.
    pub fn framed<S: StreamSocket + 'static>(
        socket: S,
        rx_buf: RxRegion<C>,
        held: usize,
        tx: TxRegion<C>,
        framing: StreamFraming,
    ) -> Self
    where
        C: HoldsSocket<S>,
    {
        let mut place = MaybeUninit::uninit();
        Self::framed_in(&mut place, socket, rx_buf, held, tx, framing);
        // SAFETY: `framed_in` wrote every field of the driver in `place`.
        unsafe { place.assume_init() }
    }

    /// [`Self::framed`] written field by field in `place`, where the link stays, and lent: a
    /// stack that opens the link in a cell writes it there, and no whole driver is built in its
    /// frame and moved into the cell. `place` is overwritten without dropping what it held.
    pub fn framed_in<S: StreamSocket + 'static>(
        place: &mut MaybeUninit<Self>,
        socket: S,
        rx_buf: RxRegion<C>,
        held: usize,
        tx: TxRegion<C>,
        framing: StreamFraming,
    ) -> &mut Self
    where
        C: HoldsSocket<S>,
    {
        Self::erased_in(
            place,
            ErasedSocket::stream(socket),
            rx_buf,
            held,
            tx,
            framing,
        )
    }

    /// [`Self::framed_in`] over a stream already held as a link holds its socket: written by no
    /// type of the stream's, so a stack's open over several stream types is one body.
    pub(crate) fn erased_in(
        place: &mut MaybeUninit<Self>,
        socket: ErasedSocket<P, C>,
        mut rx_buf: RxRegion<C>,
        held: usize,
        tx: TxRegion<C>,
        framing: StreamFraming,
    ) -> &mut Self {
        // A field added to the driver and not written below would be read uninitialised. This
        // names every field with no `..`, so adding one without naming it here (and so without
        // writing it below) does not compile.
        let _every_field_is_written = |driver: &Self| {
            let Self {
                socket: _,
                framing: _,
                rx: _,
                tx: _,
                lost: _,
                error: _,
                owner_waits: _,
                #[cfg(feature = "transport-lowlatency")]
                    lean: _,
                #[cfg(feature = "link-interfaces")]
                    subject: _,
            } = driver;
        };
        #[cfg(feature = "link-interfaces")]
        let subject = framing.made_subject(socket.ends(), |address, each| {
            socket.interfaces_of(address, each)
        });
        let rx_len = rx_buf.capacity();
        let at = place.as_mut_ptr();
        // SAFETY: `at` is the place, aligned for the driver and this call's alone; each field is
        // written once, in place, and then the driver is whole.
        unsafe {
            core::ptr::addr_of_mut!((*at).socket).write(socket);
            core::ptr::addr_of_mut!((*at).framing).write(framing);
            core::ptr::addr_of_mut!((*at).rx).write(RxHalf {
                buf: RefCell::new(rx_buf),
                len: rx_len,
                held: Cell::new(held.min(rx_len)),
                spent: Cell::new(0),
                behind: Cell::new(Behind::UNREAD),
                #[cfg(test)]
                moved: Cell::new(0),
                #[cfg(test)]
                fronts: Cell::new(0),
                #[cfg(test)]
                moves: Cell::new(0),
                #[cfg(test)]
                switches: Cell::new(0),
                keeping: Cell::new(false),
            });
            core::ptr::addr_of_mut!((*at).tx).write(TxHalf::new(tx));
            core::ptr::addr_of_mut!((*at).lost).write(Lost::standing());
            core::ptr::addr_of_mut!((*at).error).write(FirstError::none());
            core::ptr::addr_of_mut!((*at).owner_waits).write(false);
            #[cfg(feature = "transport-lowlatency")]
            core::ptr::addr_of_mut!((*at).lean).write(<C as FlagCell>::new(false));
            #[cfg(feature = "link-interfaces")]
            core::ptr::addr_of_mut!((*at).subject).write(subject);
            place.assume_init_mut()
        }
    }

    /// The same link, waited on by its owner when its stream can be
    /// ([`SessionDatagramLink::input_wait`]): its loop then reads what is queued and does not
    /// wait, and its owner waits on the stream with nothing of the session held. A stream that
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

    /// Whether the link's owner waits on its stream, so its loop does not: as the link was set
    /// when it was made (`wait_by_owner`).
    fn owner_waits_input(&self) -> bool {
        self.owner_waits
    }

    /// The failure the socket reported first, the one that ended the link, if it has failed.
    pub fn error(&self) -> Option<SocketFault> {
        self.error.get()
    }

    /// The link is gone, for `cause`; the first cause is the one kept.
    fn end(&self, cause: LostCause) {
        self.lost.end(cause);
    }

    /// Whether the next receive takes input without a wait for the stream: a whole batch in the
    /// buffer, which needs no read, or a buffer the last read filled to its end, behind which the
    /// stream may hold the rest of what its peer sent (the next fragment of a message longer than
    /// a batch), which the next receive reads at once. A read that finds nothing there leaves the
    /// buffer short of its end, so a wait follows it; a pooled buffer spent to its end is given
    /// back empty, and its link waits.
    fn input_held(&self) -> bool {
        // A read posted into the buffer that completed holds its bytes there, unread by the link.
        if self.socket.completes_into_buffer() && self.socket.posted_read() == PostedRead::Done {
            return true;
        }
        // Input the stream holds unread, which its owner's wait on the socket would not find. A
        // link that waits in its own loop leaves it to the stream's own wait. Only a build that
        // links a stream holding input of its own asks.
        #[cfg(all(
            feature = "secure-stream",
            feature = "alloc",
            not(feature = "session-slot")
        ))]
        if self.owner_waits && self.socket.holds_unread() {
            return true;
        }
        match self.rx.behind.get() {
            Behind::WHOLE => true,
            Behind::UNREAD => false,
            _ => self.rx.held.get() == self.rx.len,
        }
    }

    /// Read the stream into `room`, the buffer behind the part of a batch the link holds, as its
    /// stack reads: what is queued now, or, for a stream whose reads complete into the buffer, a
    /// read posted there and taken once it completed. A buffer of a pool (`pooled`) is read in
    /// the call: a read posted into it would keep it the link's for as long as its peer is quiet,
    /// so a pool smaller than its links would leave the rest none to read their peers with.
    #[inline(always)]
    fn read_room(&self, room: &mut [u8], pooled: bool) -> Result<Option<usize>, SocketFault> {
        if self.socket.completes_into_buffer() && !pooled {
            // SAFETY: a read is posted only here, into a buffer of the link's own, which it never
            // gives back, by the receive's read for the rest of a batch, after the part was moved
            // to the front of the buffer, and the receive then ends on that part (`Behind::part`)
            // with nothing spent before it; so the next receive goes straight to this read again,
            // moves nothing (nothing lies before the part) and hands it the same room of the same
            // buffer (its end fixed by the part, `Self::room_end`), which it does not lend, since
            // no batch lies in it. The receive
            // buffer is dropped after the stream (the field order of `StreamFlow`), and the
            // stack that made the link lent a buffer that lies apart from it
            // (`StreamSocket::COMPLETES_INTO_BUFFER`).
            unsafe { self.socket.read_posted(room) }
        } else {
            self.socket.try_read(room)
        }
    }

    /// Where the room a read for the rest of the batch `bytes[..held]` is part of ends. A link
    /// whose buffer is a pool's reads no further than the end of that batch's unit, or of the
    /// head that says where the unit ends (`StreamFraming::rest`), as zenoh-pico reads
    /// the rest of a peer's batch into a buffer of the batch's length
    /// (`vendor/zenoh-pico/src/transport/unicast/read.c` @
    /// `read_size = _z_link_socket_recv_zbuf(ztu->_common._link, &peer->flow_buff, peer->_socket);`):
    /// read on into the next batch, a link whose peer keeps sending would end every read inside a
    /// batch and hold its buffer for as long as its peer sends, while a link of the pool that
    /// holds none reads nothing and its peer's sends wait. Bounded, the buffer holds whole batches
    /// once the read completes the part, and goes back once they are handed over. A buffer that
    /// holds nothing yet, and one of the link's own, is read to its end. The end is fixed by
    /// `held` and the part's bytes alone, so a read posted into the room is handed the same room
    /// again while the part waits for it.
    #[inline(always)]
    fn room_end(&self, bytes: &[u8], held: usize, pooled: bool) -> usize {
        #[cfg(feature = "session-unicast-accept")]
        if pooled && held > 0 {
            if let Some(rest) = self.rest(bytes.get(..held).unwrap_or_default()) {
                return held.saturating_add(rest).min(bytes.len());
            }
        }
        #[cfg(not(feature = "session-unicast-accept"))]
        let _ = (held, pooled);
        bytes.len()
    }

    /// Hand the next whole batch to `f` where the buffer holds it, reading the socket until there
    /// is one or nothing more is queued; `false` when there is none. An empty batch is passed
    /// over. The batch stays where it lies after `f` returns, until the next receive: the bytes
    /// behind it are moved to the front only when the stream must be read for the rest of a batch,
    /// as zenoh-pico compacts its buffer only before such a read
    /// (`vendor/zenoh-pico/src/transport/unicast/read.c` @
    /// `_z_zbuf_set_rpos(&ztu->_common._zbuf, _z_zbuf_get_rpos(&ztu->_common._zbuf) - _Z_MSG_LEN_ENC_SIZE);`).
    // Out of line: the session's turn reaches it through one arm of the link's tag, and the copy
    // the compiler inlines there is larger than this body and a call (measured on the twin and
    // the client, size ledger, about 700 B each).
    #[inline(never)]
    fn receive(&self, f: &mut dyn FnMut(&[u8])) -> bool {
        if self.lost.gone() {
            return false;
        }
        // A receive from inside `f` finds the buffer lent and reads nothing.
        let Ok(mut buf) = self.rx.buf.try_borrow_mut() else {
            return false;
        };
        // A link of a pool that holds no buffer and finds none free reads nothing: what its peer
        // sent waits in the stack (`SessionDatagramLink::waits_for_buffer`).
        // The count of the buffer's holders is read beside its bytes, so a payload that shares the
        // buffer is seen where the link would write below where it has read to.
        let pooled = buf.is_pooled();
        let Some((mut bytes, mut holders)) = buf.bytes_watched() else {
            return false;
        };
        let mut start = self.rx.spent.get();
        let mut held = self.rx.held.get();
        // A link whose end awaits the answer to its opening request reads it first, where its
        // frames will lie; nothing is handed over until it upgraded the connection.
        #[cfg(feature = "ws")]
        if self.framing.opening() && !self.open(bytes, &mut held, pooled) {
            self.rx.held.set(held);
            return false;
        }
        // Once a batch is lent, the front is read once more and only to say what lies behind it
        // for the next receive (`behind`): one reading of the front serves both. The part of a
        // batch the last receive found there is what a reading would find again, nothing having
        // been read since, so this receive reads the stream for the rest first.
        let mut lent = false;
        // The front is read at the end of a turn, so a receive that knows nothing of it starts as
        // past a unit of no bytes. A flag the first turn clears instead, false from the second
        // turn on, has the compiler copy the whole loop for the first.
        let mut unit = match self.rx.behind.get().need() {
            Some(need) => Front::Partial { need },
            None => Front::Skip(0),
        };
        let behind = loop {
            match unit {
                Front::Batch { .. } | Front::Skip(_) if lent => break Behind::WHOLE,
                Front::Partial { need } if lent => break Behind::part(need),
                _ if lent => break Behind::UNREAD,
                Front::Skip(used) => start = start.wrapping_add(used),
                Front::Batch { at, len, used } => {
                    let body = start.wrapping_add(at);
                    let end = body.wrapping_add(len);
                    self.rx.keeping.set(false);
                    f(bytes.get(body..end).unwrap_or_default());
                    // A batch kept is lent again by the next receive; one let go is passed over
                    // there.
                    if !self.rx.keeping.replace(false) {
                        start = start.wrapping_add(used);
                        self.framing.passed();
                    }
                    lent = true;
                }
                Front::TooLong => {
                    self.end(LostCause::PeerClosed);
                    break Behind::UNREAD;
                }
                // The peer's end inside the framing is answered as the framing answers it, with
                // what the link owes written first, and the link ends.
                // A send that holds the send half now writes what is owed itself.
                Front::Closed => {
                    if let Some(tx) = self.tx.try_hold() {
                        self.write_owed(&tx);
                    }
                    self.end(LostCause::PeerClosed);
                    break Behind::UNREAD;
                }
                Front::Partial { need } => {
                    // Nothing before the part of a batch is lent any more: it moves to the front,
                    // so the rest is read behind it and the whole batch fits where it lies.
                    if start > 0 {
                        // A payload may keep bytes of a lent batch below `start`, which a move
                        // or a start-over at the front would write: the part goes to another
                        // buffer of the pool instead, read where it was asked again once one is
                        // free. Asked here alone, where the front is written.
                        // Refused, the link reads the front again at its next receive and asks
                        // again; meanwhile it holds no input to take, so it waits for a buffer as a
                        // link the pool has none for does (`SessionDatagramLink::waits_for_buffer`)
                        // rather than turn on a part it cannot read.
                        // Only a buffer of a pool counts its holders.
                        let shared = holders.is_some_and(|count| {
                            count.get(core::sync::atomic::Ordering::Acquire) > 1
                        });
                        if shared {
                            if !buf.leave(start, held) {
                                break Behind::UNREAD;
                            }
                            (bytes, holders) = match buf.bytes_watched() {
                                Some(view) => view,
                                None => break Behind::UNREAD,
                            };
                            #[cfg(test)]
                            self.rx.switches.set(self.rx.switches.get() + 1);
                        }
                        // A buffer handed over whole has nothing behind its spent bytes, and
                        // starts over at its front with no move: what a stream that cuts its
                        // batches where they end finds at every read.
                        if !shared && start < held {
                            // `start < part.len()` is the one check `copy_within` makes of a
                            // range from `start` to a front it moves to, so it is decided here.
                            if let Some(part) = bytes.get_mut(..held) {
                                part.copy_within(start.., 0);
                            }
                            #[cfg(test)]
                            self.rx.moves.set(self.rx.moves.get() + 1);
                        }
                        #[cfg(test)]
                        self.rx.moved.set(self.rx.moved.get() + (held - start));
                        held = held.wrapping_sub(start);
                        start = 0;
                    }
                    let room = self.room_end(bytes, held, pooled);
                    match self.read_room(bytes.get_mut(held..room).unwrap_or_default(), pooled) {
                        Ok(Some(0)) => {
                            self.end(LostCause::PeerClosed);
                            break Behind::UNREAD;
                        }
                        // A read fills at most the room after `held`.
                        Ok(Some(n)) => held = held.wrapping_add(n),
                        // Nothing was added to the part of a batch the front found.
                        Ok(None) => break Behind::part(need),
                        Err(e) => {
                            self.error.set(e);
                            self.end(e.cause());
                            break Behind::UNREAD;
                        }
                    }
                    // Short of what the front needs, it would answer as it did: the stream is read
                    // for the rest without asking it, as zenoh-pico reads a batch whose size it has.
                    // `start` is a place before `held`, so the difference does not wrap.
                    if held.wrapping_sub(start) < need {
                        continue;
                    }
                }
            }
            unit = self.front_of(bytes, start, held, !lent);
        };
        self.rx.spent.set(start);
        self.rx.held.set(held);
        self.rx.behind.set(behind);
        // Nothing of the link's own is left in the buffer, no part of a batch and no batch kept:
        // a pooled buffer goes back for any link to read into. The facts of a part of a batch are
        // this link's (`held`, `spent`), so its buffer stays its own while one is there; no read
        // is posted into it (`Self::read_room`).
        if pooled && start == held {
            self.rx.spent.set(0);
            self.rx.held.set(0);
            buf.idle();
        }
        lent
    }

    /// Read the answer to the opening request the framing awaits into `bytes`, the receive buffer,
    /// behind the `held` bytes read before, without waiting: `true` once it upgraded the
    /// connection, what followed its head moved to the front and counted in `held`, and what the
    /// link owes written behind it. An answer that refuses the upgrade or does not fit the buffer,
    /// and a stream that ended or failed, end the link. Nothing was spent before the answer, so it
    /// lies at the front, and a read posted into the room behind it is handed the same room again;
    /// a buffer of a pool (`pooled`) is read in the call, as the rest of a batch is
    /// (`Self::read_room`).
    #[cfg(feature = "ws")]
    #[inline(never)]
    fn open(&self, bytes: &mut [u8], held: &mut usize, pooled: bool) -> bool {
        loop {
            match self.framing.open(bytes.get(..*held).unwrap_or_default()) {
                Some(Ok(head_len)) => {
                    if let Some(answered) = bytes.get_mut(..*held) {
                        if head_len <= answered.len() {
                            answered.copy_within(head_len.., 0);
                        }
                    }
                    *held = held.saturating_sub(head_len);
                    if let Some(tx) = self.tx.try_hold() {
                        self.write_owed(&tx);
                    }
                    return true;
                }
                Some(Err(())) => {
                    self.end(LostCause::PeerClosed);
                    return false;
                }
                None => {}
            }
            let room = bytes.get_mut(*held..).unwrap_or_default();
            if room.is_empty() {
                self.end(LostCause::PeerClosed);
                return false;
            }
            match self.read_room(room, pooled) {
                Ok(Some(0)) => {
                    self.end(LostCause::PeerClosed);
                    return false;
                }
                Ok(Some(n)) => *held = held.saturating_add(n),
                Ok(None) => return false,
                Err(e) => {
                    self.error.set(e);
                    self.end(e.cause());
                    return false;
                }
            }
        }
    }

    /// The unit at the front of what the buffer holds from `start` to `held`, as the framing reads
    /// it ([`StreamFraming::front`], `consume` as there). `start` and `held` are places of the
    /// buffer, `start` the earlier, and a batch it answers lies whole between them, so the sums the
    /// receive makes of it stay inside them.
    fn front_of(&self, bytes: &mut [u8], start: usize, held: usize, consume: bool) -> Front {
        #[cfg(test)]
        self.rx.fronts.set(self.rx.fronts.get() + 1);
        let held = bytes.get_mut(start..held).unwrap_or_default();
        #[cfg(feature = "transport-lowlatency")]
        if self.is_lean() {
            return front_lean(held, self.rx.len);
        }
        self.framing.front(held, self.rx.len, consume)
    }

    /// Whether the link frames its batches as the lean transport does ([`Self::lean_framing`]).
    #[cfg(feature = "transport-lowlatency")]
    #[inline(always)]
    fn is_lean(&self) -> bool {
        self.lean.load(Ordering::Acquire)
    }

    /// The room a send asks the session to leave in front of a batch: the framing's, or the lean
    /// transport's length once the link frames as it does.
    #[inline(always)]
    fn headroom(&self) -> usize {
        #[cfg(feature = "transport-lowlatency")]
        if self.is_lean() {
            return LEAN_LENGTH_BYTES;
        }
        self.framing.headroom()
    }

    /// [`StreamFraming::rest`], at the lean transport's length once the link frames as it does.
    #[cfg(feature = "session-unicast-accept")]
    #[inline(always)]
    fn rest(&self, part: &[u8]) -> Option<usize> {
        #[cfg(feature = "transport-lowlatency")]
        if self.is_lean() {
            return rest_lean(part);
        }
        self.framing.rest(part)
    }

    /// [`StreamFraming::seal`], at the lean transport's length once the link frames as it does.
    #[inline(always)]
    fn seal(&self, slot: &mut [u8], start: usize, end: usize) -> Option<(usize, usize)> {
        #[cfg(feature = "transport-lowlatency")]
        if self.is_lean() {
            return seal_lean(slot.get_mut(..end)?, start).map(|from| (from, end));
        }
        self.framing.seal(slot, start, end)
    }

    /// Whether the link owes the stream anything (a frame or the rest of one, or a unit of the
    /// framing's own). A send half another holder has now may be writing what is owed, and is
    /// answered as owing: a question that waits for nothing never takes for paid a debt a send
    /// beside it is paying.
    fn owes(&self) -> bool {
        match self.tx.try_hold() {
            Some(tx) => self.owes_held(&tx),
            None => true,
        }
    }

    /// `sent`, what the copying send answered for a frame of this link handed over as bytes,
    /// checked in a debug build against what the link holds: whether the flow sent it or the link
    /// it is a variant of (`crate::link_body::LinkBody`).
    pub(crate) fn copied(&self, sent: LinkSendOutcome) -> LinkSendOutcome {
        // A link that owes its stream nothing has every slot out with the session, which holds one
        // for each of its conduits at most, open or kept: one that lends the slots its session needs has one
        // more for this frame.
        debug_assert!(
            sent != LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot)
                || self.owes()
                || self.tx.shared_slots() < SESSION_TX_SLOTS,
            "a stream link that lends its session's slots and owes nothing had none for a frame"
        );
        sent
    }

    /// [`Self::owes`], under `tx`, the hold of the send half. Out of line: every step that asks
    /// whether the link owes its stream asks here, one body for all.
    #[inline(never)]
    fn owes_held(&self, tx: &TxHold<'_, C>) -> bool {
        tx.owed().get().is_some()
            || tx.waiting().get().is_some()
            || tx.last().get().is_some() && !tx.last_held()
            || self.framing.owes_control()
    }

    /// Whether a write to the stream returns without waiting for it: always for a stream that
    /// writes without waiting ([`StreamSocket::WRITES_NOW`]), and for one that does not only while
    /// it says it has room now. A write is made under the holds a send is made under, so one that
    /// could wait for the peer is left owed for the next step instead. Never while the link awaits
    /// the answer to its opening request: what it is handed is owed until the answer upgrades it.
    fn may_write(&self) -> bool {
        !self.framing.opening() && (self.socket.writes_now() || self.socket.wait_writable(0).0)
    }

    /// Write the framing's own units, once no frame is owed before them: `true` once nothing
    /// of them is left (or the stream failed, which ends the link).
    fn write_control(&self, tx: &TxHold<'_, C>) -> bool {
        match self.framing.write_control(&mut |bytes| {
            let taken = self.socket.write(bytes)?;
            tx.took(taken);
            Ok(taken)
        }) {
            Ok(done) => done,
            Err(e) => {
                self.fail(tx, e);
                true
            }
        }
    }

    /// Write what the link owes the stream, the rest of its frame and then the framing's own units,
    /// without waiting: `true` once nothing is owed (or the link has ended, which gives back
    /// whatever it held), `false` when the stream took less than all of it (or would not take
    /// bytes without waiting), the rest still owed for the next step that finds it room.
    fn write_owed(&self, tx: &TxHold<'_, C>) -> bool {
        loop {
            if self.lost.gone() {
                self.drop_owed(tx);
                return true;
            }
            // A unit of the framing's own the stream took part of is finished before a frame
            // starts: a frame's bytes inside it would make the stream no unit the peer reads.
            if self.framing.control_begun() {
                if !(self.may_write() && self.write_control(tx)) {
                    return false;
                }
                continue;
            }
            let Some(mut front) = tx.owed().get() else {
                // The frame that waited is begun where the one before it ended.
                if let Some(next) = tx.waiting().take() {
                    tx.owed().set(Some(next));
                    continue;
                }
                // Then the Close, in the slot the frames before it gave back, once no send place
                // keeps a batch to leave before it.
                if let Some(close) = tx.last().get().filter(|_| !tx.last_held()) {
                    if !self.begin_last(tx, close) {
                        return false;
                    }
                    continue;
                }
                return !self.framing.owes_control() || self.may_write() && self.write_control(tx);
            };
            if !self.may_write() {
                return false;
            }
            // SAFETY: the slot is held by the link, out of its pool until the line below that
            // finds it written or `drop_owed` gives it back, so nothing writes it.
            let rest = unsafe { tx.region().held(front.slot, front.from, front.end) };
            let want = rest.len();
            #[cfg(feature = "quic")]
            let written = self.socket.write_lane(rest, front.lane);
            #[cfg(not(feature = "quic"))]
            let written = self.socket.write(rest);
            match written {
                Ok(taken) => {
                    tx.took(taken);
                    if taken < want {
                        front.from = front.from.saturating_add(taken);
                        // What the stream did not take waits in the link's own slot, not in one
                        // its session's other links share.
                        #[cfg(feature = "session-unicast-accept")]
                        {
                            front.slot = tx.region().settle(front.slot, front.from, front.end);
                        }
                        tx.owed().set(Some(front));
                        return false;
                    }
                    tx.owed().set(None);
                    tx.region().release(front.slot);
                }
                Err(e) => {
                    self.fail(tx, e);
                    return true;
                }
            }
        }
    }

    /// Give back what the link holds for the stream: the link has ended, and nothing it owed
    /// will be written. Out of line: every way a link ends comes here, one body for all of them.
    #[inline(never)]
    fn drop_owed(&self, tx: &TxHold<'_, C>) {
        tx.last().set(None);
        if let Some(owed) = tx.owed().take() {
            tx.region().release(owed.slot);
        }
        if let Some(waiting) = tx.waiting().take() {
            tx.region().release(waiting.slot);
        }
    }

    /// The stream failed a write with `error`: the link ends, REPORTED and not swallowed.
    fn fail(&self, tx: &TxHold<'_, C>, error: SocketFault) {
        self.error.set(error);
        self.end(error.cause());
        self.drop_owed(tx);
    }

    // The question never waits: it is asked under the session's lock of the conduit, which the
    // read that steps the link takes too to answer its peer, so a wait for the stream here would
    // keep the stream's peer from being read. The link writes what it owes as far as the stream
    // takes it now, and has room while its store has the memory for a slot (`claimable`): a frame
    // the stream does not take is owed in its slot, so a stream that is full shows as slots that
    // are out. Behind a frame still owed a droppable message has no room, and one that may not be
    // dropped has room while the link lends a slot to owe it in. The question waits for the send
    // half whatever its message, as a send does: the half is a book, not a transmit lock. Its
    // holders are a send on the link, which the place the link's sends are made under (the face's
    // or the session's) keeps from standing beside this question, and the read's writes and looks
    // at what the link owes, which never wait; so a half found held is the read's, and taken for
    // congestion it would drop with success a message no send stood in front of. A droppable
    // message behind another send is the place's to judge, as zenoh-pico's put tries its
    // transport's transmit lock, which its read task never takes
    // (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @
    // `return _z_mutex_try_lock(&ztc->_mutex_tx);`). One that may not be dropped is lent a slot to
    // write it in, its reserved slot too for a message that may take it: the frame is offered
    // behind the one owed, and its send place keeps it until the link can begin it; a frame whose
    // sender keeps nothing waits in the link behind the owed one while no other waits there. A
    // message that finds no room is the sender's to wait for, with none of the session's holds.
    // A link that has ended answers room, so the send that follows reports the end. With `lend`
    // the room is taken as it is found: the slot is lent under the same hold of the region that
    // found it free, and a link that lends none has no room.
    fn room_for(
        &self,
        priority: Priority,
        wait: RoomWait,
        lend: bool,
    ) -> (RoomAnswer, Option<TxLent>) {
        let congested = (RoomAnswer::at_once(LinkRoom::Congested), None);
        let tx = self.tx.hold();
        let owed_written = self.write_owed(&tx);
        if self.lost.gone() {
            return (RoomAnswer::at_once(LinkRoom::Free), None);
        }
        // Nothing is begun behind a frame still owed. A message that must not be dropped has room
        // there where its session keeps what the link refuses to begin, and waits in its place,
        // or while no frame waits behind the owed one, where it waits in the link; elsewhere it
        // waits for the owed frame to be written.
        let kept_behind = !wait.is_droppable()
            && (wz_session_core::link::SESSION_KEEPS_REFUSED || tx.waiting().get().is_none());
        if !(owed_written || kept_behind) {
            return congested;
        }
        if !lend {
            return if tx.region().claimable_for(priority) {
                (RoomAnswer::at_once(LinkRoom::Free), None)
            } else {
                congested
            };
        }
        match tx.region().lend_for(self.headroom(), priority) {
            Some(lent) => (RoomAnswer::at_once(LinkRoom::Free), Some(lent)),
            None => congested,
        }
    }
}

// The entries of the link this flow is a variant of (`crate::link_body::LinkBody`), which answers
// each call through them and is the one link type: each entry with more than a field to read is out
// of line on the heap profile, so the body's tag test calls it and copies none of it in.
impl<P, C: CellFlag> StreamFlow<P, C> {
    // The bytes are copied into a slot the link lends and sent as one, so a frame handed over as
    // bytes takes the steps of a lent one, and the stream's answer to it is a lent frame's. The
    // heap profile's link sends through its own type's slot entries instead
    // (`LinkBody::send_blocking`).
    #[cfg(any(test, not(all(feature = "alloc", not(feature = "session-slot")))))]
    pub(crate) fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        self.copied(crate::link_storage::send_copied(
            self,
            bytes,
            reliability,
            Priority::DEFAULT,
        ))
    }

    // The room is the link's own answer (`Self::room_for`), a question that never waits. Out of
    // line where the link is reached through its table, which the session asks through the
    // entries the trait derives from this one (`wait_for_room_for`): two entries, one body.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    pub(crate) fn wait_for_room(&self, priority: Priority, wait: RoomWait) -> RoomAnswer {
        self.room_for(priority, wait, false).0
    }

    // The room and the slot are one take of the link's region, under its one hold: a slot of a
    // pool is not left free between the answer and the frame's acquire for another link to take.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    pub(crate) fn wait_for_room_lent(
        &self,
        class: Reliability,
        priority: Priority,
        wait: RoomWait,
    ) -> (RoomAnswer, Option<TxLent>) {
        #[cfg(feature = "quic")]
        if self.carries_apart(class) {
            return self.room_apart(priority, true);
        }
        #[cfg(not(feature = "quic"))]
        let _ = class;
        self.room_for(priority, wait, true)
    }

    // A frame carried apart asks for the room of its own carriage, not the streams'.
    #[cfg(feature = "quic")]
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    pub(crate) fn wait_for_room_for(
        &self,
        class: Reliability,
        priority: Priority,
        wait: RoomWait,
    ) -> RoomAnswer {
        if self.carries_apart(class) {
            self.room_apart(priority, false).0
        } else {
            self.room_for(priority, wait, false).0
        }
    }

    // The session encodes a batch straight into the driver's own storage behind the room its
    // length takes, and the length is written there at the send: length and batch are one write
    // from the slot, and no buffer is allocated for either.
    //
    // A frame the stream has not taken whole keeps its slot until it is written. A link lent one
    // slot, as zenoh-pico keeps one write buffer, finds it held by the batch it has just sent
    // whenever a message follows it (a Close after the drain of the open batch); so a link with no
    // slot free writes what it owes first, as far as the stream takes it without waiting, and lends
    // the slot that frees. One the stream frees none for is refused, as before. The slot and its
    // memory are one answer of the link's region, under the hold that lends it.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    pub(crate) fn tx_lend(&self, _want: usize, priority: Priority) -> Option<TxLent> {
        let tx = self.tx.hold();
        let headroom = self.headroom();
        if let Some(lent) = tx.region().lend_for(headroom, priority) {
            return Some(lent);
        }
        if self.owes_held(&tx) && self.write_owed(&tx) {
            return tx.region().lend_for(headroom, priority);
        }
        None
    }

    // A frame is begun only once the link owes nothing before it: the rest of the frame it began
    // last, the frame waiting behind that, and the framing's own units, which are written between
    // frames. Behind them the frame is not sealed, nothing of it read, and the slot stays its
    // sender's; so frames leave whole, one after another, whichever conduit each is of.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    pub(crate) fn tx_offer(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
    ) -> Option<LinkSendOutcome> {
        self.begin(slot, start, len, reliability, priority, false)
    }

    // A frame no send place keeps (a KeepAlive, a handshake's message, a frame handed over as
    // bytes) is not told to come back: behind what the link owes it waits sealed in the link.
    // Upstream's tx task writes a KeepAlive between the batches it writes, at the control
    // priority, outside the transmit pipeline (`io/zenoh-transport/src/unicast/universal/link.rs`
    // @ `let message: TransportMessage = KeepAlive.into();`, written by
    // `link.send(&message, Some(Priority::Control))`), and the waiting frame is that write. One
    // waits: a KeepAlive behind a frame the link owes or holds waiting is answered sent, and any
    // other frame waits for the stream until the waiting one is begun (`Self::begin`). A Close
    // is kept apart as the link's last write (`Self::tx_last`).
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    pub(crate) fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        // A frame handed over to wait is always answered (`Self::begin`).
        self.begin(slot, start, len, reliability, priority, true)
            .unwrap_or(LinkSendOutcome::Dropped(LinkDropCause::NoRoom))
    }

    // The Close is the link's last write: its two bytes are kept apart, no slot held for them, and
    // written behind what the link owes, what waits behind that, and what the session's send
    // places keep for the link, which the link holds it for (`hold_last`). A link has one Close to
    // write, so one that finds another kept is answered sent. Upstream writes no Close on a link
    // it takes down as unresponsive (`io/zenoh-transport/src/unicast/universal/tx.rs` @
    // `// Do not enqueue a Close frame on an unresponsive pipeline:`), whose push could wait for
    // a batch without end; nothing here waits, so the peer is told why.
    pub(crate) fn tx_last(&self, close: &[u8]) -> LinkSendOutcome {
        let Ok(close) = <[u8; CLOSE_BYTES]>::try_from(close) else {
            return LinkSendOutcome::Dropped(LinkDropCause::Oversize);
        };
        let tx = self.tx.hold();
        if tx.last().get().is_none() {
            tx.last().set(Some(close));
        }
        self.write_owed(&tx);
        if self.lost.gone() {
            LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
        } else {
            LinkSendOutcome::Sent
        }
    }

    pub(crate) fn tx_kept_none(&self) {
        let tx = self.tx.hold();
        tx.hold_last().set(false);
        self.write_owed(&tx);
    }

    pub(crate) fn set_lease(&self, lease_ms: u64) {
        self.tx
            .hold()
            .lease_ms()
            .set(u32::try_from(lease_ms).unwrap_or(u32::MAX));
    }

    /// Whether the frame `start .. start + len` of `slot` is a bare KeepAlive: its one byte is the
    /// message's header, which carries no flag.
    fn keep_alive(tx: &TxHold<'_, C>, slot: TxSlot, start: usize, len: usize) -> bool {
        let (base, capacity) = tx.region().storage(slot);
        len == 1
            && start < capacity
            // SAFETY: the slot was lent to the sender, who wrote the frame in it and handed it
            // over; it is the link's from here, and `start` lies inside it.
            && unsafe { *base.add(start) } == wz_session_core::wire_const::T_MID_KEEP_ALIVE
    }

    /// The frame `start .. start + len` of `slot` sealed where it lies by the framing
    /// ([`Self::seal`]) and owed at `lane` from its head to its end, or `None` where the framing
    /// refuses it, the slot given back.
    // Out of line: a frame and the Close kept last are sealed by one body, which masks a frame of a
    // framing that masks.
    #[inline(never)]
    fn seal_in(
        &self,
        tx: &TxHold<'_, C>,
        slot: TxSlot,
        start: usize,
        len: usize,
        lane: Priority,
    ) -> Option<Owed> {
        let sealed = tx
            .region()
            .seal(slot, start, len, |bytes, at, end| self.seal(bytes, at, end));
        if sealed.is_none() {
            tx.region().release(slot);
        }
        sealed.map(|(from, end)| Owed::new(slot, from, end, lane))
    }

    /// Begin `close`, the Close kept as the link's last write, in a slot the link lends, owed from
    /// here: `false` while no slot is free, the Close still kept.
    fn begin_last(&self, tx: &TxHold<'_, C>, close: [u8; CLOSE_BYTES]) -> bool {
        let Some(lent) = tx.region().lend_for(self.headroom(), Priority::Control) else {
            return false;
        };
        tx.last().set(None);
        let slot = lent.grant.slot;
        let start = lent.grant.headroom;
        if start
            .checked_add(CLOSE_BYTES)
            .is_none_or(|end| end > lent.len)
        {
            tx.region().release(slot);
            return true;
        }
        // SAFETY: the slot was lent just now and is the link's alone; the Close goes behind its
        // headroom, which with it is inside it.
        unsafe {
            core::ptr::copy_nonoverlapping(close.as_ptr(), lent.base.add(start), CLOSE_BYTES);
        }
        tx.owed()
            .set(self.seal_in(tx, slot, start, CLOSE_BYTES, Priority::Control));
        true
    }

    /// Begin the frame `start .. start + len` of `slot` once nothing is owed before it, or, with
    /// `wait`, seal it to wait behind what is owed, once no other frame waits there. `None`,
    /// only without `wait`, leaves the slot its sender's, nothing of it read.
    fn begin(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
        wait: bool,
    ) -> Option<LinkSendOutcome> {
        #[cfg(feature = "quic")]
        if self.carries_apart(reliability) {
            return Some(self.send_apart(slot, start, len));
        }
        #[cfg(not(feature = "quic"))]
        let _ = reliability;
        let mut tx = self.tx.hold();
        let mut clear = self.write_owed(&tx);
        // A KeepAlive behind a frame the link owes or holds waiting is answered sent and not
        // written: that frame speaks the line once written, as upstream's tracker is reset by
        // every batch its tx task writes (`keep_alive_tracker.reset();`) and zenoh-pico sends
        // none in a period it transmitted in
        // (`vendor/zenoh-pico/src/transport/unicast/lease.c` @ `if (!ztu->_common._transmitted) {`).
        // It holds no slot and leaves the waiting cell to a frame that has something to say.
        if wait
            && !clear
            && (tx.owed().get().is_some() || tx.waiting().get().is_some())
            && Self::keep_alive(&tx, slot, start, len)
        {
            tx.region().release(slot);
            return Some(LinkSendOutcome::Sent);
        }
        // A frame no place keeps, behind one that waits already, waits here for the stream to take
        // what is before it: a window's batch the session flushes without asking for room first
        // finds the cell taken, and is not to be lost there. zenoh-pico's sender writes its batch
        // under the transmit lock until the stream took all of it
        // (`vendor/zenoh-pico/src/link/link.c` @ `if (link_is_streamed && wb != n) {`), the lock a
        // message that may not be dropped waits for
        // (`vendor/zenoh-pico/src/transport/common/tx.c` @
        // `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);`).
        // pico's peer is read by a task of its own meanwhile; a cooperative link whose read
        // shares the sender's thread is not read while it waits, so two ends that each fill the
        // other's stream would wait for each other for good. The wait ends with the session's
        // lease of time in which the stream took none of what the link owes, and the link ends as
        // lost, as upstream's link ends once its lease runs out
        // (`io/zenoh-transport/src/unicast/universal/link.rs` @
        // `bail!("{link}: expired after {} milliseconds", lease_tracker.timeout().as_millis());`);
        // every byte the stream takes starts the lease again. The half is let go of for each wait,
        // as no holder waits for its stream inside its hold: a send or a read of the link on
        // another thread holds it meanwhile, and none spins for it while the stream is full; the
        // stack's own wait for room is what wakes this one.
        let lease_us = u64::from(tx.lease_ms().get()).saturating_mul(1_000);
        let mut stalled_us = 0u64;
        while wait && !clear && tx.waiting().get().is_some() {
            if stalled_us >= lease_us {
                // What the link owes is given back by the write that finds it gone.
                self.end(LostCause::Timeout);
                clear = self.write_owed(&tx);
                continue;
            }
            let before = tx.taken();
            drop(tx);
            let (_, waited_us) = self.socket.wait_writable(SERVICE_WAIT_US);
            tx = self.tx.hold();
            clear = self.write_owed(&tx);
            stalled_us = if tx.taken() == before {
                stalled_us.saturating_add(waited_us)
            } else {
                0
            };
        }
        if !(clear || wait && tx.waiting().get().is_none()) {
            // Only an offer comes here: a frame handed over to wait waited above until the cell
            // was free. A sender that keeps what is refused offers it again: the Close waits for it.
            debug_assert!(!wait, "a frame handed over to wait is never refused");
            tx.hold_last().set(true);
            return None;
        }
        // The framing seals the batch in the slot: its head written into the headroom and, for a
        // framing that masks, the batch masked where it lies.
        let Some(frame) = self.seal_in(&tx, slot, start, len, priority) else {
            return Some(LinkSendOutcome::Dropped(LinkDropCause::Oversize));
        };
        if clear {
            // Owed before a byte of it is written, and written as what is owed is: taken whole,
            // the slot goes back; taken in part or not at all, the rest is owed for the next step
            // that finds the stream room. A link that has ended gives the slot back here.
            tx.owed().set(Some(frame));
            self.write_owed(&tx);
        } else {
            tx.waiting().set(Some(frame));
        }
        Some(if self.lost.gone() {
            LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
        } else {
            LinkSendOutcome::Sent
        })
    }

    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    pub(crate) fn tx_slot_abort(&self, slot: TxSlot) {
        self.tx.hold().region().release(slot);
    }

    #[cfg(feature = "session-unicast-accept")]
    pub(crate) fn tx_slot_spare(&self) -> bool {
        self.tx.spare()
    }

    #[cfg(feature = "session-unicast-accept")]
    pub(crate) fn tx_slot_claimable(&self) -> bool {
        self.tx.claimable()
    }

    pub(crate) fn tx_reserve(&self, on: bool) -> bool {
        self.tx.hold().region().set_reserve(on)
    }

    pub(crate) fn open_blocking(&self) {}

    // The session's Close frame has been handed over; the stream ends behind it, and the peer
    // reads the end. What the link still owes is tried once more, without waiting, and what the
    // stream does not take then is not written: the peer reads a frame cut short by the end of
    // the stream, which it takes as the end.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    pub(crate) fn close_blocking(&self) {
        let tx = self.tx.hold();
        tx.hold_last().set(false);
        self.framing.closing();
        self.write_owed(&tx);
        self.socket.shutdown();
        self.end(LostCause::PeerClosed);
        self.drop_owed(&tx);
    }

    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    pub(crate) fn link_ends(&self) -> Option<LinkEnds<'_>> {
        self.framing.link_ends(self.socket.ends())
    }

    #[cfg(all(feature = "alloc", not(feature = "link-interfaces")))]
    pub(crate) fn link_subject(&self) -> Option<&wz_session_core::link::LinkSubject> {
        self.framing.subject(self.socket.ends())
    }

    #[cfg(feature = "link-interfaces")]
    pub(crate) fn link_subject(&self) -> Option<&wz_session_core::link::LinkSubject> {
        self.subject.as_ref()
    }

    pub(crate) fn peer_credential_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        self.socket.peer_credential_zid()
    }

    pub(crate) fn batch_length_prefixed(&self) -> bool {
        self.framing.length_prefixed()
    }

    // A driver whose frame storage is declared is bounded by it: the batch it sends is at most a
    // slot. A batch is counted with its length, as the session's budget counts it (it takes the
    // length's room out of the batch itself, `batch_envelope_bytes`), so the bound is the whole
    // slot. One that lends nothing builds no frame in its storage and takes any batch the session
    // hands it.
    #[cfg_attr(all(feature = "alloc", not(feature = "session-slot")), inline(never))]
    pub(crate) fn link_mtu(&self) -> usize {
        if self.tx.lends() {
            self.framing.mtu(self.tx.slot_len())
        } else {
            DEFAULT_LINK_MTU
        }
    }

    // The receive buffer bounds the batch whatever the send side lends: a batch is counted with
    // its length, and the buffer holds both.
    pub(crate) fn link_rx_capacity(&self) -> usize {
        self.framing.rx_capacity(self.rx.len).min(DEFAULT_LINK_MTU)
    }

    // The batch is settled once the session is established: the stream is told the most one frame
    // of it takes, so a stream that holds what its peer has not taken answers room for a frame of
    // that batch rather than for the largest a stream carries.
    pub(crate) fn shape_tx_queue(&self, shape: wz_session_core::link::TxQueueShape) {
        if let Some(frame) = self.framing.frame_bound(shape.batch_bytes) {
            self.socket.set_send_low_water(frame);
        }
    }
}

// The frames of a class the connection carries apart (`StreamSocket::apart_mtu`): the session's
// best-effort frames on a QUIC connection that agreed on the datagram companion, as upstream pairs
// its QUIC link with a datagram link over the same connection
// (`io/zenoh-links/zenoh-link-quic/src/unicast.rs` @ `Ok(LinkUnicast(NewLink::MixedReliability {`).
// Each leaves whole, at once and with no length before it, ahead of whatever the streams owe.
#[cfg(feature = "quic")]
impl<P, C: CellFlag> StreamFlow<P, C> {
    /// The longest frame of `class` the connection carries apart, `None` for a class its
    /// streams carry: the reliable class too on a connection with no stream
    /// (`StreamSocket::apart_only`).
    fn apart_mtu(&self, class: Reliability) -> Option<usize> {
        match class {
            Reliability::BestEffort => self.socket.apart_mtu(),
            Reliability::Reliable if self.socket.apart_only() => self.socket.apart_mtu(),
            Reliability::Reliable => None,
        }
    }

    pub(crate) fn carries_apart(&self, class: Reliability) -> bool {
        self.apart_mtu(class).is_some()
    }

    // A frame carried apart has no length, so the slot's room for one is its own bound too.
    pub(crate) fn link_mtu_for(&self, class: Reliability) -> usize {
        match self.apart_mtu(class) {
            Some(mtu) => mtu.min(self.link_mtu().saturating_sub(self.framing.headroom())),
            None => self.link_mtu(),
        }
    }

    pub(crate) fn batch_length_prefixed_for(&self, class: Reliability) -> bool {
        !self.carries_apart(class) && self.batch_length_prefixed()
    }

    // The streams' writes are the session's hand-overs (`StreamSocket::WRITES_NOW`); only the
    // carriage apart has a last word of its own to report.
    pub(crate) fn ms_since_wire_write_for(&self, class: Reliability) -> Option<u64> {
        if self.carries_apart(class) {
            self.socket.ms_since_apart()
        } else {
            None
        }
    }

    /// The room of a frame carried apart: a slot to encode it in, whatever the streams owe, since
    /// the connection takes the frame whole and at once. The send half is waited for whatever the
    /// message, as the streams' question waits for it (`Self::room_for`). A link that has ended
    /// answers room, so the send that follows reports the end; with `lend` the slot is taken as
    /// it is found.
    fn room_apart(&self, priority: Priority, lend: bool) -> (RoomAnswer, Option<TxLent>) {
        let congested = (RoomAnswer::at_once(LinkRoom::Congested), None);
        let tx = self.tx.hold();
        if self.lost.gone() {
            return (RoomAnswer::at_once(LinkRoom::Free), None);
        }
        if !lend {
            return if tx.region().claimable_for(priority) {
                (RoomAnswer::at_once(LinkRoom::Free), None)
            } else {
                congested
            };
        }
        match tx.region().lend_for(self.framing.headroom(), priority) {
            Some(lent) => (RoomAnswer::at_once(LinkRoom::Free), Some(lent)),
            None => congested,
        }
    }

    /// Send the frame `start .. start + len` of `slot` apart, its slot back at once.
    fn send_apart(&self, slot: TxSlot, start: usize, len: usize) -> LinkSendOutcome {
        let tx = self.tx.hold();
        if self.lost.gone() {
            tx.region().release(slot);
            return LinkSendOutcome::Dropped(LinkDropCause::WriterGone);
        }
        let Some(frame) = tx.region().take(slot, start, len) else {
            return LinkSendOutcome::Dropped(LinkDropCause::Oversize);
        };
        match self.socket.send_apart(frame) {
            Ok(true) => LinkSendOutcome::Sent,
            Ok(false) => LinkSendOutcome::Dropped(LinkDropCause::Oversize),
            Err(error) => {
                self.fail(&tx, error);
                LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
            }
        }
    }
}

// The slot entries the copying send writes a frame through (`crate::link_storage::send_copied`),
// answered as the flow answers them for its link.
impl<P, C: CellFlag> crate::link_storage::SlotLink for StreamFlow<P, C> {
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

impl<P, C: CellFlag> StreamFlow<P, C> {
    pub(crate) fn service(&self) {
        // What the link owes the stream is written as far as the stream takes it, every step, unless
        // a send holds the send half now: that send writes it, and the read does not wait for it.
        if let Some(tx) = self.tx.try_hold() {
            if self.owes_held(&tx) {
                self.write_owed(&tx);
            }
        }
        // A whole batch already held (the last read brought two), or the rest behind a buffer the
        // last read filled, is read without waiting, and a link its owner waits on does not wait
        // here. A link that still owes the stream waits its
        // tick for room instead of for input, and writes on when it has some.
        if !self.lost.gone() && !self.input_held() && !self.owner_waits_input() {
            // A link that awaits its opening answer writes nothing until it arrives.
            if !self.owes() || self.framing.opening() {
                self.socket.wait_readable(SERVICE_WAIT_MS);
            } else if self.socket.wait_writable(SERVICE_WAIT_US).0 {
                if let Some(tx) = self.tx.try_hold() {
                    self.write_owed(&tx);
                }
            }
        }
    }

    pub(crate) fn holds_input(&self) -> bool {
        self.input_held()
    }

    // A buffer the last read filled holds the part of a batch whose rest is still in the stream.
    pub(crate) fn holds_whole_unit(&self) -> bool {
        self.rx.behind.get() == Behind::WHOLE
    }

    #[cfg(feature = "session-unicast-accept")]
    pub(crate) fn waits_for_buffer(&self) -> bool {
        self.rx.buf.try_borrow().is_ok_and(|buf| buf.starved())
    }

    // A link that awaits the answer to its opening request writes nothing whatever room the
    // stream has, so what it owes is no reason to wait for room: a wait on room would end at
    // once, and again, until the answer its receive reads (`Self::open`) arrived.
    pub(crate) fn owes_write(&self) -> bool {
        !self.framing.opening() && self.owes()
    }

    // A send half another holder has is that holder's to tell of as it lets go.
    pub(crate) fn owes_write_if_free(&self) -> Option<bool> {
        if self.framing.opening() {
            return Some(false);
        }
        self.tx.try_hold().map(|tx| self.owes_held(&tx))
    }

    pub(crate) fn write_owed_now(&self) {
        if let Some(tx) = self.tx.try_hold() {
            if self.owes_held(&tx) {
                self.write_owed(&tx);
            }
        }
    }

    // A batch lies in the link's own receive buffer until the link moves what follows it to the
    // front: a batch kept is left where it lies, and costs no copy.
    pub(crate) fn keeps_input(&self) -> bool {
        true
    }

    pub(crate) fn keep(&self) {
        self.rx.keeping.set(true);
    }

    // Only zenoh's own framing carries the lean transport's length: a framing that frames its
    // messages itself (a WebSocket's, a serial line's) carries a lean unit as any batch, as
    // upstream's lean transport writes a length on a streamed link alone
    // (`io/zenoh-transport/src/unicast/lowlatency/link.rs` @ `if is_streamed {`).
    #[cfg(feature = "transport-lowlatency")]
    pub(crate) fn lean_framing(&self) {
        if self.framing.length_prefixed() {
            self.lean.store(true, Ordering::Release);
        }
    }

    // The receive buffer is written by a receive alone (`receive`: its read of the stream and the
    // move to the front before it), never by a service, which waits and writes what is owed, so
    // what a receive lent lies there until the link is next asked to receive.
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

    #[cfg(all(feature = "quic", not(feature = "session-slot")))]
    pub(crate) fn step_due_ms(&self) -> Option<u64> {
        self.socket.step_due_ms()
    }

    #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
    pub(crate) fn expiry_left_ms(&self) -> Option<u64> {
        self.socket.expiry_left_ms()
    }

    // Whoever waits for input, room is the socket's alone: the driver queues nothing of its own
    // ahead of it (`wait_for_room` asks the socket too, unless the last write already said the
    // stream had room), so a wait on the socket from outside answers what the session's own wait
    // would.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn room_wait(&self) -> Option<WaitOn> {
        self.socket.room_wait()
    }

    pub(crate) fn recv_with(&self, f: &mut dyn FnMut(&[u8])) -> bool {
        self.receive(f)
    }

    pub(crate) fn lost(&self) -> Option<LostCause> {
        self.lost.get()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::collections::VecDeque;
    use std::vec::Vec;
    use wz_session_core::link::LinkEndpoints;

    /// A dial and a listener that size no socket refuse an endpoint that states a buffer before
    /// they connect or bind, and dial one that states none, or no endpoint at all. Turned red by a
    /// provided form that drops the keys and dials anyway.
    #[cfg(feature = "stream-socket-buffers")]
    #[test]
    fn a_dial_that_sizes_nothing_refuses_an_endpoint_that_states_a_buffer() {
        use wz_session_core::locator_grammar::StreamBuffers;
        struct Plain(Cell<u32>);
        impl StreamDial for Plain {
            type Stream = NoStream;
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            type Listener = crate::stream_link::NoListen<NoStream>;
            fn dial(&self, _to: SocketAddr) -> Result<NoStream, LinkOpenError> {
                self.0.set(self.0.get() + 1);
                Err(LinkOpenError::Refused)
            }
        }
        let plain = Plain(Cell::new(0));
        let to = SocketAddr::from(([127, 0, 0, 1], 7447));
        let sized = DialPeer::of("tcp/127.0.0.1:7447#so_rcvbuf=4096");
        assert!(matches!(
            plain.dial_for(to, sized),
            Err(LinkOpenError::Unsupported)
        ));
        assert!(matches!(
            plain.dial_started_for(to, sized),
            Err(LinkOpenError::Unsupported)
        ));
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        assert!(matches!(
            plain.listen_for(to, "tcp/127.0.0.1:7447#so_sndbuf=1"),
            Err(LinkOpenError::Unsupported)
        ));
        assert_eq!(plain.0.get(), 0, "nothing dialled");
        assert!(matches!(
            plain.dial_for(to, DialPeer::of("tcp/127.0.0.1:7447")),
            Err(LinkOpenError::Refused)
        ));
        assert!(matches!(
            plain.dial_for(to, DialPeer::NONE),
            Err(LinkOpenError::Refused)
        ));
        assert_eq!(
            plain.0.get(),
            2,
            "CONTROL: an endpoint of no buffer is dialled"
        );
        assert_eq!(
            endpoint_buffers("tcp/127.0.0.1:7447#so_sndbuf=1;so_rcvbuf=2"),
            Ok(StreamBuffers {
                send: Some(1),
                receive: Some(2),
            })
        );
        assert_eq!(endpoint_buffers(""), Ok(StreamBuffers::NONE));
    }

    /// The place of the tests' links: each stream they hold one in, as a composer states it.
    #[cfg(feature = "posted-reads")]
    type Tested = crate::erased_socket::OneOf<Pipe, Posting>;
    /// See the form with posted reads, which has a posting stream beside the pipe.
    #[cfg(not(feature = "posted-reads"))]
    type Tested = Pipe;

    /// The link the tests make, over the streams of [`Tested`].
    type StreamFlow = super::StreamFlow<Tested>;

    /// The locator pair a reader of the link writes its ends as, `None` while it names none.
    fn endpoints<P, C: CellFlag>(link: &super::StreamFlow<P, C>) -> Option<LinkEndpoints> {
        link.link_ends()?.endpoints().ok()
    }

    /// A secure channel reports the connection's two addresses under its own protocol, which a
    /// row names as it names any IP end. Turned red by ends that keep the connection's protocol,
    /// or lose an address.
    #[test]
    fn a_channel_reports_the_connections_ends_under_its_own_protocol() {
        let local = SocketAddr::from(([10, 0, 0, 2], 40_000));
        let peer = SocketAddr::from(([10, 0, 0, 1], 7447));
        let tcp = StreamEnds::Ip {
            proto: LinkProto::Tcp,
            local,
            peer,
        };
        let tls = tcp.speaking(LinkProto::Tls);
        assert_eq!(
            tls,
            StreamEnds::Ip {
                proto: LinkProto::Tls,
                local,
                peer
            }
        );
        assert_eq!(tls.ip(), Some((local, peer)));
        assert!(tls.fit());
        #[cfg(feature = "alloc")]
        assert_eq!(
            tls.subject().kind,
            Some(wz_session_core::link::LinkKind::Tls)
        );
    }

    /// The ends of a QUIC connection are its two addresses under `quic/`, with no keys, and a link
    /// over it reports itself a QUIC link. Turned red by ends written under another scheme, or a
    /// subject of another kind.
    #[cfg(feature = "quic")]
    #[test]
    fn a_quic_connection_reports_its_ends_under_quic() {
        let local = SocketAddr::from(([10, 0, 0, 2], 40_000));
        let peer = SocketAddr::from(([10, 0, 0, 1], 7447));
        for (datagrams, kind, rel) in [
            (false, wz_session_core::link::LinkKind::Quic, ""),
            (
                true,
                wz_session_core::link::LinkKind::QuicDatagram,
                "?rel=0",
            ),
        ] {
            let ends = StreamEnds::Quic {
                local,
                peer,
                datagrams,
            };
            assert_eq!(ends.ip(), Some((local, peer)));
            assert!(ends.fit());
            assert_eq!(ends.speaking(LinkProto::Tls), ends);
            assert_eq!(ends.subject().kind, Some(kind));
            let written = ends.link_ends().endpoints().expect("both ends written");
            assert_eq!(
                written.src.as_str(),
                std::format!("quic/10.0.0.2:40000{rel}")
            );
            assert_eq!(
                written.dst.as_str(),
                std::format!("quic/10.0.0.1:7447{rel}")
            );
        }
    }

    /// The ends of a link over named FIFOs are its two FIFOs, of no IP, kept as they are under a
    /// channel, and named in a row while `unixpipe/` and the path fit it. Turned red by a bound
    /// that counts the path alone, or ends reported as another kind.
    #[cfg(feature = "unixpipe")]
    #[test]
    fn the_ends_of_a_fifo_link_are_its_two_fifos() {
        let row = wz_session_core::caps::MAX_LOCATOR_LEN - "unixpipe/".len();
        let longest = "a".repeat(row);
        let ends = StreamEnds::Unixpipe {
            local: &longest,
            peer: "/tmp/p_downlink7",
        };
        assert!(ends.fit());
        assert_eq!(ends.ip(), None);
        assert_eq!(ends.speaking(LinkProto::Tls), ends);
        #[cfg(feature = "alloc")]
        assert_eq!(
            ends.subject().kind,
            Some(wz_session_core::link::LinkKind::Unixpipe)
        );
        let past = "a".repeat(row + 1);
        let ends = StreamEnds::Unixpipe {
            local: "/tmp/p_uplink7",
            peer: &past,
        };
        assert!(!ends.fit());
    }

    /// The ends of a link over a Unix-domain stream socket are its two names, of no IP, kept as
    /// they are under a channel, reported as a unixsock-stream link's, and named in a row while
    /// `unixsock-stream/` and the name fit it. Turned red by a bound that counts the name alone,
    /// or ends reported as another kind.
    #[cfg(feature = "unixsock-stream")]
    #[test]
    fn the_ends_of_a_unix_socket_link_are_its_two_names() {
        let row = wz_session_core::caps::MAX_LOCATOR_LEN - "unixsock-stream/".len();
        let longest = "a".repeat(row);
        let ends = StreamEnds::Socket {
            family: SockFamily::UnixsockStream,
            local: &longest,
            peer: "/tmp/wz.sock",
        };
        assert!(ends.fit());
        assert_eq!(ends.ip(), None);
        assert_eq!(ends.speaking(LinkProto::Tls), ends);
        #[cfg(feature = "alloc")]
        assert_eq!(
            ends.subject().kind,
            Some(wz_session_core::link::LinkKind::UnixsockStream)
        );
        let written = StreamEnds::Socket {
            family: SockFamily::UnixsockStream,
            local: "/tmp/wz.sock",
            peer: "0f1e2d3c-4b5a-4978-8695-a4b3c2d1e0f9",
        }
        .link_ends()
        .endpoints()
        .expect("both ends written");
        assert_eq!(written.src.as_str(), "unixsock-stream//tmp/wz.sock");
        assert_eq!(
            written.dst.as_str(),
            "unixsock-stream/0f1e2d3c-4b5a-4978-8695-a4b3c2d1e0f9"
        );
        let past = "a".repeat(row + 1);
        let ends = StreamEnds::Socket {
            family: SockFamily::UnixsockStream,
            local: "/tmp/wz.sock",
            peer: &past,
        };
        assert!(!ends.fit());
    }

    /// What the test hands the driver to read, in the pieces the stream cuts it into, and what
    /// the driver wrote, one entry per write. A pipe that `TRIES` writes without waiting
    /// ([`StreamSocket::WRITES_NOW`]); one that does not is asked for room before every frame.
    /// The state lies apart, so the link holds a socket of a few words.
    #[derive(Default)]
    struct Pipe<const TRIES: bool = false>(std::boxed::Box<PipeState>);

    impl<const TRIES: bool> core::ops::Deref for Pipe<TRIES> {
        type Target = PipeState;

        fn deref(&self) -> &PipeState {
            &self.0
        }
    }

    /// What a [`Pipe`] hands the driver and what the driver did with it.
    #[derive(Default)]
    struct PipeState {
        pieces: RefCell<VecDeque<Vec<u8>>>,
        /// After the pieces: the peer closed the stream.
        ends: Cell<bool>,
        /// The next read fails.
        fails: Cell<bool>,
        writes: RefCell<Vec<Vec<u8>>>,
        reads: Cell<u32>,
        waits: Cell<u32>,
        shut: Cell<bool>,
        /// The connection's two ends, local then peer; `None` is an IPv4 pair.
        ends_at: Option<(SocketAddr, SocketAddr)>,
        /// The peer reads nothing: the stream takes no more bytes, however long it is waited on.
        full: Cell<bool>,
        /// Each wait for the stream to take bytes, in microseconds.
        room_waits: RefCell<Vec<u64>>,
        /// How many bytes the writes that do not wait take before the stream would block; `None`
        /// takes them all.
        takes: Cell<Option<usize>>,
        /// The writes made by waiting, by a pipe that does not try.
        waited_writes: Cell<u32>,
        /// The next write that does not wait fails.
        write_fails: Cell<bool>,
        /// What the next wait for room leaves the writes that do not wait taking, the peer having
        /// read meanwhile; `None` leaves them as they were.
        room_after_wait: Cell<Option<usize>>,
        /// What every wait for room leaves the writes that do not wait taking, the peer reading
        /// that much by the end of the whole wait; `None` leaves them as they were.
        trickle: Cell<Option<usize>>,
        /// A wait for room the stream has none for sleeps its whole time, as a stack's wait
        /// does, rather than returning at once.
        sleeps: Cell<bool>,
        /// The most one frame of its link takes, as the link last told it; `None` before.
        low_water: Cell<Option<usize>>,
        /// The stream holds input unread where no wait finds it, as a secure channel may.
        #[cfg(all(
            feature = "secure-stream",
            feature = "alloc",
            not(feature = "session-slot")
        ))]
        unread: Cell<bool>,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Broken;

    /// The host's number a failure of the test's stream carries.
    const BROKEN_NUMBER: i32 = 104;

    impl<const TRIES: bool> StreamSocket for Pipe<TRIES> {
        type Error = Broken;

        fn lost_cause_of(_error: &Broken) -> LostCause {
            LostCause::OsError(BROKEN_NUMBER)
        }

        const WRITES_NOW: bool = TRIES;

        fn ends(&self) -> StreamEnds<'_> {
            let (local, peer) = self.ends_at.unwrap_or((
                SocketAddr::from(([10, 0, 0, 2], 40_000)),
                SocketAddr::from(([10, 0, 0, 1], 7447)),
            ));
            StreamEnds::Ip {
                proto: LinkProto::Tcp,
                local,
                peer,
            }
        }

        fn write(&self, bytes: &[u8]) -> Result<usize, Broken> {
            if !TRIES {
                self.waited_writes.set(self.waited_writes.get() + 1);
                self.writes.borrow_mut().push(bytes.to_vec());
                return Ok(bytes.len());
            }
            if self.write_fails.get() {
                return Err(Broken);
            }
            let taken = if self.full.get() {
                0
            } else {
                self.takes
                    .get()
                    .map_or(bytes.len(), |left| left.min(bytes.len()))
            };
            if let Some(left) = self.takes.get() {
                self.takes.set(Some(left - taken));
            }
            if taken > 0 {
                self.writes.borrow_mut().push(bytes[..taken].to_vec());
            }
            Ok(taken)
        }

        fn wait_readable(&self, _timeout_ms: c_int) {
            self.waits.set(self.waits.get() + 1);
        }

        fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
            self.room_waits.borrow_mut().push(timeout_us);
            if let Some(takes) = self.trickle.get() {
                self.takes.set(Some(takes));
                return (true, timeout_us);
            }
            if let Some(takes) = self.room_after_wait.take() {
                self.takes.set(Some(takes));
            }
            let room = !self.full.get() && self.takes.get() != Some(0);
            if !room && self.sleeps.get() {
                std::thread::sleep(core::time::Duration::from_micros(timeout_us));
            }
            (room, if room { 0 } else { timeout_us })
        }

        fn set_send_low_water(&self, bytes: usize) {
            self.low_water.set(Some(bytes));
        }

        fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, Broken> {
            self.reads.set(self.reads.get() + 1);
            if self.fails.get() {
                return Err(Broken);
            }
            let mut pieces = self.pieces.borrow_mut();
            let Some(piece) = pieces.front_mut() else {
                return Ok(if self.ends.get() { Some(0) } else { None });
            };
            let n = piece.len().min(buf.len());
            buf[..n].copy_from_slice(&piece[..n]);
            piece.drain(..n);
            if piece.is_empty() {
                pieces.pop_front();
            }
            Ok(Some(n))
        }

        fn shutdown(&self) {
            self.shut.set(true);
        }

        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        fn room_wait(&self) -> Option<WaitOn> {
            Some(WaitOn::Socket(PIPE_HANDLE))
        }
    }

    /// The handle a pipe names for a wait on its room: a socket of no platform, which only the
    /// tests compare.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    const PIPE_HANDLE: usize = 7;

    /// A link its stack set to be waited on by its owner, over a stream that names its wait,
    /// waits in no loop of its own: its service leaves the stream unasked and it names its owner
    /// the stream's wait. The CONTROL is the same link left to its own loop, whose service waits
    /// on the stream and which names its owner no wait. Turned red by a link that reads what it
    /// was set as a loop's (`owner_waits_input` answering `false` after `wait_by_owner`).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_link_its_owner_waits_for_has_no_wait_of_its_own() {
        /// The test's pipe, as a stream that names its wait for its link's owner.
        struct Named(Pipe);

        impl StreamSocket for Named {
            type Error = Broken;

            fn ends(&self) -> StreamEnds<'_> {
                self.0.ends()
            }

            fn write(&self, bytes: &[u8]) -> Result<usize, Broken> {
                self.0.write(bytes)
            }

            fn wait_readable(&self, timeout_ms: c_int) {
                self.0.wait_readable(timeout_ms);
            }

            fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, Broken> {
                self.0.try_read(buf)
            }

            fn shutdown(&self) {
                self.0.shutdown();
            }

            fn input_wait(&self) -> Option<WaitOn> {
                Some(WaitOn::Socket(PIPE_HANDLE))
            }
        }

        /// The link a stack makes over a fresh stream.
        fn made() -> StreamFlow {
            link_over(Named(Pipe::default()), buffer(), slots())
        }

        let mut waited = made();
        waited.wait_by_owner();
        waited.service();
        assert_eq!(
            waited.held::<Named>().0.waits.get(),
            0,
            "no wait on the stream"
        );
        assert_eq!(
            waited.input_wait(),
            Some(WaitOn::Socket(PIPE_HANDLE)),
            "the owner waits on the stream"
        );

        let looped = made();
        looped.service();
        assert_eq!(
            looped.held::<Named>().0.waits.get(),
            1,
            "CONTROL: the loop waits on the stream"
        );
        assert_eq!(
            looped.input_wait(),
            None,
            "CONTROL: and names its owner no wait"
        );
    }

    /// A stream link keeps the NICs its stack names for the stream's own end, each once, asked
    /// where the link was made and not again by a reader; a stack that says no NIC holds the end leaves a
    /// definite empty set. CONTROL: a stream whose stack cannot say leaves the set unread
    /// (`None`), which a rule narrowed by `interfaces` reads as matching. Turned red by a link that
    /// reports its kind's static subject (`StreamFlow::link_subject` lending
    /// `StreamFraming::subject`), by `StreamEnds::interfaces` asking of the peer's address, or by
    /// `interface_names` keeping a NIC the stack named twice twice.
    #[cfg(all(feature = "link-interfaces", not(feature = "session-slot")))]
    #[test]
    fn a_stream_link_keeps_the_nics_its_stack_names_for_its_own_end() {
        use std::string::String;
        use wz_session_core::link::LinkKind;

        /// The test's pipe, on a stack that names `lo` the NIC of 10.0.0.2 and no NIC of any
        /// other address, counting what it was asked. Boxed, so it fits the place of the pipe.
        struct OnNic(std::boxed::Box<(Pipe, Cell<u32>)>);

        impl StreamSocket for OnNic {
            type Error = Broken;

            fn ends(&self) -> StreamEnds<'_> {
                self.0 .0.ends()
            }

            fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
                self.0 .1.set(self.0 .1.get() + 1);
                if address == IpAddr::from([10, 0, 0, 2]) {
                    // Once for each of the NIC's entries, as a host's list holds one per address.
                    each("lo");
                    each("lo");
                }
                true
            }

            fn write(&self, bytes: &[u8]) -> Result<usize, Broken> {
                self.0 .0.write(bytes)
            }

            fn wait_readable(&self, timeout_ms: c_int) {
                self.0 .0.wait_readable(timeout_ms);
            }

            fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, Broken> {
                self.0 .0.try_read(buf)
            }

            fn shutdown(&self) {
                self.0 .0.shutdown();
            }
        }

        let link: StreamFlow = link_over(
            OnNic(std::boxed::Box::new((Pipe::default(), Cell::new(0)))),
            buffer(),
            slots(),
        );
        let subject = link.link_subject().expect("a stream link reports itself");
        assert_eq!(subject.kind, Some(LinkKind::Tcp));
        assert_eq!(
            subject.interfaces.as_deref(),
            Some(&[String::from("lo")][..]),
            "the NIC of the stream's own end"
        );
        assert!(link.link_subject().is_some());
        assert_eq!(
            link.held::<OnNic>().0 .1.get(),
            1,
            "asked once, where the link was made"
        );

        let elsewhere = Pipe(std::boxed::Box::new(PipeState {
            ends_at: Some((
                SocketAddr::from(([192, 0, 2, 9], 40_000)),
                SocketAddr::from(([10, 0, 0, 2], 7447)),
            )),
            ..PipeState::default()
        }));
        let link: StreamFlow = link_over(
            OnNic(std::boxed::Box::new((elsewhere, Cell::new(0)))),
            buffer(),
            slots(),
        );
        assert_eq!(
            link.link_subject()
                .and_then(|subject| subject.interfaces.clone()),
            Some(Vec::new()),
            "a stack that names no NIC of the end, the peer's NIC aside"
        );

        let control: StreamFlow = link_over(Pipe::<false>::default(), buffer(), slots());
        let subject = control
            .link_subject()
            .expect("a stream link reports itself");
        assert_eq!(subject.kind, Some(LinkKind::Tcp));
        assert_eq!(
            subject.interfaces, None,
            "CONTROL: a stack that cannot say leaves the set unread"
        );
    }

    /// A link with no address states the NICs upstream's link of its family states, and asks no
    /// stack: a unixpipe and a Unix socket none, a vsock its pseudo-interface. Turned red by
    /// `StreamEnds::interfaces` answering `None` for ends with no address, or by
    /// `SockFamily::interfaces` swapping the two families' answers.
    #[cfg(all(
        feature = "link-interfaces",
        any(feature = "unixpipe", feature = "unixsock-stream", feature = "vsock")
    ))]
    #[test]
    fn a_link_with_no_address_states_its_nics_and_asks_no_stack() {
        use std::string::String;

        fn stated(ends: StreamEnds<'_>) -> Option<Vec<String>> {
            StreamFraming::LengthPrefix
                .made_subject(Some(ends), |_, _| {
                    panic!("a link with no address asks no stack")
                })
                .and_then(|subject| subject.interfaces)
        }

        #[cfg(feature = "unixpipe")]
        assert_eq!(
            stated(StreamEnds::Unixpipe {
                local: "pipe-in",
                peer: "pipe-out",
            }),
            Some(Vec::new())
        );
        #[cfg(feature = "unixsock-stream")]
        assert_eq!(
            stated(StreamEnds::Socket {
                family: SockFamily::UnixsockStream,
                local: "node.sock",
                peer: "node.sock",
            }),
            Some(Vec::new())
        );
        #[cfg(feature = "vsock")]
        assert_eq!(
            stated(StreamEnds::Socket {
                family: SockFamily::Vsock,
                local: "2:7447",
                peer: "3:7447",
            }),
            Some(Vec::from([String::from("vsock")]))
        );
    }

    /// The time left until a Unix second is what the wall clock it is read on has not yet counted
    /// of it, the clock's reading cut to its millisecond so the answer is never less than what is
    /// left, and 0 from the second itself on; a clock that reads no time answers the longest
    /// time, which whoever asks reads as "ask again". CONTROL: a clock before the second.
    /// Turned red by a reading rounded up, by an instant counted as still ahead, and by a clock
    /// with no time read as the epoch.
    #[test]
    fn the_time_left_until_a_unix_second_is_read_on_the_wall_clock_it_is_given() {
        fn before() -> Option<(u64, u32)> {
            Some((10, 500_999_999))
        }
        fn at_it() -> Option<(u64, u32)> {
            Some((12, 0))
        }
        fn after() -> Option<(u64, u32)> {
            Some((13, 1))
        }
        fn at_the_end() -> Option<(u64, u32)> {
            Some((u64::MAX, 999_999_999))
        }
        fn unset() -> Option<(u64, u32)> {
            None
        }
        assert_eq!(ms_until_unix(12, before), 1_500, "CONTROL: a date ahead");
        assert_eq!(ms_until_unix(12, at_it), 0, "the instant itself is past");
        assert_eq!(ms_until_unix(12, after), 0);
        assert_eq!(ms_until_unix(12, at_the_end), 0, "no time overflows");
        assert_eq!(ms_until_unix(u64::MAX, before), u64::MAX - 10_500);
        assert_eq!(ms_until_unix(12, unset), u64::MAX);
    }

    /// A link its owner waits for, over a stream that holds input of its own unread (a secure
    /// channel's records), holds input, so its owner reads it without a wait on the socket, which
    /// would not find it; once the stream holds none, it holds none either. CONTROL: the same link
    /// left to its own loop does not ask the stream, whose own wait reads it. Turned red by a link
    /// that does not ask the stream (`StreamSocket::holds_unread` unread in
    /// `StreamFlow::input_held`), or an erased socket that does not pass the question on.
    #[cfg(all(
        feature = "secure-stream",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_link_its_owner_waits_for_holds_what_its_stream_holds_unread() {
        /// The test's pipe, naming its wait and holding unread what its state says.
        struct Sealed(Pipe);

        impl StreamSocket for Sealed {
            type Error = Broken;

            fn ends(&self) -> StreamEnds<'_> {
                self.0.ends()
            }

            fn write(&self, bytes: &[u8]) -> Result<usize, Broken> {
                self.0.write(bytes)
            }

            fn wait_readable(&self, timeout_ms: c_int) {
                self.0.wait_readable(timeout_ms);
            }

            fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, Broken> {
                self.0.try_read(buf)
            }

            fn shutdown(&self) {
                self.0.shutdown();
            }

            fn input_wait(&self) -> Option<WaitOn> {
                Some(WaitOn::Socket(PIPE_HANDLE))
            }

            fn holds_unread(&self) -> bool {
                self.0.unread.get()
            }
        }

        /// The link a stack makes over a fresh stream holding `unread`.
        fn made(unread: bool) -> StreamFlow {
            let pipe = Pipe::default();
            pipe.unread.set(unread);
            link_over(Sealed(pipe), buffer(), slots())
        }

        let mut waited = made(true);
        waited.wait_by_owner();
        assert!(
            waited.holds_input(),
            "what the stream holds unread is input"
        );
        waited.held::<Sealed>().0.unread.set(false);
        assert!(!waited.holds_input(), "and none once it holds none");

        let looped = made(true);
        assert!(
            !looped.holds_input(),
            "CONTROL: a link in its own loop leaves it to the stream's wait"
        );
    }

    /// A stream that names only its input's handle names its room by the same handle, so a link
    /// over it names its room whoever waits for its input. Turned red by a provided
    /// `StreamSocket::room_wait` that names nothing.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_stream_that_names_its_input_names_its_room_by_the_same_handle() {
        /// The test's pipe, naming its input's handle and nothing more.
        struct Named(Pipe);

        impl StreamSocket for Named {
            type Error = Broken;

            fn ends(&self) -> StreamEnds<'_> {
                self.0.ends()
            }

            fn write(&self, bytes: &[u8]) -> Result<usize, Broken> {
                self.0.write(bytes)
            }

            fn wait_readable(&self, timeout_ms: c_int) {
                self.0.wait_readable(timeout_ms);
            }

            fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, Broken> {
                self.0.try_read(buf)
            }

            fn shutdown(&self) {
                self.0.shutdown();
            }

            fn input_wait(&self) -> Option<WaitOn> {
                Some(WaitOn::Socket(PIPE_HANDLE))
            }
        }

        let link: StreamFlow = link_over(Named(Pipe::default()), buffer(), slots());
        assert_eq!(link.room_wait(), Some(WaitOn::Socket(PIPE_HANDLE)));
        assert_eq!(
            link.input_wait(),
            None,
            "CONTROL: its own loop waits for its input"
        );
    }

    /// A link names its socket's handle for a wait on its room whether or not its owner waits for
    /// its input (none does here), and names nothing for its input then. Turned red by a link
    /// whose room wait follows its owner's wait for input, or that names a handle for its input
    /// while its own loop waits for it.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_link_names_its_sockets_room_whether_or_not_its_owner_waits() {
        let link = link();
        assert_eq!(link.room_wait(), Some(WaitOn::Socket(PIPE_HANDLE)));
        assert_eq!(link.input_wait(), None, "its own loop waits for its input");
    }

    /// A buffer of `len` bytes, lent from a table of its own, for any profile.
    fn table_bytes(len: usize) -> wz_session_core::byte_cells::ByteBuf {
        let bytes =
            wz_session_core::bounded::Arena::byte_cells_bytes(len, 1).expect("a test's table fits");
        crate::link_storage::tests::arena_of(bytes)
            .lend_byte_cells(len, 1)
            .expect("the table")
            .claim()
            .expect("its buffer")
    }

    /// The receive buffer of a test's link: a batch of 32 bytes behind its length.
    fn buffer() -> RxRegion {
        RxRegion::table(table_bytes(34))
    }

    /// `slots` slots of `slot_len` bytes, for any profile.
    fn slotted(slots: usize, slot_len: usize) -> TxRegion {
        TxRegion::slotted(table_bytes(slots * slot_len), slot_len)
    }

    /// Two slots of 32 bytes.
    fn slots() -> TxRegion {
        slotted(2, 32)
    }

    impl<P> super::StreamFlow<P> {
        /// The test's socket the link holds, read as the type it was placed as.
        fn held<S: 'static>(&self) -> &S {
            self.socket.peek::<S>()
        }

        /// What the test's [`Pipe`] the link holds recorded, whether it tries its writes or not.
        fn pipe(&self) -> &PipeState {
            if self.socket.writes_now() {
                &self.held::<Pipe<true>>().0
            } else {
                &self.held::<Pipe<false>>().0
            }
        }
    }

    type Link = StreamFlow;

    /// A link whose buffer takes a batch of 32 bytes behind its length.
    fn link() -> Link {
        StreamFlow::over(Pipe::<false>::default(), buffer(), slots())
    }

    /// A link written where it lies, as a stack opens one in a cell, is the link a value is: it
    /// lies where it was handed, its receive holds nothing over the buffer it was given, and its
    /// loop waits on its stream as a link made by value does. Turned red by a field
    /// `framed_in` leaves unwritten or writes other than `framed` did.
    #[test]
    fn a_stream_link_written_where_it_lies_is_the_link_a_value_is() {
        let mut place = core::mem::MaybeUninit::<Link>::uninit();
        let at = place.as_ptr();
        let link = Link::over_in(&mut place, Pipe::<false>::default(), buffer(), slots());
        assert!(core::ptr::eq(link, at), "the link lies where it was handed");
        let value = self::link();
        assert_eq!(link.rx.len, value.rx.len, "the buffer it was given");
        assert_eq!(link.rx.held.get(), 0, "nothing read off the stream yet");
        assert!(!link.holds_input());
        link.service();
        assert_eq!(
            link.pipe().waits.get(),
            1,
            "its own loop waits on its stream"
        );
        // SAFETY: `over_in` wrote the driver whole in `place`, dropped once, here.
        unsafe { place.assume_init_drop() };
    }

    /// A write that must have every byte taken waits for room whenever the stream takes none, and
    /// writes on from where the stream stopped once it has some: nothing it took is written again.
    /// A stream that takes it all is never asked. Turned red (a write that never ends) by
    /// `write_all` writing again without waiting after a write that took nothing.
    #[test]
    fn a_write_of_every_byte_waits_for_room_only_when_the_stream_took_none() {
        let pipe = Pipe::<true>::default();
        pipe.write_all(b"hi").expect("CONTROL: a stream with room");
        assert!(pipe.room_waits.borrow().is_empty(), "CONTROL: not asked");
        pipe.takes.set(Some(2));
        pipe.room_after_wait.set(Some(8));
        pipe.write_all(b"hello").expect("written whole");
        assert_eq!(
            *pipe.writes.borrow(),
            [b"hi".to_vec(), b"he".to_vec(), b"llo".to_vec()]
        );
        assert_eq!(*pipe.room_waits.borrow(), [SERVICE_WAIT_US]);
        pipe.write_fails.set(true);
        assert_eq!(
            pipe.write_all(b"late"),
            Err(Broken),
            "a failure is reported"
        );
    }

    /// A link of [`Link`]'s buffers over a stream that writes without waiting.
    type Trying = StreamFlow;

    /// A link as [`link`] makes one, over a stream that writes without waiting.
    fn trying() -> Trying {
        StreamFlow::over(Pipe::<true>::default(), buffer(), slots())
    }

    fn batch(bytes: &[u8]) -> Vec<u8> {
        let mut out = (bytes.len() as u16).to_le_bytes().to_vec();
        out.extend_from_slice(bytes);
        out
    }

    fn queue(link: &StreamFlow, piece: &[u8]) {
        link.pipe().pieces.borrow_mut().push_back(piece.to_vec());
    }

    fn received(link: &StreamFlow) -> Option<Vec<u8>> {
        let mut got = None;
        link.recv_with(&mut |bytes| got = Some(bytes.to_vec()));
        got
    }

    /// A batch as the lean transport frames it on a stream: its length in four bytes,
    /// little-endian, then its bytes.
    #[cfg(feature = "transport-lowlatency")]
    fn lean_batch(bytes: &[u8]) -> Vec<u8> {
        let mut out = (bytes.len() as u32).to_le_bytes().to_vec();
        out.extend_from_slice(bytes);
        out
    }

    /// Once its session established the lean transport, a link frames each batch it sends behind
    /// a length of four bytes, and lends its slots with room for that length; a slot lent before,
    /// with room for two, is refused at its send rather than written with a length the peer would
    /// misread. The CONTROL is the same send before the link is lean. Turned red by a link that
    /// keeps the two-byte length once lean.
    #[cfg(feature = "transport-lowlatency")]
    #[test]
    fn a_lean_link_frames_what_it_sends_behind_a_length_of_four_bytes() {
        let link = link();
        assert_eq!(
            link.send_blocking(b"abc", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        let early = link.tx_lend(10, Priority::Data).expect("a slot");
        assert_eq!(early.grant.headroom, STREAM_BATCH_LENGTH_BYTES, "CONTROL");
        link.lean_framing();
        assert_eq!(
            link.send_blocking(b"abc", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert_eq!(
            link.pipe().writes.borrow().as_slice(),
            &[batch(b"abc"), lean_batch(b"abc")]
        );
        assert_eq!(
            link.tx_slot_send(
                early.grant.slot,
                2,
                3,
                Reliability::Reliable,
                Priority::Data
            ),
            LinkSendOutcome::Dropped(LinkDropCause::Oversize),
            "a slot with room for the short length"
        );
        let lent = link.tx_lend(10, Priority::Data).expect("a slot");
        assert_eq!(lent.grant.headroom, LEAN_LENGTH_BYTES);
        link.tx_slot_abort(lent.grant.slot);
        assert_eq!(link.pipe().writes.borrow().len(), 2, "nothing more written");
    }

    /// A lean link reads each batch behind a length of four bytes. The CONTROL is a link not lean,
    /// which reads the same batch behind two. Turned red by a receive that reads the short length
    /// once the link is lean.
    #[cfg(feature = "transport-lowlatency")]
    #[test]
    fn a_lean_link_reads_each_batch_behind_a_length_of_four_bytes() {
        let control = link();
        queue(&control, &batch(b"xyz"));
        assert_eq!(received(&control).as_deref(), Some(&b"xyz"[..]), "CONTROL");
        let link = link();
        link.lean_framing();
        queue(&link, &lean_batch(b"xyz"));
        queue(&link, &lean_batch(b"0123456789"));
        assert_eq!(received(&link).as_deref(), Some(&b"xyz"[..]));
        assert_eq!(received(&link).as_deref(), Some(&b"0123456789"[..]));
        assert_eq!(received(&link), None);
    }

    /// The unit that made the link lean and the one its peer wrote behind it, read in one read:
    /// the first is read behind the short length and the second behind the long one, the link told
    /// from inside the lend of the first, as a session that establishes the lean transport tells
    /// it. Turned red by a receive that reads the front of the next unit before the lend returns.
    #[cfg(feature = "transport-lowlatency")]
    #[test]
    fn the_unit_behind_the_one_that_made_the_link_lean_is_read_behind_the_long_length() {
        let link = link();
        let mut both = batch(b"ack");
        both.extend_from_slice(&lean_batch(b"data"));
        queue(&link, &both);
        let mut first = None;
        assert!(link.recv_with(&mut |bytes| {
            first = Some(bytes.to_vec());
            link.lean_framing();
        }));
        assert_eq!(first.as_deref(), Some(&b"ack"[..]));
        assert_eq!(received(&link).as_deref(), Some(&b"data"[..]));
        assert_eq!(received(&link), None);
    }

    /// A long length past what the receive buffer holds is a unit the link cannot read: the link
    /// ends, as upstream's lean read refuses a length past its buffer, read from the length alone.
    /// Turned red by a lean front that waits for the rest of such a unit.
    #[cfg(feature = "transport-lowlatency")]
    #[test]
    fn a_lean_length_past_the_buffer_ends_the_link() {
        let link = link();
        link.lean_framing();
        queue(&link, &[30, 0, 0, 0, b'a']);
        assert_eq!(
            received(&link),
            None,
            "CONTROL: the part of a unit that fits"
        );
        assert_eq!(link.lost(), None, "CONTROL: the link stands");
        let link = self::link();
        link.lean_framing();
        queue(&link, &[0, 1, 0, 0, b'a']);
        assert_eq!(received(&link), None);
        assert_eq!(link.lost(), Some(LostCause::PeerClosed));
    }

    /// A link that reads into a pool of receive buffers its session's links share.
    #[cfg(feature = "session-unicast-accept")]
    type Pooled = StreamFlow;

    /// The length of each receive buffer of a test's pool (`pool`).
    #[cfg(feature = "session-unicast-accept")]
    const POOL_BUFFER_BYTES: usize = 34;

    /// A pool of `buffers` receive buffers of `POOL_BUFFER_BYTES`, lent from an arena of its own
    /// that the test process leaks, as a session's arena lends its links' pool.
    #[cfg(feature = "session-unicast-accept")]
    fn pool(buffers: usize) -> wz_session_core::byte_cells::CountedByteCells {
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);

        let bytes =
            Arena::counted_cells_bytes(POOL_BUFFER_BYTES, buffers).expect("a test's pool fits");
        let blocks = bytes.div_ceil(ARENA_ALIGN).max(1);
        let region: &'static mut [Block] = std::vec![Block([0; ARENA_ALIGN]); blocks].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, as its blocks are, holds at least
        // `bytes` bytes, and is leaked, so nothing else uses it and it outlives every buffer.
        let mut arena = unsafe {
            Arena::over(
                core::ptr::NonNull::from(region).cast::<u8>(),
                blocks * ARENA_ALIGN,
            )
        };
        arena
            .lend_counted_cells_of(POOL_BUFFER_BYTES, buffers)
            .expect("the arena holds the pool")
    }

    #[cfg(feature = "session-unicast-accept")]
    fn pooled(pool: wz_session_core::byte_cells::CountedByteCells) -> Pooled {
        StreamFlow::over(Pipe::<false>::default(), RxRegion::pooled(pool), slots())
    }

    /// Read the first batch of what `link` holds and take a share of its buffer, as a payload a
    /// callback keeps does: the batch's bytes and its buffer's head.
    #[cfg(feature = "session-unicast-accept")]
    fn received_and_shared(
        link: &Pooled,
        pool: wz_session_core::byte_cells::CountedByteCells,
    ) -> (
        Vec<u8>,
        *const u8,
        core::ptr::NonNull<wz_session_core::byte_cells::CellHead<Cell<usize>>>,
    ) {
        use wz_session_core::byte_cells::CountCell;
        let mut got = None;
        assert!(link.recv_with(&mut |bytes| {
            let head = pool
                .head_of(bytes.as_ptr())
                .expect("the batch lies in the pool");
            // SAFETY: the head lies in the test's leaked arena, which outlives every holder.
            unsafe { head.as_ref() }.refs.add();
            got = Some((bytes.to_vec(), bytes.as_ptr(), head));
        }));
        got.expect("a batch")
    }

    /// A link whose buffer holds a lent batch a payload keeps reads the rest of the next batch
    /// into another buffer of the pool, its part carried there whole, and the kept bytes stay as
    /// they lie; the shared buffer goes back to the pool when the share goes. CONTROL: with no
    /// share the part is moved to the front of the same buffer. Turned red by a receive that
    /// moves the part to the front of a shared buffer (`RxRegion::bytes_watched` not asked), which writes
    /// over the kept bytes, or a switch that loses the part (`RxRegion`'s `leave` not carrying it).
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_link_reads_into_another_buffer_while_one_is_held() {
        use wz_session_core::byte_cells::CountCell;
        let next = batch(b"second!");

        let control_pool = pool(2);
        let control = pooled(control_pool);
        queue(&control, &[batch(b"first").as_slice(), &next[..4]].concat());
        assert_eq!(received(&control).as_deref(), Some(&b"first"[..]));
        queue(&control, &next[4..]);
        assert_eq!(received(&control).as_deref(), Some(&b"second!"[..]));
        assert_eq!(
            (control.rx.moves.get(), control.rx.switches.get()),
            (1, 0),
            "CONTROL: the part moves to the front of its own buffer"
        );

        let pool = pool(2);
        let link = pooled(pool);
        queue(&link, &[batch(b"first").as_slice(), &next[..4]].concat());
        let (first, kept_at, head) = received_and_shared(&link, pool);
        assert_eq!(first, b"first");
        queue(&link, &next[4..]);
        let mut second_at = core::ptr::null();
        let mut second = None;
        assert!(link.recv_with(&mut |bytes| {
            second_at = bytes.as_ptr();
            second = Some(bytes.to_vec());
        }));
        assert_eq!(
            second.as_deref(),
            Some(&b"second!"[..]),
            "the part arrived whole"
        );
        assert_ne!(
            pool.head_of(second_at),
            Some(head),
            "read in another buffer"
        );
        // SAFETY: the share keeps the buffer the kept bytes lie in, in the test's leaked arena.
        let kept = unsafe { core::slice::from_raw_parts(kept_at, 5) };
        assert_eq!(kept, b"first", "the kept bytes stay as they lie");
        assert_eq!((link.rx.moves.get(), link.rx.switches.get()), (0, 1));
        assert_eq!(
            pool.in_use(),
            1,
            "the shared buffer, its link holding nothing now"
        );
        // SAFETY: as above.
        unsafe { head.as_ref() }.refs.sub();
        assert_eq!(pool.in_use(), 0, "the last share gives the buffer back");
    }

    /// Over a pool of one buffer, a link whose only buffer a payload keeps cannot leave it: it
    /// reads nothing, leaves the kept bytes as they lie and holds no input, so it waits for a
    /// buffer even where its part fills the buffer to its end; once the share goes it reads the
    /// batch where the buffer lies. Turned red by a receive that, finding no buffer free, moves the
    /// part over the kept bytes anyway, or one that leaves its part held (`Behind::part`), which
    /// the full buffer answers as input to take at once.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_link_with_no_other_buffer_waits_for_the_share_to_go() {
        use wz_session_core::byte_cells::CountCell;
        // The first batch and the part of the next fill the pool's buffer to its end, which
        // a link otherwise reads on at once.
        let payload = [b'n'; 30];
        let next = batch(&payload);
        let pool = pool(1);
        let link = pooled(pool);
        let filled = [batch(b"first").as_slice(), &next[..27]].concat();
        assert_eq!(
            filled.len(),
            POOL_BUFFER_BYTES,
            "CONTROL: the buffer is filled to its end"
        );
        queue(&link, &filled);
        let (_, kept_at, head) = received_and_shared(&link, pool);
        queue(&link, &next[27..]);
        assert_eq!(received(&link), None, "no buffer to carry the part to");
        assert!(
            !link.holds_input() && link.waits_for_buffer(),
            "the link waits for a buffer rather than turn on a part it cannot read"
        );
        // SAFETY: the share keeps the buffer, in the test's leaked arena.
        let kept = unsafe { core::slice::from_raw_parts(kept_at, 5) };
        assert_eq!(kept, b"first");
        assert_eq!(link.rx.switches.get(), 0);
        // SAFETY: as above.
        unsafe { head.as_ref() }.refs.sub();
        assert_eq!(received(&link).as_deref(), Some(&payload[..]));
    }

    /// Two stream links over one pool, each sent its batch in parts that alternate with the
    /// other's, the length cut in two as well: each hands over its own batch whole, never a byte
    /// of the other's, because a link keeps the buffer that holds its part of a batch and the
    /// other reads into another. Once both are handed over neither holds a buffer. Then byte by
    /// byte, alternating, the same holds at every step.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn two_stream_links_over_one_pool_each_keep_their_part_of_a_batch() {
        let pool = pool(2);
        let (a, b) = (pooled(pool), pooled(pool));
        let (to_a, to_b) = (
            batch(b"to a, all of it here"),
            batch(b"and to b, another one"),
        );
        queue(&a, &to_a[..1]);
        assert_eq!(received(&a), None, "half a length");
        queue(&b, &to_b[..5]);
        assert_eq!(received(&b), None, "a length and part of a batch");
        assert_eq!(pool.in_use(), 2, "each link holds the buffer of its part");
        queue(&a, &to_a[1..9]);
        assert_eq!(received(&a), None, "still part of a batch");
        queue(&b, &to_b[5..]);
        assert_eq!(received(&b).as_deref(), Some(&to_b[2..]));
        assert_eq!(pool.in_use(), 1, "b holds nothing of its own now");
        queue(&a, &to_a[9..]);
        assert_eq!(received(&a).as_deref(), Some(&to_a[2..]));
        assert_eq!(pool.in_use(), 0);
        assert!(!a.waits_for_buffer() && !b.waits_for_buffer());

        let mut got: [Vec<Vec<u8>>; 2] = [Vec::new(), Vec::new()];
        for at in 0..to_a.len().max(to_b.len()) {
            for (link, wire, into) in [(&a, &to_a, 0), (&b, &to_b, 1)] {
                if let Some(byte) = wire.get(at) {
                    queue(link, &[*byte]);
                }
                if let Some(whole) = received(link) {
                    got[into].push(whole);
                }
                assert!(pool.in_use() <= 2);
            }
        }
        assert_eq!(
            got,
            [std::vec![to_a[2..].to_vec()], std::vec![to_b[2..].to_vec()]]
        );
        assert_eq!(pool.in_use(), 0);
    }

    /// Over a pool of one buffer, a link whose part of a batch holds it leaves the other link
    /// reading nothing: the other's batch stays in its stream, whole, and the link says it waits
    /// for a buffer; once the first batch is handed over the buffer is free, the other no longer
    /// waits, and its batch is read whole. A batch a link was asked to keep holds the buffer too,
    /// until it is lent again and let go.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_link_that_finds_the_pool_dry_reads_nothing_and_loses_nothing() {
        let pool = pool(1);
        let (a, b) = (pooled(pool), pooled(pool));
        let (to_a, to_b) = (batch(b"first"), batch(b"second"));
        queue(&a, &to_a[..4]);
        assert_eq!(received(&a), None);
        queue(&b, &to_b);
        assert_eq!(received(&b), None, "no buffer to read into");
        assert!(b.waits_for_buffer());
        assert_eq!(
            b.pipe().pieces.borrow().len(),
            1,
            "the batch waits in the stream, unread"
        );
        queue(&a, &to_a[4..]);
        assert_eq!(received(&a).as_deref(), Some(&b"first"[..]));
        assert!(!b.waits_for_buffer(), "the buffer is free");
        assert_eq!(received(&b).as_deref(), Some(&b"second"[..]));
        assert_eq!(pool.in_use(), 0);

        queue(&a, &batch(b"kept"));
        assert!(a.recv_with(&mut |_| a.keep()));
        assert_eq!(pool.in_use(), 1, "a kept batch holds the buffer");
        queue(&b, &batch(b"waits"));
        assert_eq!(received(&b), None);
        assert_eq!(received(&a).as_deref(), Some(&b"kept"[..]), "lent again");
        assert_eq!(pool.in_use(), 0, "and let go");
        assert_eq!(received(&b).as_deref(), Some(&b"waits"[..]));
    }

    /// The unit `framing` writes of `batch`, as a peer writes it on the stream.
    #[cfg(feature = "session-unicast-accept")]
    fn sealed(framing: &StreamFraming, batch: &[u8]) -> Vec<u8> {
        let start = framing.headroom();
        let end = start + batch.len();
        // Room behind the batch for a unit written over the slot (a serial frame).
        let mut slot = std::vec![0u8; end + 32];
        slot[start..end].copy_from_slice(batch);
        let (from, to) = framing
            .seal(&mut slot, start, end)
            .expect("a unit that fits");
        slot[from..to].to_vec()
    }

    /// Over a pool of one buffer, a link of `framing`'s that holds part of a unit, cut after its
    /// first byte, while its peer (writing as `peer` frames) has sent the next unit behind it,
    /// reads only the rest of the one it holds: once that is handed over the buffer is free, the
    /// other link that waited for it reads its unit, and the next unit waits in the stream, whole,
    /// until the link is read again. CONTROL: a link of `framing`'s with a buffer of its own reads
    /// the next unit with the rest, and hands it over with no read.
    #[cfg(feature = "session-unicast-accept")]
    fn reads_only_the_rest_of_the_unit_it_holds_part_of(
        framing: impl Fn() -> StreamFraming,
        peer: &StreamFraming,
    ) {
        let (first, next) = (sealed(peer, b"first"), sealed(peer, b"next"));
        let rest_and_next = [&first[1..], next.as_slice()].concat();

        let control: Link =
            StreamFlow::framed(Pipe::<false>::default(), buffer(), 0, slots(), framing());
        queue(&control, &first[..1]);
        assert_eq!(received(&control), None);
        queue(&control, &rest_and_next);
        assert_eq!(received(&control).as_deref(), Some(&b"first"[..]));
        let reads = control.pipe().reads.get();
        assert_eq!(received(&control).as_deref(), Some(&b"next"[..]));
        assert_eq!(
            control.pipe().reads.get(),
            reads,
            "CONTROL: a buffer of the link's own read the next unit with the rest"
        );

        let pool = pool(1);
        let over_pool = || -> Pooled {
            StreamFlow::framed(
                Pipe::<false>::default(),
                RxRegion::pooled(pool),
                0,
                slots(),
                framing(),
            )
        };
        let (a, b) = (over_pool(), over_pool());
        queue(&a, &first[..1]);
        assert_eq!(received(&a), None, "the first byte of a unit");
        queue(&b, &sealed(peer, b"other"));
        assert_eq!(received(&b), None, "no buffer to read into");
        assert!(b.waits_for_buffer());
        queue(&a, &rest_and_next);
        assert_eq!(received(&a).as_deref(), Some(&b"first"[..]));
        assert_eq!(
            *a.pipe().pieces.borrow(),
            [next],
            "the next unit waits in the stream, whole"
        );
        assert_eq!(pool.in_use(), 0, "the link holds nothing of its own");
        assert!(!b.waits_for_buffer(), "the buffer is free");
        assert_eq!(received(&b).as_deref(), Some(&b"other"[..]));
        assert_eq!(received(&a).as_deref(), Some(&b"next"[..]));
        assert_eq!(pool.in_use(), 0);
    }

    /// Read `wire`, one unit of `framing`'s, from each place it may be cut, by what
    /// [`StreamFraming::rest`] says the part lacks: every read is of one byte or more and ends
    /// inside the unit, the reads reach its end, and the whole unit lacks nothing.
    #[cfg(feature = "session-unicast-accept")]
    fn rest_reads_to_the_end_of_the_unit(framing: &StreamFraming, wire: &[u8]) {
        for cut in 1..wire.len() {
            let mut held = cut;
            while held < wire.len() {
                let lacking = framing
                    .rest(&wire[..held])
                    .unwrap_or_else(|| panic!("a part of {held} bytes of {wire:?} lacks some"));
                assert!(
                    lacking > 0 && held + lacking <= wire.len(),
                    "a read of {lacking} after {held} bytes of {wire:?} stays inside the unit"
                );
                held += lacking;
            }
        }
        assert_eq!(framing.rest(wire), None, "the unit is whole");
    }

    /// Over a pool of one buffer, a link that holds part of a batch, its length cut in two, reads
    /// only the rest of that batch (`reads_only_the_rest_of_the_unit_it_holds_part_of`). Turned
    /// red by a receive that reads a pooled buffer to its end (`room_end` not bounding it), whose
    /// buffer then holds the next batch and stays held while the other link waits.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_link_over_a_pool_reads_only_the_rest_of_the_batch_it_holds_part_of() {
        reads_only_the_rest_of_the_unit_it_holds_part_of(
            || StreamFraming::LengthPrefix,
            &StreamFraming::LengthPrefix,
        );
    }

    /// The bytes a part of a unit lacks, as a link over a pool reads for them: the rest of the
    /// length first, then the rest of the batch it counts; nothing for a whole batch.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn the_rest_of_a_length_prefixed_part_is_told_by_its_length() {
        let framing = StreamFraming::LengthPrefix;
        let wire = batch(b"abc");
        assert_eq!(framing.rest(&wire[..1]), Some(1), "half a length");
        assert_eq!(framing.rest(&wire[..2]), Some(3));
        assert_eq!(framing.rest(&wire[..4]), Some(1));
        assert_eq!(framing.rest(&wire), None, "the batch is whole");
        rest_reads_to_the_end_of_the_unit(&framing, &wire);
    }

    /// A WebSocket client's framing, which reads the unmasked frames a server writes.
    #[cfg(all(feature = "session-unicast-accept", feature = "ws"))]
    fn ws_client() -> StreamFraming {
        use wz_session_core::ws_link::{MaskKeys, MASK_SEED_LEN};
        StreamFraming::Ws(crate::ws_link::WsFraming::client(MaskKeys::seeded(
            &[0; MASK_SEED_LEN],
        )))
    }

    /// Over a pool of one buffer, a WebSocket link that holds the first byte of a message's head
    /// reads only the rest of that head and then of its frame
    /// (`reads_only_the_rest_of_the_unit_it_holds_part_of`). Turned red by `WsFraming::rest`
    /// answering `None` for a part of a message (the link then reads its pooled buffer to its
    /// end), or by `StreamFraming::rest` not asking it.
    #[cfg(all(feature = "session-unicast-accept", feature = "ws"))]
    #[test]
    fn a_ws_link_over_a_pool_reads_only_the_rest_of_the_message_it_holds_part_of() {
        reads_only_the_rest_of_the_unit_it_holds_part_of(
            ws_client,
            &StreamFraming::Ws(crate::ws_link::WsFraming::server()),
        );
    }

    /// What a WebSocket message's part lacks: the rest of a head, its length and its mask key
    /// told by its second byte, then the rest of the frame; a whole frame of a message begun is
    /// passed over, a control frame inside the message as well, and the next frame's head is read
    /// for. A whole message, a control frame before one and a frame RFC 6455 refuses lack
    /// nothing.
    #[cfg(all(feature = "session-unicast-accept", feature = "ws"))]
    #[test]
    fn the_rest_of_a_ws_part_is_told_by_its_frames_heads() {
        let framing = ws_client();
        assert_eq!(framing.rest(&[0x82]), Some(1), "half the shortest head");
        assert_eq!(framing.rest(&[0x82, 0x7E]), Some(2), "a 16-bit length");
        assert_eq!(framing.rest(&[0x82, 0x7F]), Some(8), "a 64-bit length");
        assert_eq!(
            framing.rest(&[0x82, 0xFE]),
            Some(6),
            "a length and a mask key"
        );
        assert_eq!(framing.rest(&[0x82, 5, b'f']), Some(4));
        // A message in two frames, a Ping between them.
        let message = [
            &[0x02, 2, b'a', b'b'][..],
            &[0x89, 1, b'p'],
            &[0x80, 3, b'c', b'd', b'e'],
        ]
        .concat();
        assert_eq!(framing.rest(&message[..4]), Some(2), "the next head");
        assert_eq!(framing.rest(&message[..7]), Some(2), "past the Ping");
        assert_eq!(framing.rest(&message[..9]), Some(3));
        rest_reads_to_the_end_of_the_unit(&framing, &message);
        assert_eq!(framing.rest(&[0x89, 0]), None, "a Ping before a message");
        assert_eq!(framing.rest(&[0xF2, 1]), None, "reserved bits set");
    }

    /// A serial line's framing, of a line no test opens.
    #[cfg(all(feature = "session-unicast-accept", feature = "serial"))]
    fn serial() -> StreamFraming {
        use crate::session_drive::{SerialLine, SerialLocator, SerialPath};
        use wz_session_core::locator_grammar::SerialOptions;
        StreamFraming::Serial(crate::serial_link::SerialFraming::new(SerialLocator {
            line: SerialLine::Device(SerialPath::new("/dev/ttyTEST0").expect("a path a row holds")),
            baudrate: 115_200,
            options: SerialOptions {
                exclusive: true,
                timeout_us: 0,
                release_on_close: true,
            },
        }))
    }

    /// Over a pool of one buffer, a serial link that holds the first code byte of a frame reads
    /// block by block to the frame's end marker and no further
    /// (`reads_only_the_rest_of_the_unit_it_holds_part_of`). Turned red by `SerialFraming::rest`
    /// answering `None` for a part of a frame (the link then reads its pooled buffer to its end),
    /// or by `StreamFraming::rest` not asking it.
    #[cfg(all(feature = "session-unicast-accept", feature = "serial"))]
    #[test]
    fn a_serial_link_over_a_pool_reads_only_the_rest_of_the_frame_it_holds_part_of() {
        reads_only_the_rest_of_the_unit_it_holds_part_of(serial, &serial());
    }

    /// What a serial frame's part lacks: through the byte after the COBS block it holds part of,
    /// which is the next code byte or the end marker; a frame whose end marker is held lacks
    /// nothing. A frame whose blocks are cut by zeros, and one with a block of 254 bytes and no
    /// zero, are read to their end marker from every cut and never past it.
    #[cfg(all(feature = "session-unicast-accept", feature = "serial"))]
    #[test]
    fn the_rest_of_a_serial_part_is_told_by_its_code_bytes() {
        let framing = serial();
        let short = sealed(&framing, b"abc");
        assert_eq!(
            framing.rest(&short[..1]),
            Some(usize::from(short[0])),
            "through the byte after the first block"
        );
        assert_eq!(
            framing.rest(&short[..short.len() - 1]),
            Some(1),
            "the end marker"
        );
        rest_reads_to_the_end_of_the_unit(&framing, &short);
        let zeros = sealed(&framing, &[0, 7, 0, 0, 9]);
        rest_reads_to_the_end_of_the_unit(&framing, &zeros);
        let long = sealed(&framing, &[0x55; 600]);
        assert!(
            long.contains(&0xFF),
            "CONTROL: a block of 254 bytes and no zero"
        );
        rest_reads_to_the_end_of_the_unit(&framing, &long);
    }

    /// A stream whose reads are posted into the buffer they are given and complete there later, as
    /// a socket's on a completion port do: bytes the test queues (`arriving`) are written into a
    /// read posted only when the test completes it ([`Posting::complete`]), or in the call that
    /// posts it when they are queued already, a completion in place. A read in the call takes what
    /// is queued, and is counted.
    #[cfg(feature = "posted-reads")]
    #[derive(Default)]
    struct Posting {
        arriving: RefCell<VecDeque<u8>>,
        /// The read posted: where its room lies, its length, and what it completed with.
        posted: Cell<Option<(*mut u8, usize, Option<usize>)>>,
        /// The reads posted.
        posts: Cell<u32>,
        /// The calls handed a room other than the one a read is posted into.
        moved_under: Cell<u32>,
        /// The reads in the call.
        in_call: Cell<u32>,
    }

    #[cfg(feature = "posted-reads")]
    impl Posting {
        /// Write what is queued into `room`: how many bytes.
        fn fill(&self, room: &mut [u8]) -> usize {
            let mut arriving = self.arriving.borrow_mut();
            let n = arriving.len().min(room.len());
            for (to, from) in room.iter_mut().zip(arriving.drain(..n)) {
                *to = from;
            }
            n
        }

        /// Complete the read posted with what is queued, as the stack does once bytes arrive.
        fn complete(&self) {
            let Some((at, len, None)) = self.posted.get() else {
                panic!("no read is posted");
            };
            // SAFETY: the link handed this room to the read posted, by the newest borrow of its
            // buffer, and touches none of it until the read is taken; the test completes it
            // between the link's receives.
            let room = unsafe { core::slice::from_raw_parts_mut(at, len) };
            let n = self.fill(room);
            self.posted.set(Some((at, len, Some(n))));
        }
    }

    #[cfg(feature = "posted-reads")]
    impl StreamSocket for Posting {
        type Error = Broken;

        const COMPLETES_INTO_BUFFER: bool = true;

        fn ends(&self) -> StreamEnds<'_> {
            StreamEnds::Ip {
                proto: LinkProto::Tcp,
                local: SocketAddr::from(([10, 0, 0, 2], 40_000)),
                peer: SocketAddr::from(([10, 0, 0, 1], 7447)),
            }
        }

        fn write(&self, bytes: &[u8]) -> Result<usize, Broken> {
            Ok(bytes.len())
        }

        fn wait_readable(&self, _timeout_ms: c_int) {}

        fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, Broken> {
            self.in_call.set(self.in_call.get() + 1);
            Ok(Some(self.fill(buf)).filter(|&n| n > 0))
        }

        unsafe fn read_posted(&self, buf: &mut [u8]) -> Result<Option<usize>, Broken> {
            let (at, len) = (buf.as_mut_ptr(), buf.len());
            if let Some((posted_at, posted_len, done)) = self.posted.get() {
                if posted_at != at || posted_len != len {
                    self.moved_under.set(self.moved_under.get() + 1);
                }
                let Some(n) = done else {
                    // The completion writes through the newest borrow of the room.
                    self.posted.set(Some((at, len, None)));
                    return Ok(None);
                };
                self.posted.set(None);
                return Ok(Some(n));
            }
            self.posts.set(self.posts.get() + 1);
            let n = self.fill(buf);
            if n > 0 {
                return Ok(Some(n));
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

        fn shutdown(&self) {}
    }

    /// A link over [`Posting`] whose buffer, of a table, takes a batch of 32 bytes behind its
    /// length.
    #[cfg(feature = "posted-reads")]
    fn posting() -> StreamFlow {
        StreamFlow::over(Posting::default(), buffer(), slots())
    }

    #[cfg(feature = "posted-reads")]
    fn posting_received(link: &StreamFlow) -> Option<Vec<u8>> {
        let mut got = None;
        link.recv_with(&mut |bytes| got = Some(bytes.to_vec()));
        got
    }

    /// A read posted into the buffer and completed later is taken by the next receive as a read of
    /// its length, and the batch it completed is lent. While it is posted the link posts no second
    /// read, hands every receive the same room, and holds no input; once it has completed the link
    /// holds input before any receive. The part of a batch is moved to the front before the next
    /// read is posted, never under one. Turned red by a receive that does not add the completed
    /// length to `held` (no batch lent), by `input_held` not asking the stream, or by a receive
    /// that moves the part of a batch under a posted read.
    #[cfg(feature = "posted-reads")]
    #[test]
    fn completed_bytes_extend_a_streams_part_as_a_read_of_their_length() {
        let link = posting();
        assert_eq!(posting_received(&link), None, "nothing arrived");
        assert_eq!(
            link.held::<Posting>().posts.get(),
            1,
            "the receive posted a read"
        );
        assert_eq!(link.held::<Posting>().posted_read(), PostedRead::Pending);
        assert!(!link.holds_input());
        assert_eq!(posting_received(&link), None, "the read is posted still");
        assert_eq!(
            link.held::<Posting>().posts.get(),
            1,
            "and not posted twice"
        );

        let two = batch(b"two");
        let mut wire = batch(b"one");
        wire.extend_from_slice(&two[..3]);
        link.held::<Posting>().arriving.borrow_mut().extend(wire);
        link.held::<Posting>().complete();
        assert!(
            link.holds_input(),
            "a completed read is input the link holds"
        );
        assert_eq!(posting_received(&link).as_deref(), Some(&b"one"[..]));
        assert_eq!(
            link.held::<Posting>().posted_read(),
            PostedRead::None,
            "the completion was taken"
        );
        assert!(
            !link.holds_input(),
            "the part of a batch waits for its rest"
        );

        assert_eq!(posting_received(&link), None);
        assert_eq!(
            link.held::<Posting>().posts.get(),
            2,
            "posted behind the part moved"
        );
        link.held::<Posting>()
            .arriving
            .borrow_mut()
            .extend(two[3..].iter().copied());
        link.held::<Posting>().complete();
        assert_eq!(posting_received(&link).as_deref(), Some(&b"two"[..]));
        assert_eq!(
            link.held::<Posting>().moved_under.get(),
            0,
            "every receive handed a posted read its own room"
        );
    }

    /// A read that completes in the call that posts it, its bytes queued already, is taken by the
    /// receive that posted it: the batch is lent there and no read is left posted. Turned red by a
    /// receive that ends on a read answered with bytes.
    #[cfg(feature = "posted-reads")]
    #[test]
    fn a_read_completed_in_place_is_lent_by_the_receive_that_posted_it() {
        let link = posting();
        link.held::<Posting>()
            .arriving
            .borrow_mut()
            .extend(batch(b"now"));
        assert_eq!(posting_received(&link).as_deref(), Some(&b"now"[..]));
        assert_eq!(link.held::<Posting>().posts.get(), 1);
        assert_eq!(link.held::<Posting>().posted_read(), PostedRead::None);
        assert!(!link.holds_input());
    }

    /// A pooled buffer is read in the call, never posted into, so it goes back to the pool when
    /// nothing came and a second link of a pool of one reads its peer through it. CONTROL: a link
    /// over the same stream with a buffer of its own posts its read. Turned red by a pooled
    /// receive that posts (`!pooled` dropped from `read_room`), which keeps the pool's one buffer
    /// the first link's while its peer is quiet and leaves the second none to read with.
    #[cfg(all(feature = "session-unicast-accept", feature = "posted-reads"))]
    #[test]
    fn a_pooled_buffer_is_read_in_the_call_and_goes_back_when_nothing_came() {
        let own = posting();
        assert_eq!(posting_received(&own), None);
        assert_eq!(
            (
                own.held::<Posting>().posts.get(),
                own.held::<Posting>().in_call.get()
            ),
            (1, 0),
            "CONTROL: a buffer of the link's own is posted into"
        );

        let pool = pool(1);
        let quiet: StreamFlow =
            StreamFlow::over(Posting::default(), RxRegion::pooled(pool), slots());
        let talking: StreamFlow =
            StreamFlow::over(Posting::default(), RxRegion::pooled(pool), slots());
        assert_eq!(posting_received(&quiet), None, "nothing arrived");
        assert_eq!(quiet.held::<Posting>().posts.get(), 0, "nothing posted");
        assert_eq!(quiet.held::<Posting>().in_call.get(), 1, "read in the call");
        assert_eq!(quiet.held::<Posting>().posted_read(), PostedRead::None);
        assert_eq!(pool.in_use(), 0, "the buffer went back");

        talking
            .held::<Posting>()
            .arriving
            .borrow_mut()
            .extend(batch(b"one"));
        assert_eq!(
            posting_received(&talking).as_deref(),
            Some(&b"one"[..]),
            "the second link reads through the pool's one buffer"
        );
        assert_eq!(talking.held::<Posting>().posts.get(), 0);
        assert_eq!(pool.in_use(), 0, "and gives it back");
    }

    /// A receive asked from inside the lend finds the buffer lent and reads nothing, and the batch
    /// behind waits for the next receive. Turned red by a receive that borrows its buffer with
    /// `borrow_mut`, which panics there.
    #[test]
    fn a_receive_from_inside_the_lend_reads_nothing() {
        let link = link();
        let mut wire = batch(b"one");
        wire.extend(batch(b"two"));
        queue(&link, &wire);
        let mut inner = None;
        assert!(link.recv_with(&mut |_| inner = Some(received(&link))));
        assert_eq!(inner, Some(None), "the inner receive reads nothing");
        assert_eq!(received(&link).as_deref(), Some(&b"two"[..]));
    }

    /// A batch the session asks the link to keep, from inside the lend, is lent again whole by the
    /// next receive, before the batch behind it and with no read of the stream; one not kept is
    /// let go, and the next receive hands the batch behind it.
    #[test]
    fn a_kept_batch_is_lent_again_before_the_next() {
        let link = link();
        assert!(link.keeps_input());
        let mut wire = batch(b"one");
        wire.extend(batch(b"two"));
        queue(&link, &wire);
        let mut got = None;
        assert!(link.recv_with(&mut |bytes| {
            got = Some(bytes.to_vec());
            link.keep();
        }));
        assert_eq!(got.as_deref(), Some(&b"one"[..]));
        let reads = link.pipe().reads.get();
        assert_eq!(
            received(&link).as_deref(),
            Some(&b"one"[..]),
            "kept: lent again"
        );
        assert_eq!(
            link.pipe().reads.get(),
            reads,
            "from the buffer, with no read"
        );
        assert_eq!(
            received(&link).as_deref(),
            Some(&b"two"[..]),
            "let go: the next"
        );
        assert_eq!(received(&link), None);
    }

    /// A batch a receive lent lies where it was lent until the next receive, whatever is asked of
    /// the link meanwhile (a service, whether it holds input), which is what lets its owner hand
    /// the batch's records to their callbacks there; the batch behind it is lent where the stream
    /// put it, and only the part of a batch the buffer holds when the stream must be read again is
    /// moved: 3 bytes for the three batches here, where moving what followed each batch at once
    /// moved 11.
    #[test]
    fn a_lent_batch_lies_where_it_was_lent_until_the_next_receive() {
        let link = link();
        assert!(link.lends_until_next_receive());
        let mut wire = batch(b"one");
        wire.extend(batch(b"two"));
        wire.extend(&batch(b"three")[..3]);
        queue(&link, &wire);
        let mut first: *const u8 = core::ptr::null();
        assert!(link.recv_with(&mut |bytes| first = bytes.as_ptr()));
        link.service();
        assert!(link.holds_input(), "the second batch lies behind the first");
        // SAFETY: the pointer is into the link's own buffer, which lives as long as `link`, and
        // nothing borrows the buffer now.
        let lent = unsafe { core::slice::from_raw_parts(first, 3) };
        assert_eq!(lent, b"one", "still where it was lent");
        let mut second: *const u8 = core::ptr::null();
        assert!(link.recv_with(&mut |bytes| second = bytes.as_ptr()));
        assert_eq!(
            second,
            first.wrapping_add(3 + STREAM_BATCH_LENGTH_BYTES),
            "the batch behind it is lent where the stream put it"
        );
        assert_eq!(link.rx.moved.get(), 0, "nothing moved yet");
        assert!(!link.holds_input(), "part of a batch is not one");
        queue(&link, &batch(b"three")[3..]);
        assert_eq!(received(&link).as_deref(), Some(&b"three"[..]));
        assert_eq!(
            link.rx.moved.get(),
            3,
            "the part of the third batch, moved once before the read"
        );
        assert_eq!(link.rx.moves.get(), 1, "in one move");
    }

    /// A receive that finds every byte its buffer holds handed over already starts the buffer over
    /// at its front and moves nothing: the next batch is read and lent where the one before it
    /// was. Turned red by a move of the empty rest before the read.
    #[test]
    fn a_buffer_handed_over_whole_starts_over_with_no_move() {
        let link = link();
        queue(&link, &batch(b"one"));
        let mut first: *const u8 = core::ptr::null();
        assert!(link.recv_with(&mut |bytes| first = bytes.as_ptr()));
        queue(&link, &batch(b"two"));
        let mut second: *const u8 = core::ptr::null();
        let mut got = None;
        assert!(link.recv_with(&mut |bytes| {
            second = bytes.as_ptr();
            got = Some(bytes.to_vec());
        }));
        assert_eq!(got.as_deref(), Some(&b"two"[..]));
        assert_eq!(second, first, "read and lent at the front again");
        assert_eq!(link.rx.moves.get(), 0, "nothing was left to move");
        assert_eq!(link.rx.moved.get(), 0);
    }

    /// A receive says whether a whole batch lies behind what it lent, from the one reading of the
    /// front that follows the lend: an empty batch is one (the next receive passes it over), a
    /// batch kept is one (lent again), and a length past the buffer is none, the link ending at
    /// the receive that reads that length and not at the one before it.
    #[test]
    fn a_receive_says_whether_a_whole_batch_lies_behind_what_it_lent() {
        let empty = link();
        let mut wire = batch(b"one");
        wire.extend(batch(b""));
        queue(&empty, &wire);
        assert_eq!(received(&empty).as_deref(), Some(&b"one"[..]));
        assert!(empty.holds_input(), "an empty batch is a whole one");
        assert_eq!(received(&empty), None, "passed over, and nothing behind it");
        assert!(!empty.holds_input());

        let kept = link();
        queue(&kept, &batch(b"two"));
        assert!(kept.recv_with(&mut |_| kept.keep()));
        assert!(kept.holds_input(), "the batch kept is lent again");

        let long = link();
        let mut wire = batch(b"one");
        wire.extend([0xff, 0x00]);
        queue(&long, &wire);
        assert_eq!(received(&long).as_deref(), Some(&b"one"[..]));
        assert!(!long.holds_input(), "a length past the buffer is no batch");
        assert_eq!(
            long.lost(),
            None,
            "not ended by the receive that lent a batch"
        );
        assert_eq!(received(&long), None);
        assert_eq!(long.lost(), Some(LostCause::PeerClosed));
    }

    /// A receive reads the front of its buffer once for the batch it lends and once for what lies
    /// behind it, and the part of a batch found there is not read again before the stream is: the
    /// next receive reads the stream first. Turned red by a receive that reads again a front it
    /// found to be the part of a batch, before reading the stream.
    #[test]
    fn a_receive_does_not_read_again_the_part_of_a_batch_it_found() {
        let link = link();
        queue(&link, &batch(b"one"));
        assert_eq!(received(&link).as_deref(), Some(&b"one"[..]));
        let first = link.rx.fronts.get();
        assert_eq!(first, 3, "a front never read, the batch, and behind it");
        queue(&link, &batch(b"two"));
        assert_eq!(received(&link).as_deref(), Some(&b"two"[..]));
        assert_eq!(link.rx.fronts.get(), first + 2, "the batch, and behind it");
        let reads = link.pipe().reads.get();
        assert_eq!(received(&link), None, "nothing more was sent");
        assert_eq!(
            link.rx.fronts.get(),
            first + 2,
            "no front is read when the stream brings nothing"
        );
        assert_eq!(link.pipe().reads.get(), reads + 1, "the stream is read");
        queue(&link, &batch(b"three")[..3]);
        assert_eq!(received(&link), None, "part of a batch");
        queue(&link, &batch(b"three")[3..]);
        assert_eq!(
            received(&link).as_deref(),
            Some(&b"three"[..]),
            "the part the front found is read on from where it lies"
        );
    }

    /// A receive that has the length of a batch reads the stream for the rest without asking the
    /// front again until that many bytes lie behind the spent ones, as zenoh-pico reads a batch
    /// whose size it read: a piece that leaves the batch short costs a read and no front. Turned
    /// red by a receive that asks the front after every read.
    #[test]
    fn a_receive_that_knows_the_batchs_length_asks_no_front_until_it_is_whole() {
        let link = link();
        let whole = batch(b"twelve bytes");
        queue(&link, &whole[..3]);
        assert_eq!(received(&link), None, "the length and one byte");
        let fronts = link.rx.fronts.get();
        let reads = link.pipe().reads.get();
        queue(&link, &whole[3..7]);
        assert_eq!(received(&link), None, "still short of the batch");
        assert_eq!(
            link.rx.fronts.get(),
            fronts,
            "no front is asked while short"
        );
        assert!(link.pipe().reads.get() > reads, "the stream is read");
        queue(&link, &whole[7..]);
        assert_eq!(received(&link).as_deref(), Some(&b"twelve bytes"[..]));
        assert_eq!(link.rx.fronts.get(), fronts + 2, "the batch, and behind it");
    }

    /// The state of a part holds its need, a need past the state as the most it holds, and is
    /// never read as the front not read or a whole batch. Turned red by a need that wraps, or one
    /// held as one of the two other states.
    #[test]
    fn a_parts_need_is_held_below_or_at_what_it_is() {
        assert_eq!(Behind::part(10).need(), Some(10));
        assert_eq!(Behind::part(70_000).need(), Some(usize::from(u16::MAX - 1)));
        assert_eq!(Behind::part(0).need(), Some(1));
        assert_ne!(Behind::part(usize::MAX), Behind::WHOLE);
        assert_eq!(Behind::UNREAD.need(), None);
        assert_eq!(Behind::WHOLE.need(), None);
    }

    #[test]
    fn the_front_of_a_buffer_is_read_as_the_framing_says() {
        assert_eq!(front(&[], 10), Front::Partial { need: 2 });
        assert_eq!(front(&[3], 10), Front::Partial { need: 2 }, "half a length");
        assert_eq!(
            front(&[3, 0, 1, 2], 10),
            Front::Partial { need: 5 },
            "two of three bytes"
        );
        assert_eq!(
            front(&[3, 0, 1, 2, 3, 9], 10),
            Front::Batch {
                at: 2,
                len: 3,
                used: 5
            }
        );
        assert_eq!(front(&[0, 0, 7], 10), Front::Skip(2), "an empty batch");
        assert_eq!(
            front(&[8, 0], 10),
            Front::Partial { need: 10 },
            "a batch that fits, exactly"
        );
        assert_eq!(front(&[9, 0], 10), Front::TooLong);
        assert_eq!(
            front(&[0, 1], 300),
            Front::Partial { need: 258 },
            "the length is little-endian"
        );
    }

    #[test]
    fn a_batch_the_stream_cut_anywhere_is_handed_over_whole() {
        let link = link();
        let wire = batch(b"hello");
        queue(&link, &wire[..1]);
        assert_eq!(received(&link), None, "half the length");
        queue(&link, &wire[1..4]);
        assert_eq!(received(&link), None, "the length and two bytes");
        queue(&link, &wire[4..]);
        assert_eq!(received(&link).as_deref(), Some(&b"hello"[..]));
        assert_eq!(received(&link), None);
        assert_eq!(link.lost(), None);
    }

    #[test]
    fn two_batches_of_one_read_are_two_receives_and_the_second_needs_no_read_or_wait() {
        let link = link();
        let mut wire = batch(b"one");
        wire.extend(batch(b"two"));
        wire.extend(&batch(b"three")[..3]);
        queue(&link, &wire);
        assert_eq!(received(&link).as_deref(), Some(&b"one"[..]));
        let reads = link.pipe().reads.get();
        link.service();
        assert_eq!(
            link.pipe().waits.get(),
            0,
            "a held batch is read without waiting"
        );
        assert_eq!(received(&link).as_deref(), Some(&b"two"[..]));
        assert_eq!(link.pipe().reads.get(), reads, "and without a read");
        link.service();
        assert_eq!(link.pipe().waits.get(), 1, "part of a batch is not one");
        queue(&link, &batch(b"three")[3..]);
        assert_eq!(received(&link).as_deref(), Some(&b"three"[..]));
    }

    /// A read that fills the buffer to its end leaves input held: the stream may hold the rest of
    /// what its peer sent (the next fragment of a message longer than a batch), so the next receive
    /// reads it without a wait, and a loop that runs while its link holds input takes it in the
    /// same turn. A read that finds nothing there leaves no input held, so the loop waits.
    /// CONTROL: a batch short of the buffer's end leaves none. Turned red by `input_held`
    /// answering the part of a batch without asking whether the buffer was filled to its end.
    #[test]
    fn a_read_that_filled_the_buffer_leaves_the_rest_to_be_read_without_a_wait() {
        let link = link();
        let mut wire = batch(&[7; 32]);
        wire.extend(batch(b"two"));
        queue(&link, &wire);
        assert_eq!(received(&link), Some(std::vec![7; 32]));
        assert_eq!(
            link.rx.held.get(),
            link.rx.len,
            "the read filled the buffer"
        );
        assert!(link.holds_input(), "the stream may hold what followed");
        link.service();
        assert_eq!(link.pipe().waits.get(), 0, "read without a wait");
        assert_eq!(received(&link).as_deref(), Some(&b"two"[..]));
        assert!(
            !link.holds_input(),
            "CONTROL: a batch short of the buffer's end"
        );
        let reads = link.pipe().reads.get();
        assert_eq!(received(&link), None, "nothing more was sent");
        assert_eq!(
            link.pipe().reads.get(),
            reads + 1,
            "the stream is read once"
        );

        let full = self::link();
        queue(&full, &batch(&[9; 32]));
        assert_eq!(received(&full), Some(std::vec![9; 32]));
        assert!(
            full.holds_input(),
            "a filled buffer may have more behind it"
        );
        assert_eq!(received(&full), None, "the stream held nothing more");
        assert!(
            !full.holds_input(),
            "the read that found nothing leaves none held"
        );
        full.service();
        assert_eq!(full.pipe().waits.get(), 1, "so the loop waits");
    }

    /// A buffer the last read filled holds input but no whole batch: the rest of the batch it
    /// holds the part of is still in the stream, which only the next read brings, so a read that
    /// takes one face's input after another goes on to the next face there. A whole batch behind
    /// the one handed over is one. Turned red by `holds_whole_unit` answering what `holds_input`
    /// does for a filled buffer (a listener's read then takes one peer's stream for as long as
    /// that peer keeps it full), or `false` for a whole batch held.
    #[test]
    fn a_filled_buffer_holds_input_but_no_whole_batch() {
        let link = link();
        let mut wire = batch(&[7; 32]);
        wire.extend(batch(b"two"));
        queue(&link, &wire);
        assert_eq!(received(&link), Some(std::vec![7; 32]));
        assert_eq!(
            link.rx.held.get(),
            link.rx.len,
            "the read filled the buffer"
        );
        assert!(link.holds_input(), "the stream may hold what followed");
        assert!(!link.holds_whole_unit(), "the rest is still in the stream");
        assert_eq!(received(&link).as_deref(), Some(&b"two"[..]));

        let behind = self::link();
        let mut wire = batch(b"one");
        wire.extend(batch(b"two"));
        queue(&behind, &wire);
        assert_eq!(received(&behind).as_deref(), Some(&b"one"[..]));
        assert!(
            behind.holds_whole_unit(),
            "CONTROL: the second batch lies behind the first"
        );
    }

    /// The receive lends each whole batch once, past an empty batch, and nothing while only part
    /// of the next is held. Turned red by a receive that takes the length with the batch, or
    /// lends a batch twice.
    #[test]
    fn a_receive_lends_each_whole_batch_once() {
        let link = link();
        let mut wire = batch(b"");
        wire.extend(batch(b"one"));
        wire.extend(batch(b"two"));
        wire.extend(&batch(b"three")[..3]);
        queue(&link, &wire);
        assert_eq!(received(&link).as_deref(), Some(&b"one"[..]));
        assert_eq!(received(&link).as_deref(), Some(&b"two"[..]));
        assert_eq!(received(&link), None, "part of a batch is not one");
        queue(&link, &batch(b"three")[3..]);
        assert_eq!(received(&link).as_deref(), Some(&b"three"[..]));
    }

    #[test]
    fn an_empty_batch_is_passed_over() {
        let link = link();
        let mut wire = batch(b"");
        wire.extend(batch(b"x"));
        queue(&link, &wire);
        assert_eq!(received(&link).as_deref(), Some(&b"x"[..]));
    }

    /// The driver cuts a stream into batches in its own buffer, in place, and the shared window
    /// (`wz_session_core::stream_window`) cuts the bytes a reader was handed: two designs for two
    /// kinds of reader, and one rule. This holds them to it: however the stream is cut into
    /// reads, the batches they hand over are the same, the empty one passed over by both. The
    /// population is every pair `0 <= i <= j <= L` of cuts (at most three reads), its size asserted
    /// so an enumerator that produced nothing would not leave the test green.
    #[test]
    fn every_chunking_of_a_wire_frames_the_way_the_shared_window_does() {
        use wz_session_core::stream_window::{FixedCarry, RxWindow};

        let mut wire = Vec::new();
        for payload in [&b"abc"[..], b"", b"z", b"hello"] {
            wire.extend(batch(payload));
        }
        let len = wire.len();
        let mut chunkings = 0usize;
        for i in 0..=len {
            for j in i..=len {
                let cuts = [i, j, len];

                let mut window = RxWindow::<FixedCarry<32>>::new();
                let mut expected: Vec<Vec<u8>> = Vec::new();
                let mut prev = 0usize;
                for &cut in &cuts {
                    window
                        .push(&wire[prev..cut], 2, &mut |f: &[u8]| {
                            expected.push(f.to_vec())
                        })
                        .expect("no oversize prefix");
                    prev = cut;
                }

                let link = link();
                let mut got: Vec<Vec<u8>> = Vec::new();
                let mut prev = 0usize;
                for &cut in &cuts {
                    if cut > prev {
                        queue(&link, &wire[prev..cut]);
                    }
                    prev = cut;
                    while let Some(frame) = received(&link) {
                        got.push(frame);
                    }
                }
                assert_eq!(got, expected, "delivered as [0..{i}, {i}..{j}, {j}..{len}]");
                assert_eq!(got.len(), 3, "the empty batch is passed over by both");
                chunkings += 1;
            }
        }
        assert_eq!(chunkings, (len + 1) * (len + 2) / 2);
    }

    #[test]
    fn the_end_of_the_stream_ends_the_link_after_what_came_before_it() {
        let link = link();
        queue(&link, &batch(b"last"));
        link.pipe().ends.set(true);
        assert_eq!(link.lost(), None);
        assert_eq!(received(&link).as_deref(), Some(&b"last"[..]));
        assert_eq!(received(&link), None);
        assert_eq!(link.lost(), Some(LostCause::PeerClosed));
        let waits = link.pipe().waits.get();
        link.service();
        assert_eq!(
            link.pipe().waits.get(),
            waits,
            "a link that is gone does not wait"
        );
        assert_eq!(
            link.send_blocking(b"late", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
        );
    }

    #[test]
    fn a_length_the_buffer_cannot_hold_ends_the_link() {
        let link = link();
        queue(&link, &batch(&[7u8; 33]));
        assert_eq!(received(&link), None);
        assert_eq!(link.lost(), Some(LostCause::PeerClosed));
    }

    /// A failed read ends the link with the host's number its stream gave, which is what a face's
    /// departure tells of why. Turned red by a link that ends a failed stream with no number.
    #[test]
    fn a_failed_read_ends_the_link_and_is_kept() {
        let link = link();
        link.pipe().fails.set(true);
        assert_eq!(received(&link), None);
        assert_eq!(link.lost(), Some(LostCause::OsError(BROKEN_NUMBER)));
        assert_eq!(
            link.error(),
            Some(SocketFault {
                lost: Some(LostCause::OsError(BROKEN_NUMBER)),
                lost_datagram: None,
            })
        );
    }

    /// A link keeps the failure its socket reported first, whichever reach meets a second, and
    /// reads none before one is written. Turned red by a `FirstError::set` that writes over the
    /// failure it holds.
    #[test]
    fn a_link_keeps_the_first_failure_its_socket_reported() {
        let kept = FirstError::<u8>::none();
        assert_eq!(kept.get(), None);
        kept.set(1);
        kept.set(2);
        assert_eq!(kept.get(), Some(1));
    }

    /// Every cause of a link's loss reads back as itself, a host's number and a stated cause with
    /// it, and the first end is the one kept. Turned red by an end that writes over the cause kept,
    /// or a cause kept without what it carries.
    #[test]
    fn every_cause_of_a_loss_reads_back_and_the_first_is_kept() {
        for cause in [
            LostCause::PeerClosed,
            LostCause::Timeout,
            LostCause::OsError(0),
            LostCause::OsError(104),
            LostCause::CertificateExpired,
            LostCause::UnknownPriority,
            LostCause::ReliableGap,
            LostCause::Stated(wz_session_core::link::LinkCause::new(
                wz_session_core::link::LinkCauseKind::Refused,
                -3,
            )),
        ] {
            let lost = Lost::standing();
            assert_eq!(lost.get(), None, "CONTROL: a link that stands");
            lost.end(cause);
            let later = if matches!(cause, LostCause::OsError(_)) {
                LostCause::PeerClosed
            } else {
                LostCause::OsError(0)
            };
            lost.end(later);
            assert_eq!(lost.get(), Some(cause));
        }
    }

    /// The send half is reached by one holder at a time: a service that finds it held by a send
    /// writes nothing of what is owed, and answers that the link owes, so the read never takes a
    /// debt for paid that the send beside it is paying; once the hold goes, the next service
    /// writes it. Turned red by a service that writes what is owed without holding the half
    /// (`StreamFlow::service` past a `TxHalf::try_hold` that found it held), or by `owes`
    /// reading the queue another holder has.
    #[test]
    fn a_service_beside_a_held_send_half_writes_nothing_of_what_is_owed() {
        let link = trying();
        assert_eq!(send_lent(&link, b"slow!", Some(3)), LinkSendOutcome::Sent);
        assert!(link.owes(), "CONTROL: the rest is owed");
        link.pipe().takes.set(None);
        let written = link.pipe().writes.borrow().len();
        {
            let _send = link.tx.hold();
            assert!(link.tx.try_hold().is_none(), "one holder at a time");
            link.service();
            assert_eq!(
                link.pipe().writes.borrow().len(),
                written,
                "nothing is written under another's hold"
            );
            assert!(link.owes(), "a held half answers as owing");
        }
        link.service();
        assert!(!link.owes());
        assert_eq!(link.pipe().writes.borrow().concat(), batch(b"slow!"));
    }

    /// A link whose send half another holder has answers a wait as owing, and a teller of what its
    /// writes left nothing: the holder tells it as it lets go. Once the half is free both answer
    /// what the link owes. Turned red by an answer to a teller that reads a held half as owing
    /// (`StreamFlow::owes_write_if_free` as `owes`), which the teller would count as a write
    /// left owed past the mark the holder drains to (`faces::SiteFacts::read_wrote`).
    #[test]
    fn a_held_send_half_is_owing_to_a_wait_and_untold_to_a_teller() {
        let link = link();
        assert_eq!(
            (link.owes_write(), link.owes_write_if_free()),
            (false, Some(false)),
            "CONTROL: a free half that owes nothing"
        );
        {
            let _send = link.tx.hold();
            assert!(link.owes_write(), "a held half answers a wait as owing");
            assert_eq!(link.owes_write_if_free(), None, "and tells nothing");
        }
        assert_eq!(
            (link.owes_write(), link.owes_write_if_free()),
            (false, Some(false)),
            "the half let go of"
        );
    }

    #[test]
    fn a_send_is_the_length_and_the_bytes_in_one_write() {
        let link = link();
        assert_eq!(
            link.send_blocking(b"abc", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert_eq!(link.pipe().writes.borrow().as_slice(), &[batch(b"abc")]);
        let past = std::vec![0u8; u16::MAX as usize + 1];
        assert_eq!(
            link.send_blocking(&past, Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::Oversize)
        );
        assert_eq!(link.pipe().writes.borrow().len(), 1);
    }

    #[test]
    fn a_lent_slot_leaves_the_length_room_and_goes_out_framed_in_one_write() {
        let link = link();
        let lent = link.tx_lend(10, Priority::Data).expect("a slot");
        assert_eq!(lent.grant.headroom, STREAM_BATCH_LENGTH_BYTES);
        let (base, capacity) = (lent.base, lent.len);
        assert_eq!(capacity, 32);
        // SAFETY: the slot was granted to this test alone and is 32 bytes long.
        let slot = unsafe { core::slice::from_raw_parts_mut(base, capacity) };
        slot[2..5].copy_from_slice(b"xyz");
        assert_eq!(
            link.tx_slot_send(lent.grant.slot, 2, 3, Reliability::Reliable, Priority::Data),
            LinkSendOutcome::Sent
        );
        assert_eq!(link.pipe().writes.borrow().as_slice(), &[batch(b"xyz")]);
        let again = link.tx_lend(10, Priority::Data).expect("the slot is back");
        let other = link.tx_lend(10, Priority::Data).expect("a second slot");
        assert!(link.tx_lend(10, Priority::Data).is_none(), "both out");
        link.tx_slot_abort(again.grant.slot);
        assert_eq!(
            link.tx_slot_send(
                other.grant.slot,
                2,
                31,
                Reliability::Reliable,
                Priority::Data
            ),
            LinkSendOutcome::Dropped(LinkDropCause::Oversize),
            "past the slot"
        );
        assert!(
            link.tx_lend(10, Priority::Data).is_some(),
            "and back anyway"
        );
    }

    /// zenoh's framing seals a batch with its length, little-endian, in the room just in front of
    /// it, and touches nothing else; a batch with no room for the length, or past a `u16`, is
    /// refused with its bytes as they were. Turned red by a length written big-endian, or by a
    /// seal that writes past the room it was given.
    #[test]
    fn the_length_framing_seals_a_batch_with_its_length_in_the_room_in_front() {
        let mut slot = [0xAAu8; 8];
        slot[2..5].copy_from_slice(b"xyz");
        assert_eq!(
            StreamFraming::LengthPrefix.seal(&mut slot, 2, 5),
            Some((0, 5))
        );
        assert_eq!(&slot[..5], &[3, 0, b'x', b'y', b'z']);
        assert_eq!(&slot[5..], &[0xAA; 3], "nothing past the batch is touched");

        let mut short = [0u8, b'a', b'b'];
        assert_eq!(StreamFraming::LengthPrefix.seal(&mut short, 1, 3), None);
        assert_eq!(short, [0, b'a', b'b']);
        assert_eq!(
            StreamFraming::LengthPrefix.seal(&mut [0u8; 4], 5, 4),
            None,
            "a start past the bytes"
        );

        let longest = STREAM_BATCH_LENGTH_BYTES + u16::MAX as usize;
        let mut bytes = std::vec![0u8; longest];
        assert_eq!(
            StreamFraming::LengthPrefix.seal(&mut bytes, STREAM_BATCH_LENGTH_BYTES, longest),
            Some((0, longest))
        );
        assert_eq!(&bytes[..2], &[0xFF, 0xFF]);
        let mut past = std::vec![0u8; longest + 1];
        assert_eq!(
            StreamFraming::LengthPrefix.seal(&mut past, STREAM_BATCH_LENGTH_BYTES, longest + 1),
            None
        );
        assert_eq!(&past[..2], &[0, 0]);
    }

    #[test]
    fn the_link_states_its_ends_its_framing_and_its_bounds() {
        let link = link();
        let ends = endpoints(&link).expect("known from the connection");
        assert_eq!(ends.src.as_str(), "tcp/10.0.0.2:40000");
        assert_eq!(ends.dst.as_str(), "tcp/10.0.0.1:7447");
        assert!(link.batch_length_prefixed());
        assert_eq!(link.link_rx_capacity(), 34);
        assert_eq!(
            link.link_mtu(),
            32,
            "a whole slot: the length is counted in the batch"
        );
    }

    /// A connection between IPv6 ends names them in zenoh's bracketed text, with the scope of a
    /// link-local end.
    #[test]
    fn an_ipv6_connection_names_its_ends_in_brackets() {
        use core::net::{Ipv6Addr, SocketAddrV6};
        let pipe: Pipe = Pipe(std::boxed::Box::new(PipeState {
            ends_at: Some((
                SocketAddr::V6(SocketAddrV6::new(
                    Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 2),
                    40_000,
                    0,
                    2,
                )),
                SocketAddr::from((Ipv6Addr::LOCALHOST, 7447)),
            )),
            ..PipeState::default()
        }));
        let link = StreamFlow::over(pipe, buffer(), slots());
        let ends = endpoints(&link).expect("known from the connection");
        assert_eq!(ends.src.as_str(), "tcp/[fe80::2%2]:40000");
        assert_eq!(ends.dst.as_str(), "tcp/[::1]:7447");
    }

    #[test]
    fn a_closed_link_shuts_the_stream_and_is_gone() {
        let link = link();
        link.close_blocking();
        assert!(link.pipe().shut.get());
        assert_eq!(link.lost(), Some(LostCause::PeerClosed));
    }

    /// A question of room never waits for the stream: a link whose stream takes no bytes has room
    /// at once while nothing is owed, and a frame sent then is owed whole, nothing written. Behind
    /// it a droppable message has no room, and one that may not be dropped has room while no frame
    /// waits behind the owed one, its frame then waiting there; behind that, only where its
    /// session keeps in its place what the link refuses to begin, and a frame of bytes is lost.
    /// Every ask of the stream is for no wait, and a link that has ended has
    /// room at once, so the send that follows reports the end. Turned red by a question that waits
    /// for the stream (a `wait_writable` of the message's wait), by one that answers a droppable
    /// message room behind an owed frame, or by room for a message no place would keep.
    #[test]
    fn a_question_of_room_never_waits_for_the_stream() {
        let link = link();
        link.pipe().full.set(true);
        let drop = RoomWait::Drop { wait_us: 1_000 };
        let block = RoomWait::Block { wait_us: 5_000_000 };
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, drop),
            RoomAnswer::at_once(LinkRoom::Free),
            "nothing owed: room for a frame to be owed in"
        );
        assert_eq!(
            link.send_blocking(b"first", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert!(link.pipe().writes.borrow().is_empty(), "nothing written");
        assert!(link.owes(), "the frame is owed");
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, drop),
            RoomAnswer::at_once(LinkRoom::Congested),
            "a droppable message behind an owed frame"
        );
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, block),
            RoomAnswer::at_once(LinkRoom::Free),
            "one that may not be dropped, no frame waiting behind the owed one"
        );
        assert_eq!(
            link.send_blocking(b"other", Reliability::Reliable),
            LinkSendOutcome::Sent,
            "it waits behind the owed one"
        );
        let behind = if wz_session_core::link::SESSION_KEEPS_REFUSED {
            LinkRoom::Free
        } else {
            LinkRoom::Congested
        };
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, block),
            RoomAnswer::at_once(behind),
            "a frame waiting: room only where the session keeps the message in its place"
        );
        assert_eq!(
            link.send_blocking(b"third", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot),
            "a frame of bytes behind the waiting one is lost: both slots are held"
        );
        assert!(
            link.pipe()
                .room_waits
                .borrow()
                .iter()
                .all(|&wait| wait == 0),
            "the stream was asked for no wait: {:?}",
            link.pipe().room_waits.borrow()
        );
        assert_eq!(link.pipe().waited_writes.get(), 0, "no write waited");
        link.end(LostCause::PeerClosed);
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, block),
            RoomAnswer::at_once(LinkRoom::Free)
        );
    }

    /// A stream that writes without waiting is never asked for room: the write is the question,
    /// as a non-blocking write is. CONTROL: a stream that cannot write without waiting is asked
    /// before each write, for no wait. Turned red by a write made to a stream that would take it
    /// only by waiting (`may_write` skipped), or a question that waits.
    #[test]
    fn a_stream_that_writes_without_waiting_is_never_asked_for_room() {
        fn frames(link: &StreamFlow) {
            for _ in 0..3 {
                assert_eq!(
                    link.wait_for_room(Priority::DEFAULT, RoomWait::Drop { wait_us: 1_000 }),
                    RoomAnswer::at_once(LinkRoom::Free)
                );
                assert_eq!(
                    link.send_blocking(b"frame", Reliability::Reliable),
                    LinkSendOutcome::Sent
                );
            }
        }

        let control = link();
        frames(&control);
        assert_eq!(
            *control.pipe().room_waits.borrow(),
            [0, 0, 0],
            "CONTROL: asked before every write, for no wait"
        );

        let link = trying();
        frames(&link);
        assert!(link.pipe().room_waits.borrow().is_empty(), "never asked");
        assert_eq!(
            *link.pipe().writes.borrow(),
            [batch(b"frame"), batch(b"frame"), batch(b"frame")]
        );
    }

    /// A stream that cannot write without waiting and says it has no room is not written: the
    /// frame is owed whole and the send returns, and the next step that finds the stream room
    /// writes it. Turned red by a send that writes such a stream whatever its room (`may_write`
    /// skipped), which waits in the write with the session's holds held.
    #[test]
    fn a_send_to_a_stream_with_no_room_is_owed_and_written_by_the_next_step() {
        let link = link();
        link.pipe().full.set(true);
        assert_eq!(
            link.send_blocking(b"late", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert!(link.pipe().writes.borrow().is_empty(), "nothing written");
        assert_eq!(link.pipe().waited_writes.get(), 0, "no write waited");
        assert_eq!(*link.pipe().room_waits.borrow(), [0], "asked for no wait");
        assert!(link.owes());
        link.pipe().full.set(false);
        link.service();
        assert!(!link.owes());
        assert_eq!(*link.pipe().writes.borrow(), [batch(b"late")]);
    }

    /// A frame offered behind one the stream would not take is not begun: the offer asks the
    /// stream for room once, by the write of what is owed before it, and answers that the link
    /// cannot begin the frame, nothing of it sealed or written and its slot still the sender's.
    /// Once the stream has taken the owed frame, the same frame offered again is written behind
    /// it. Turned red by a link that begins a frame behind one it owes (`tx_offer` past an unpaid
    /// `write_owed`), or one that gives back the slot of a frame it did not begin.
    #[test]
    fn a_frame_behind_one_owed_is_not_begun_and_stays_its_senders() {
        let link = link();
        link.pipe().full.set(true);
        assert_eq!(
            link.send_blocking(b"late", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert_eq!(*link.pipe().room_waits.borrow(), [0], "CONTROL: asked once");
        let later = lend(&link, b"later");
        let offer = || {
            link.tx_offer(
                later.slot,
                later.headroom,
                5,
                Reliability::Reliable,
                Priority::DEFAULT,
            )
        };
        assert_eq!(offer(), None, "not begun behind the owed frame");
        assert_eq!(*link.pipe().room_waits.borrow(), [0, 0], "asked once more");
        assert!(link.pipe().writes.borrow().is_empty(), "nothing written");
        link.pipe().full.set(false);
        link.service();
        assert!(!link.owes());
        assert_eq!(
            *link.pipe().writes.borrow(),
            [batch(b"late")],
            "the owed frame alone: the other was never handed over"
        );
        assert_eq!(
            offer(),
            Some(LinkSendOutcome::Sent),
            "its slot, offered again"
        );
        assert_eq!(
            *link.pipe().writes.borrow(),
            [batch(b"late"), batch(b"later")]
        );
    }

    /// A stream that takes half a frame and then would block leaves the call at once: the frame is
    /// handed over, its rest is the link's to finish, nothing is written by waiting, and the
    /// question of room says a droppable message has none while the rest is owed, without asking
    /// the stream. A frame offered meanwhile is not begun and stays its sender's. The next step
    /// that finds the stream room writes the rest, and the frame offered again follows it.
    #[test]
    fn a_frame_taken_half_is_finished_by_the_next_step_before_any_new_frame() {
        let link = trying();
        let frame = batch(b"twelve bytes");
        let half = frame.len() / 2;
        link.pipe().takes.set(Some(half));
        assert_eq!(
            link.send_blocking(b"twelve bytes", Reliability::Reliable),
            LinkSendOutcome::Sent,
            "handed over: the rest is the link's"
        );
        assert_eq!(*link.pipe().writes.borrow(), [frame[..half].to_vec()]);
        assert_eq!(
            link.pipe().waited_writes.get(),
            0,
            "nothing waited for the rest"
        );
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, RoomWait::Drop { wait_us: 1_000 }),
            RoomAnswer::at_once(LinkRoom::Congested),
            "no room while the rest is owed and the stream takes nothing"
        );
        let next = lend(&link, b"next");
        let offer = || {
            link.tx_offer(
                next.slot,
                next.headroom,
                4,
                Reliability::Reliable,
                Priority::DEFAULT,
            )
        };
        assert_eq!(offer(), None, "a frame offered now is not begun");
        assert_eq!(link.pipe().writes.borrow().len(), 1, "nothing more written");
        assert!(
            link.owes_write(),
            "the owner's wait is told to wake on room"
        );

        link.pipe().takes.set(None);
        link.service();
        assert!(
            !link.owes_write(),
            "and, nothing owed, on input alone again"
        );
        assert_eq!(link.pipe().writes.borrow().concat(), frame, "the rest");
        assert_eq!(offer(), Some(LinkSendOutcome::Sent));
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            [frame, batch(b"next")].concat(),
            "the rest first, then the frame offered again"
        );
        assert_eq!(link.pipe().waited_writes.get(), 0);
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, RoomWait::Drop { wait_us: 1_000 }),
            RoomAnswer::at_once(LinkRoom::Free)
        );
        assert_eq!(
            link.send_blocking(b"whole", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, RoomWait::Drop { wait_us: 1_000 }),
            RoomAnswer::at_once(LinkRoom::Free)
        );
        assert!(
            link.pipe().room_waits.borrow().is_empty(),
            "the stream was never asked"
        );
    }

    /// A lent frame the stream takes only in part keeps its slot out of the pool until the rest is
    /// written, so the session cannot be lent it again and write over the bytes still owed; once
    /// the stream has taken them the slot is back.
    #[test]
    fn a_lent_frame_keeps_its_slot_until_the_stream_has_taken_it_all() {
        let link = trying();
        let lent = link.tx_lend(16, Priority::DEFAULT).expect("a free slot");
        let base = lent.base;
        // SAFETY: the slot was just granted to this test, 32 bytes long, and five bytes past its
        // headroom are inside it.
        unsafe {
            core::ptr::copy_nonoverlapping(b"lent!".as_ptr(), base.add(lent.grant.headroom), 5)
        };
        link.pipe().takes.set(Some(3));
        assert_eq!(
            link.tx_slot_send(
                lent.grant.slot,
                lent.grant.headroom,
                5,
                Reliability::Reliable,
                Priority::DEFAULT
            ),
            LinkSendOutcome::Sent
        );
        assert!(
            link.tx_lend(16, Priority::DEFAULT).is_some(),
            "CONTROL: the other slot is free"
        );
        assert!(
            link.tx_lend(16, Priority::DEFAULT).is_none(),
            "the owed frame's slot is still held"
        );
        link.pipe().takes.set(None);
        link.service();
        assert_eq!(link.pipe().writes.borrow().concat(), batch(b"lent!"));
        assert_eq!(link.pipe().waited_writes.get(), 0);
        assert!(
            link.tx_lend(16, Priority::DEFAULT).is_some(),
            "written, the slot is back"
        );
    }

    /// Links of a pool of `slots` outbound slots of 32 bytes with `places` places of no bytes,
    /// which keep no slot of the link's own, and the tables.
    #[cfg(feature = "session-unicast-accept")]
    fn pooled_tx_links(
        places: usize,
        slots: usize,
    ) -> (crate::link_storage::LinkTables, std::vec::Vec<StreamFlow>) {
        pooled_tx_links_placed(places, slots, 0)
    }

    /// [`pooled_tx_links`] with places of `place_len` bytes: a place a slot long is each link's
    /// own slot.
    #[cfg(feature = "session-unicast-accept")]
    fn pooled_tx_links_placed(
        places: usize,
        slots: usize,
        place_len: usize,
    ) -> (crate::link_storage::LinkTables, std::vec::Vec<StreamFlow>) {
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; ARENA_ALIGN]);

        let bytes = Arena::counted_cells_bytes(34, 1).expect("fits")
            + [(32, slots), (place_len, places)]
                .iter()
                .map(|&(size, count)| Arena::byte_cells_bytes(size, count).expect("fits"))
                .sum::<usize>();
        let blocks = bytes.div_ceil(ARENA_ALIGN).max(1);
        let region: &'static mut [Block] = std::vec![Block([0; ARENA_ALIGN]); blocks].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, as its blocks are, holds at least
        // `bytes` bytes, and is leaked, so nothing else uses it and it outlives every buffer.
        let mut arena = unsafe {
            Arena::over(
                core::ptr::NonNull::from(region).cast::<u8>(),
                blocks * ARENA_ALIGN,
            )
        };
        let rx = arena
            .lend_counted_cells_of(34, 1)
            .expect("the receive pool");
        let tx = arena.lend_byte_cells(32, slots).expect("the slot pool");
        let at = arena
            .lend_byte_cells(place_len, places)
            .expect("the places");
        let tables = crate::link_storage::LinkTables::pooled(rx, tx, at);
        let links = (0..places)
            .map(|_| {
                let (_, tx) = tables.claim().expect("a place");
                StreamFlow::over(Pipe::<true>::default(), buffer(), tx)
            })
            .collect();
        (tables, links)
    }

    /// A slot `link` lends, with `bytes` written behind its headroom.
    fn lend(link: &StreamFlow, bytes: &[u8]) -> wz_session_core::link::TxSlotGrant {
        let lent = link.tx_lend(16, Priority::DEFAULT).expect("a free slot");
        let base = lent.base;
        // SAFETY: the slot was just granted to this test, 32 bytes long, and the frame past its
        // headroom is inside it.
        unsafe {
            core::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                base.add(lent.grant.headroom),
                bytes.len(),
            )
        };
        lent.grant
    }

    /// Hand `link` a frame of `bytes` in a slot it lends, the stream taking `takes` of it.
    fn send_lent(link: &StreamFlow, bytes: &[u8], takes: Option<usize>) -> LinkSendOutcome {
        let grant = lend(link, bytes);
        link.pipe().takes.set(takes);
        link.tx_slot_send(
            grant.slot,
            grant.headroom,
            bytes.len(),
            Reliability::Reliable,
            Priority::DEFAULT,
        )
    }

    /// A link of a pool whose stream takes a frame only in part keeps its slot, as a link of its
    /// own slots does, and writes nothing more until the stream has room: it does not wait. The other
    /// links go on meanwhile through the slots left, each frame written whole, and once the slow
    /// stream takes the rest the slot is back.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_slow_stream_keeps_its_slot_and_the_other_links_go_on() {
        let (tables, links) = pooled_tx_links(3, 2);
        assert_eq!(
            send_lent(&links[0], b"slow!", Some(3)),
            LinkSendOutcome::Sent
        );
        assert!(links[0].owes(), "the rest is owed");
        assert_eq!(links[0].pipe().waited_writes.get(), 0, "and nothing waited");
        assert_eq!(tables.tx_in_use(), 1);
        for round in 0..3u8 {
            for link in &links[1..] {
                assert_eq!(
                    send_lent(link, &[b'a' + round; 4], None),
                    LinkSendOutcome::Sent
                );
                assert_eq!(tables.tx_in_use(), 1, "the slot is back after each send");
            }
        }
        for link in &links[1..] {
            assert_eq!(link.pipe().writes.borrow().len(), 3, "every frame, whole");
            assert_eq!(link.pipe().waited_writes.get(), 0);
        }
        assert!(links[0].owes(), "the slow stream still owes");
        links[0].pipe().takes.set(None);
        links[0].service();
        assert!(!links[0].owes());
        assert_eq!(links[0].pipe().writes.borrow().concat(), batch(b"slow!"));
        assert_eq!(tables.tx_in_use(), 0, "written, its slot is back");
    }

    /// A peer that reads slowly holds none of the pool's slots: the rest of the frame its stream
    /// took in part waits in its link's own slot, so the other link sends through the pool's one
    /// slot meanwhile, and the slow link lends nothing more until it has written the rest, which it
    /// then writes whole. The CONTROL is the same pool with places that keep no slot of the
    /// link's own: the rest holds the pool's slot and the other link finds none. Turned red by a
    /// rest left in the slot it was lent from (`TxRegion::settle`), or by a link that borrows a
    /// slot of the pool while its own holds a rest.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_slow_peer_holds_no_slot_the_other_links_send_through() {
        let (tables, links) = pooled_tx_links_placed(2, 1, 32);
        assert_eq!(
            send_lent(&links[0], b"slow!", Some(3)),
            LinkSendOutcome::Sent
        );
        assert!(links[0].owes(), "the rest is owed");
        assert_eq!(
            tables.tx_in_use(),
            0,
            "in the link's own slot, not the pool's"
        );
        assert!(
            links[0].tx_lend(16, Priority::DEFAULT).is_none(),
            "nothing more while the rest waits"
        );
        for round in 0..3u8 {
            assert_eq!(
                send_lent(&links[1], &[b'a' + round; 4], None),
                LinkSendOutcome::Sent
            );
        }
        assert_eq!(
            links[1].pipe().writes.borrow().len(),
            3,
            "every frame, whole"
        );
        links[0].pipe().takes.set(None);
        links[0].service();
        assert!(!links[0].owes());
        assert_eq!(links[0].pipe().writes.borrow().concat(), batch(b"slow!"));
        assert!(
            links[0].tx_lend(16, Priority::DEFAULT).is_some(),
            "written, it borrows again"
        );

        let (tables, links) = pooled_tx_links(2, 1);
        assert_eq!(
            send_lent(&links[0], b"slow!", Some(3)),
            LinkSendOutcome::Sent
        );
        assert_eq!(
            tables.tx_in_use(),
            1,
            "CONTROL: the rest holds the pool's slot"
        );
        assert!(
            links[1].tx_lend(16, Priority::DEFAULT).is_none(),
            "CONTROL: the other link finds none"
        );
    }

    /// A link of a pool whose every slot another link holds for a frame its stream has not
    /// finished is congested at once, whatever the message may wait, and waits on no stream: the
    /// step that frees the slot is the other link's. Once that link's stream takes the rest, the
    /// link has room and sends.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_link_that_finds_every_slot_held_is_congested_at_once_and_waits_for_none() {
        let (tables, links) = pooled_tx_links(2, 1);
        assert_eq!(
            send_lent(&links[0], b"held", Some(2)),
            LinkSendOutcome::Sent
        );
        assert_eq!(tables.tx_in_use(), 1);
        for wait in [
            RoomWait::Drop { wait_us: 1_000 },
            RoomWait::Block { wait_us: 1_000_000 },
        ] {
            assert_eq!(
                links[1].wait_for_room(Priority::DEFAULT, wait),
                RoomAnswer::at_once(LinkRoom::Congested)
            );
        }
        assert!(links[1].pipe().room_waits.borrow().is_empty(), "no wait");
        assert!(links[1].tx_lend(16, Priority::DEFAULT).is_none());
        links[0].pipe().takes.set(None);
        links[0].service();
        assert_eq!(tables.tx_in_use(), 0);
        assert_eq!(
            links[1]
                .wait_for_room(Priority::DEFAULT, RoomWait::Block { wait_us: 1_000 })
                .room,
            LinkRoom::Free
        );
        assert_eq!(send_lent(&links[1], b"after", None), LinkSendOutcome::Sent);
    }

    /// The room a link of a pool answers with its slot is taken under the hold that found it: a
    /// second link asking after it finds the pool's one slot held and has no room, where a room
    /// that only looked answers both free and the frame of one of them is then refused for a
    /// slot. The slot given back unsent is the pool's again, and the room asked without the slot
    /// takes none. Turned red by `room_for` answering a lending ask from `claimable_for` with no
    /// grant, whose second link is answered free.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_pooled_links_room_comes_with_its_slot() {
        let (tables, links) = pooled_tx_links(2, 1);
        let block = RoomWait::Block { wait_us: 1_000 };
        let lent = |link: &StreamFlow| {
            link.wait_for_room_lent(Reliability::Reliable, Priority::DEFAULT, block)
        };
        let (answer, grant) = lent(&links[0]);
        assert_eq!(answer, RoomAnswer::at_once(LinkRoom::Free));
        let grant = grant.expect("the room comes with its slot").grant;
        assert_eq!(tables.tx_in_use(), 1, "the slot is held from the answer on");
        assert_eq!(
            lent(&links[1]),
            (RoomAnswer::at_once(LinkRoom::Congested), None)
        );
        links[0].tx_slot_abort(grant.slot);
        assert_eq!(tables.tx_in_use(), 0, "the slot given back is the pool's");
        assert_eq!(
            links[1].wait_for_room(Priority::DEFAULT, block).room,
            LinkRoom::Free
        );
        assert_eq!(tables.tx_in_use(), 0, "a room asked alone takes no slot");
        let (answer, grant) = lent(&links[1]);
        assert_eq!(answer.room, LinkRoom::Free);
        assert!(grant.is_some(), "the other link is lent the slot now");
        assert_eq!(tables.tx_in_use(), 1);
    }

    /// What a link of a pool answers of its slots without sending (whether the slot it holds may
    /// stay held, whether the pool has one, the slot it lends next) is read under its send half's
    /// hold, which a service of the link on another thread holds while it writes what the link
    /// owes and gives the slot back: each answer waits until that hold is let go of, then reads.
    /// The hold is the test's own here, and the answers are asked from another thread. Turned red
    /// by an answer read with the half not held, which returns while the test still holds it.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_links_slot_answers_wait_for_its_send_half() {
        use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use core::time::Duration;

        type Link = StreamFlow;

        /// The link, handed to the thread that asks it.
        struct Asked<'a>(&'a Link);

        // SAFETY: while the asking thread runs, the test's thread reaches nothing of the link but
        // the half's hold, which is atomic, and it joins that thread before it reads the link.
        unsafe impl Send for Asked<'_> {}

        impl<'a> Asked<'a> {
            fn link(self) -> &'a Link {
                self.0
            }
        }

        let (_tables, links) = pooled_tx_links(2, 2);
        let link = &links[0];
        let lent = link.tx_lend(16, Priority::DEFAULT).expect("a slot");
        let (asking, answered) = (AtomicBool::new(false), AtomicUsize::new(0));
        let held = link.tx.hold();
        let answers = std::thread::scope(|scope| {
            let asked = Asked(link);
            let (asking, answered) = (&asking, &answered);
            let asker = scope.spawn(move || {
                let link = asked.link();
                asking.store(true, Ordering::SeqCst);
                let spare = link.tx_slot_spare();
                answered.fetch_add(1, Ordering::SeqCst);
                let claimable = link.tx_slot_claimable();
                answered.fetch_add(1, Ordering::SeqCst);
                let other = link.tx_lend(16, Priority::DEFAULT);
                answered.fetch_add(1, Ordering::SeqCst);
                // The slot by its name: a pointer is not handed between threads.
                (spare, claimable, other.map(|other| other.grant.slot))
            });
            while !asking.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
            std::thread::sleep(Duration::from_millis(100));
            assert_eq!(
                answered.load(Ordering::SeqCst),
                0,
                "no answer is read while another holds the half"
            );
            drop(held);
            asker.join().expect("the asking thread")
        });
        assert_eq!(
            answered.load(Ordering::SeqCst),
            3,
            "each answer, once let go"
        );
        assert_eq!(
            answers,
            (true, true, None),
            "a slot for each link, the slot held, and the pool's other slot the other link's"
        );
        assert!(link.tx.try_hold().is_some(), "no answer keeps the half");
        link.tx_slot_abort(lent.grant.slot);
    }

    /// A link of a pool whose open batch frame would take the last free slot says so
    /// (`tx_slot_spare`), and one with a slot free besides, or with a slot for every link, says
    /// it may keep it.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_link_says_whether_the_slot_it_holds_leaves_one_spare() {
        let (tables, links) = pooled_tx_links(3, 2);
        let first = links[0].tx_lend(16, Priority::DEFAULT).expect("a slot");
        assert!(links[0].tx_slot_spare(), "another is free");
        let second = links[1].tx_lend(16, Priority::DEFAULT).expect("a slot");
        assert!(!links[1].tx_slot_spare(), "it holds the last");
        assert!(links[2].tx_lend(16, Priority::DEFAULT).is_none());
        links[0].tx_slot_abort(first.grant.slot);
        links[1].tx_slot_abort(second.grant.slot);
        assert_eq!(tables.tx_in_use(), 0);
        let own = link();
        let _held = own.tx_lend(16, Priority::DEFAULT).expect("a slot");
        assert!(own.tx_slot_spare(), "slots of its own: always");
    }

    /// A link whose every slot is out, one of them held by a frame the stream took only part of,
    /// writes what it owes when it is asked for a slot and lends the one that frees, with no step
    /// between: one slot serves the frame after a batch the stream has not finished. While the
    /// stream takes nothing, nothing is freed and the ask is refused.
    #[test]
    fn a_slot_asked_while_a_frame_is_owed_is_lent_once_the_stream_takes_it() {
        let link = trying();
        let lent = link.tx_lend(16, Priority::DEFAULT).expect("a free slot");
        let base = lent.base;
        // SAFETY: the slot was just granted to this test, 32 bytes long, and five bytes past its
        // headroom are inside it.
        unsafe {
            core::ptr::copy_nonoverlapping(b"owed!".as_ptr(), base.add(lent.grant.headroom), 5)
        };
        link.pipe().takes.set(Some(3));
        assert_eq!(
            link.tx_slot_send(
                lent.grant.slot,
                lent.grant.headroom,
                5,
                Reliability::Reliable,
                Priority::DEFAULT
            ),
            LinkSendOutcome::Sent
        );
        let other = link
            .tx_lend(16, Priority::DEFAULT)
            .expect("the other slot is free");
        assert!(
            link.tx_lend(16, Priority::DEFAULT).is_none(),
            "the stream takes nothing, so the owed frame keeps its slot"
        );
        link.pipe().takes.set(None);
        let freed = link
            .tx_lend(16, Priority::DEFAULT)
            .expect("the owed frame is written and its slot lent");
        assert_eq!(freed.grant.slot, lent.grant.slot);
        assert_eq!(link.pipe().writes.borrow().concat(), batch(b"owed!"));
        assert_eq!(
            link.pipe().waited_writes.get(),
            0,
            "written without waiting"
        );
        link.tx_slot_abort(other.grant.slot);
        link.tx_slot_abort(freed.grant.slot);
    }

    /// A link that has ended refuses a frame of either kind as gone, writes nothing, and gives
    /// back the slot a lent one lay in. Turned red by a send on an ended link that keeps the slot
    /// (the release skipped before the refusal) or that writes.
    #[test]
    fn an_ended_link_refuses_either_kind_of_frame_and_gives_back_its_slot() {
        let link = trying();
        let lent = link.tx_lend(16, Priority::DEFAULT).expect("a free slot");
        link.end(LostCause::PeerClosed);
        assert_eq!(
            link.tx_slot_send(
                lent.grant.slot,
                lent.grant.headroom,
                5,
                Reliability::Reliable,
                Priority::DEFAULT
            ),
            LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
        );
        assert_eq!(
            link.send_blocking(b"late", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
        );
        assert!(link.pipe().writes.borrow().is_empty(), "nothing written");
        let one = link
            .tx_lend(16, Priority::DEFAULT)
            .expect("the refused frame's slot is back");
        let two = link.tx_lend(16, Priority::DEFAULT).expect("and the other");
        link.tx_slot_abort(one.grant.slot);
        link.tx_slot_abort(two.grant.slot);
    }

    /// A stream that fails a write while the link owes it the rest of a frame ends the link with
    /// the failure kept, and the slot that frame held goes back. Turned red by a failed write
    /// that leaves the owed frame's slot held (`drop_owed` not reached from `fail`).
    #[test]
    fn a_failed_write_ends_the_link_and_gives_back_the_slot_it_owed() {
        let link = trying();
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        let other = link
            .tx_lend(16, Priority::DEFAULT)
            .expect("CONTROL: the other slot is free");
        assert!(
            link.tx_lend(16, Priority::DEFAULT).is_none(),
            "CONTROL: the owed frame holds its slot"
        );
        link.tx_slot_abort(other.grant.slot);
        link.pipe().write_fails.set(true);
        link.service();
        assert_eq!(link.lost(), Some(LostCause::OsError(BROKEN_NUMBER)));
        assert_eq!(
            link.error(),
            Some(SocketFault {
                lost: Some(LostCause::OsError(BROKEN_NUMBER)),
                lost_datagram: None,
            })
        );
        assert!(!link.owes(), "nothing is owed by a link that has ended");
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            batch(b"first")[..3].to_vec(),
            "only what the stream took before it failed"
        );
        let one = link.tx_lend(16, Priority::DEFAULT).expect("a slot is back");
        let two = link.tx_lend(16, Priority::DEFAULT).expect("and the other");
        link.tx_slot_abort(one.grant.slot);
        link.tx_slot_abort(two.grant.slot);
    }

    /// A link closed while it owes the stream the rest of a frame tries it once more without
    /// waiting, writes as much as the stream takes then, and gives back the frame's slot whatever
    /// the stream did not take. Turned red by a close that waits for the stream or keeps the slot.
    #[test]
    fn a_link_closed_while_it_owes_writes_what_the_stream_takes_and_gives_back_the_rest() {
        let link = trying();
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        link.pipe().takes.set(Some(2));
        link.close_blocking();
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            batch(b"first")[..5].to_vec()
        );
        assert_eq!(link.pipe().waited_writes.get(), 0, "nothing waited");
        assert!(link.pipe().shut.get());
        assert_eq!(link.lost(), Some(LostCause::PeerClosed));
        assert!(!link.owes());
        let one = link.tx_lend(16, Priority::DEFAULT).expect("a slot is back");
        let two = link.tx_lend(16, Priority::DEFAULT).expect("and the other");
        link.tx_slot_abort(one.grant.slot);
        link.tx_slot_abort(two.grant.slot);
    }

    /// A frame the session hands over as bytes is copied into a slot the link lends and sent from
    /// there: while every slot is out (one with the session, one held by a frame the stream took in
    /// part, and the stream takes none of what is owed) it is refused as a frame the link lends no
    /// slot for, nothing of it written, and the link goes on. Once the stream takes what is owed,
    /// the slot that frees is lent to the next frame of bytes, written behind the rest. Turned red
    /// by a frame of bytes kept anywhere but a slot, written ahead of the rest owed, or refused in a
    /// way that ends the link.
    #[test]
    fn a_frame_handed_as_bytes_is_sent_from_a_slot_or_refused_when_none_is_free() {
        let link = trying();
        let held = link
            .tx_lend(16, Priority::DEFAULT)
            .expect("the session holds one slot");
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        assert_eq!(
            link.send_blocking(b"next", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot),
            "nowhere to copy it"
        );
        assert_eq!(link.lost(), None);
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            batch(b"first")[..3].to_vec()
        );
        link.pipe().takes.set(None);
        assert_eq!(
            link.send_blocking(b"next", Reliability::Reliable),
            LinkSendOutcome::Sent,
            "the rest owed is written first, and its slot lent"
        );
        assert!(!link.owes());
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            [batch(b"first"), batch(b"next")].concat(),
            "the rest first, then the frame of bytes"
        );
        link.tx_slot_abort(held.grant.slot);
        let one = link
            .tx_lend(16, Priority::DEFAULT)
            .expect("the copy's slot is back");
        let two = link.tx_lend(16, Priority::DEFAULT).expect("and the other");
        link.tx_slot_abort(one.grant.slot);
        link.tx_slot_abort(two.grant.slot);
    }

    /// A frame of another conduit never cuts into one the stream took in part: offered while the
    /// rest is owed, it is not begun, however much of the rest each offer writes, and stays its
    /// sender's; the first offer once the rest is written begins it, behind the whole frame.
    /// Turned red by a link that begins a frame behind an unpaid rest, which puts the second
    /// frame's bytes inside the first on the wire.
    #[test]
    fn a_frame_of_another_conduit_never_cuts_into_one_taken_in_part() {
        let link = trying();
        let first = batch(b"data frame");
        let data = lend(&link, b"data frame");
        link.pipe().takes.set(Some(4));
        assert_eq!(
            link.tx_offer(
                data.slot,
                data.headroom,
                10,
                Reliability::Reliable,
                Priority::Data
            ),
            Some(LinkSendOutcome::Sent),
            "begun, its rest the link's"
        );
        let urgent = lend(&link, b"urgent");
        let offer = || {
            link.tx_offer(
                urgent.slot,
                urgent.headroom,
                6,
                Reliability::Reliable,
                Priority::RealTime,
            )
        };
        assert_eq!(offer(), None, "not begun behind the rest");
        assert_eq!(link.pipe().writes.borrow().concat(), first[..4].to_vec());
        link.pipe().takes.set(Some(3));
        assert_eq!(
            offer(),
            None,
            "a part of the rest written, the rest still owed"
        );
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            first[..7].to_vec(),
            "the offer wrote more of the rest, and nothing of its own"
        );
        link.pipe().takes.set(None);
        assert_eq!(offer(), Some(LinkSendOutcome::Sent));
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            [first, batch(b"urgent")].concat(),
            "the whole first frame, then the other conduit's"
        );
        assert!(!link.owes());
    }

    /// A frame whose sender keeps nothing (a handshake's message, a frame handed over as bytes),
    /// sent while the stream has taken only part of a frame, waits sealed behind it, its slot
    /// held, and a frame offered then is not begun ahead of it; once the stream takes the rest,
    /// the waiting frame follows it whole and both slots go back. Turned red by a link that loses
    /// such a frame behind an owed one (`NoRoom`), or begins another ahead of it.
    #[test]
    fn a_frame_whose_sender_keeps_nothing_waits_behind_one_taken_in_part() {
        let link = trying();
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        let keep = lend(&link, b"hs");
        assert_eq!(
            link.tx_slot_send(
                keep.slot,
                keep.headroom,
                2,
                Reliability::Reliable,
                Priority::Control
            ),
            LinkSendOutcome::Sent,
            "it waits behind the owed one"
        );
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            batch(b"first")[..3].to_vec(),
            "nothing of it written yet"
        );
        assert!(link.owes());
        assert!(
            link.tx_lend(16, Priority::DEFAULT).is_none(),
            "CONTROL: both slots held, the owed frame's and the waiting one's"
        );
        link.pipe().takes.set(None);
        link.service();
        assert!(!link.owes());
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            [batch(b"first"), batch(b"hs")].concat(),
            "the whole owed frame, then the one that waited"
        );
        let one = link.tx_lend(16, Priority::DEFAULT).expect("a slot is back");
        let two = link.tx_lend(16, Priority::DEFAULT).expect("and the other");
        link.tx_slot_abort(one.grant.slot);
        link.tx_slot_abort(two.grant.slot);
    }

    /// A KeepAlive behind a frame that waits already is answered sent and its slot given back: the
    /// waiting frame speaks the line once written. A frame of any other kind behind it waits for
    /// the stream to take what is before it, and follows it. Turned red by a KeepAlive lost behind
    /// a waiting frame (`NoRoom`), or one written, or by another frame lost there.
    #[test]
    fn a_keep_alive_behind_a_waiting_frame_is_answered_sent() {
        let link = StreamFlow::over(Pipe::<true>::default(), buffer(), slotted(4, 32));
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        let keep = wz_session_core::wire_const::T_MID_KEEP_ALIVE;
        assert_eq!(
            send_lent(&link, b"waits", Some(0)),
            LinkSendOutcome::Sent,
            "it waits behind the owed one"
        );
        assert_eq!(
            send_lent(&link, &[keep], Some(0)),
            LinkSendOutcome::Sent,
            "the one that waits speaks for it"
        );
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            batch(b"first")[..3].to_vec(),
            "nothing more written yet"
        );
        link.pipe().room_after_wait.set(Some(64));
        assert_eq!(
            send_lent(&link, b"other", Some(0)),
            LinkSendOutcome::Sent,
            "CONTROL: a frame of another kind waits for the stream behind the waiting one"
        );
        assert_eq!(
            *link.pipe().room_waits.borrow(),
            [SERVICE_WAIT_US],
            "one wait for the stream"
        );
        link.pipe().takes.set(None);
        link.service();
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            [batch(b"first"), batch(b"waits"), batch(b"other")].concat(),
            "no KeepAlive: the owed frame, the waiting one and the other behind it"
        );
        let slots: Vec<_> = core::iter::from_fn(|| link.tx_lend(16, Priority::DEFAULT)).collect();
        assert_eq!(slots.len(), 4, "every slot is back");
        for lent in slots {
            link.tx_slot_abort(lent.grant.slot);
        }
    }

    /// A frame behind one that waits already, on a stream that takes nothing more, waits a lease of
    /// the stream's waits and no more: the link then ends as lost (`Timeout`), the frame is
    /// answered with the writer gone and every slot goes back. Turned red by a wait for the stream
    /// with no bound, which never returns, or one that ends before the lease.
    #[test]
    fn a_frame_behind_a_waiting_one_waits_no_longer_than_the_lease() {
        let link = StreamFlow::over(Pipe::<true>::default(), buffer(), slotted(4, 32));
        link.set_lease(5);
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        assert_eq!(
            send_lent(&link, b"waits", Some(0)),
            LinkSendOutcome::Sent,
            "it waits behind the owed one"
        );
        assert_eq!(
            send_lent(&link, b"third", Some(0)),
            LinkSendOutcome::Dropped(LinkDropCause::WriterGone),
            "the lease ran out with nothing taken"
        );
        assert_eq!(link.lost(), Some(LostCause::Timeout));
        assert_eq!(
            link.pipe().room_waits.borrow().iter().sum::<u64>(),
            5_000,
            "a lease of waits, and no more"
        );
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            batch(b"first")[..3].to_vec(),
            "nothing more written"
        );
        let slots: Vec<_> = core::iter::from_fn(|| link.tx_lend(16, Priority::DEFAULT)).collect();
        assert_eq!(slots.len(), 4, "every slot is back");
        for lent in slots {
            link.tx_slot_abort(lent.grant.slot);
        }
    }

    /// A frame behind one that waits already waits on while the stream takes bytes, however long
    /// the waits add up to: each byte taken starts the lease again, and the frame waits behind
    /// the one that waited once that one is begun. The CONTROL is the stream that takes nothing
    /// (`a_frame_behind_a_waiting_one_waits_no_longer_than_the_lease`). Turned red by a lease
    /// counted from the first wait rather than from the last byte taken.
    #[test]
    fn a_wait_whose_stream_takes_bytes_outlasts_the_lease() {
        let link = StreamFlow::over(Pipe::<true>::default(), buffer(), slotted(4, 32));
        link.set_lease(2);
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        assert_eq!(send_lent(&link, b"waits", Some(0)), LinkSendOutcome::Sent);
        link.pipe().trickle.set(Some(1));
        assert_eq!(
            send_lent(&link, b"third", Some(0)),
            LinkSendOutcome::Sent,
            "the stream took a byte in every wait"
        );
        assert_eq!(link.lost(), None, "the link stands");
        assert_eq!(
            link.pipe().room_waits.borrow().iter().sum::<u64>(),
            4_000,
            "a wait for each byte of the owed frame's rest, past the lease of two"
        );
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            batch(b"first"),
            "the owed frame whole"
        );
        assert!(
            link.owes(),
            "the frame that waited is owed, the third waits behind it"
        );
    }

    /// While a frame waits behind a waiting one for a stream that takes nothing, the link's send
    /// half is not held: a hold asked on another thread meanwhile is had at once, and neither
    /// thread spends the wait on a CPU. The stream's wait for room sleeps its time, as a stack's
    /// does, and the send ends as lost once the lease runs out. Each thread's time on a CPU is
    /// the kernel's account of it. Turned red by a send that keeps the half held while it waits,
    /// which keeps the other thread spinning in `TxHalf::hold` for the rest of the lease, or by
    /// a wait that loops without sleeping.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_frame_waiting_for_the_stream_keeps_no_thread_spinning() {
        use core::sync::atomic::{AtomicBool, Ordering};
        use core::time::Duration;
        use std::time::Instant;

        /// The link, handed to the thread that sends on it.
        struct Sending<'a>(&'a StreamFlow);

        // SAFETY: the sending thread alone reaches the link's stream (the test's `Pipe`) while it
        // runs; the test's thread reaches only the send half, under its hold, which is atomic, and
        // it joins the sending thread before it reads the link again.
        unsafe impl Send for Sending<'_> {}

        impl<'a> Sending<'a> {
            fn link(self) -> &'a StreamFlow {
                self.0
            }
        }

        /// The calling thread's time on a CPU so far, as the kernel accounts it.
        fn cpu_time() -> Duration {
            let stat = std::fs::read_to_string("/proc/thread-self/schedstat")
                .expect("the kernel accounts each thread's time on a CPU");
            let ns = stat
                .split_whitespace()
                .next()
                .and_then(|ns| ns.parse::<u64>().ok())
                .expect("the account opens with the time in nanoseconds");
            Duration::from_nanos(ns)
        }

        const LEASE_MS: u64 = 600;
        let link = StreamFlow::over(Pipe::<true>::default(), buffer(), slotted(4, 32));
        link.set_lease(LEASE_MS);
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        assert_eq!(send_lent(&link, b"waits", Some(0)), LinkSendOutcome::Sent);
        let third = lend(&link, b"third");
        let other = link.tx_lend(16, Priority::DEFAULT).expect("a fourth slot");
        link.pipe().sleeps.set(true);
        let (sending, sent) = (AtomicBool::new(false), AtomicBool::new(false));
        let ((outcome, sender_cpu, waited), (held_after, holder_cpu, still_waiting)) =
            std::thread::scope(|scope| {
                let to_send = Sending(&link);
                let (sending, sent) = (&sending, &sent);
                let sender = scope.spawn(move || {
                    let link = to_send.link();
                    let (cpu, at) = (cpu_time(), Instant::now());
                    sending.store(true, Ordering::SeqCst);
                    let outcome = link.tx_slot_send(
                        third.slot,
                        third.headroom,
                        b"third".len(),
                        Reliability::Reliable,
                        Priority::DEFAULT,
                    );
                    sent.store(true, Ordering::SeqCst);
                    (outcome, cpu_time() - cpu, at.elapsed())
                });
                while !sending.load(Ordering::SeqCst) {
                    std::thread::yield_now();
                }
                std::thread::sleep(Duration::from_millis(LEASE_MS / 4));
                let (cpu, at) = (cpu_time(), Instant::now());
                link.tx_slot_abort(other.grant.slot);
                let held = (at.elapsed(), cpu_time() - cpu, !sent.load(Ordering::SeqCst));
                (sender.join().expect("the sending thread"), held)
            });
        assert!(
            still_waiting,
            "the hold was had while the send still waited for the stream"
        );
        assert!(
            held_after < Duration::from_millis(LEASE_MS / 4),
            "the hold was had at once, not after the lease: {held_after:?}"
        );
        assert!(
            holder_cpu < Duration::from_millis(LEASE_MS / 10),
            "the thread that asked for the hold did not spin for it: {holder_cpu:?}"
        );
        assert_eq!(
            outcome,
            LinkSendOutcome::Dropped(LinkDropCause::WriterGone),
            "the lease ran out with nothing taken"
        );
        assert_eq!(link.lost(), Some(LostCause::Timeout));
        assert!(
            waited >= Duration::from_millis(LEASE_MS),
            "the send slept a lease of waits: {waited:?}"
        );
        assert!(
            sender_cpu < waited / 4,
            "the waiting send slept through its wait: {sender_cpu:?} of {waited:?}"
        );
        let slots: Vec<_> = core::iter::from_fn(|| link.tx_lend(16, Priority::DEFAULT)).collect();
        assert_eq!(slots.len(), 4, "every slot is back");
        for lent in slots {
            link.tx_slot_abort(lent.grant.slot);
        }
    }

    /// A KeepAlive handed over while the stream owes the rest of a frame and nothing waits is
    /// answered sent at once, not written and its slot given back: the owed frame speaks the line
    /// once written. A frame handed over behind it takes the waiting cell without a wait for the
    /// stream, and follows the owed frame. The CONTROL is that frame, of another kind, which
    /// waits in the cell. Turned red by a KeepAlive behind an owed frame sealed into the waiting
    /// cell, which makes the frame behind it wait for the stream, or by one written.
    #[test]
    fn a_keep_alive_behind_an_owed_frame_is_answered_sent() {
        let link = StreamFlow::over(Pipe::<true>::default(), buffer(), slotted(4, 32));
        let keep = wz_session_core::wire_const::T_MID_KEEP_ALIVE;
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        assert_eq!(
            send_lent(&link, &[keep], Some(0)),
            LinkSendOutcome::Sent,
            "the owed frame speaks for the KeepAlive"
        );
        let free: Vec<_> = core::iter::from_fn(|| link.tx_lend(16, Priority::DEFAULT)).collect();
        assert_eq!(free.len(), 3, "the KeepAlive's slot is back");
        for lent in free {
            link.tx_slot_abort(lent.grant.slot);
        }
        assert_eq!(
            send_lent(&link, b"other", Some(0)),
            LinkSendOutcome::Sent,
            "CONTROL: a frame of another kind waits in the cell"
        );
        assert!(
            link.pipe().room_waits.borrow().is_empty(),
            "nothing waited for the stream"
        );
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            batch(b"first")[..3].to_vec(),
            "nothing more written yet"
        );
        link.pipe().takes.set(None);
        link.service();
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            [batch(b"first"), batch(b"other")].concat(),
            "the owed frame, then the frame behind it, and no KeepAlive"
        );
        let slots: Vec<_> = core::iter::from_fn(|| link.tx_lend(16, Priority::DEFAULT)).collect();
        assert_eq!(slots.len(), 4, "every slot is back");
        for lent in slots {
            link.tx_slot_abort(lent.grant.slot);
        }
    }

    /// A Close handed over behind a frame that waits already is kept as the link's last write, no
    /// slot held for it: closing the link writes the owed frame, the waiting one and then the
    /// Close, and gives back every slot. A second Close is answered sent and written once. Turned
    /// red by a Close lost behind a waiting frame, or one written ahead of the waiting frame.
    #[test]
    fn a_close_behind_a_waiting_frame_is_the_links_last_write() {
        let link = StreamFlow::over(Pipe::<true>::default(), buffer(), slotted(4, 32));
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        assert_eq!(
            send_lent(&link, b"waits", Some(0)),
            LinkSendOutcome::Sent,
            "it waits behind the owed one"
        );
        let close = [wz_session_core::wire_const::T_MID_CLOSE | 0x20, 0x07];
        assert_eq!(link.tx_last(&close), LinkSendOutcome::Sent, "kept");
        assert_eq!(
            link.tx_last(&close),
            LinkSendOutcome::Sent,
            "a link has one Close to write"
        );
        assert_eq!(
            link.tx_last(&[0; 3]),
            LinkSendOutcome::Dropped(LinkDropCause::Oversize),
            "a Close is two bytes"
        );
        link.pipe().takes.set(None);
        link.close_blocking();
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            [batch(b"first"), batch(b"waits"), batch(&close)].concat(),
            "the owed frame, the waiting one, then the Close once"
        );
        let slots: Vec<_> = core::iter::from_fn(|| link.tx_lend(16, Priority::DEFAULT)).collect();
        assert_eq!(slots.len(), 4, "every slot is back");
        for lent in slots {
            link.tx_slot_abort(lent.grant.slot);
        }
    }

    /// A Close waits for the batch a sender keeps because the link refused to begin it: the link
    /// writes the rest it owes and not the Close, until it is told no batch is kept, and then the
    /// Close. A Close with nothing refused before it is written as soon as the stream takes it. A
    /// build whose sessions keep no refused batch holds the Close for none. Turned red by a link
    /// that writes its last write while a refused batch is still kept, which puts the Close ahead
    /// of data staged before it.
    #[test]
    fn a_close_waits_for_the_batch_a_sender_keeps() {
        let link = trying();
        let data = lend(&link, b"data frame");
        link.pipe().takes.set(Some(4));
        assert_eq!(
            link.tx_offer(
                data.slot,
                data.headroom,
                10,
                Reliability::Reliable,
                Priority::Data
            ),
            Some(LinkSendOutcome::Sent)
        );
        let kept = lend(&link, b"kept");
        assert_eq!(
            link.tx_offer(
                kept.slot,
                kept.headroom,
                4,
                Reliability::Reliable,
                Priority::DataHigh
            ),
            None,
            "refused behind the rest, its sender keeps it"
        );
        link.tx_slot_abort(kept.slot);
        let close = [wz_session_core::wire_const::T_MID_CLOSE | 0x20, 0x07];
        link.pipe().takes.set(None);
        assert_eq!(link.tx_last(&close), LinkSendOutcome::Sent);
        if wz_session_core::link::SESSION_KEEPS_REFUSED {
            assert_eq!(
                link.pipe().writes.borrow().concat(),
                batch(b"data frame"),
                "the rest, and the Close held for the kept batch"
            );
            assert!(!link.owes(), "a held Close keeps no write owed");
            link.tx_kept_none();
        }
        // A build whose sessions keep no refused batch holds the Close for none.
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            [batch(b"data frame"), batch(&close)].concat(),
            "the Close once no batch is kept"
        );

        let clear = trying();
        assert_eq!(clear.tx_last(&close), LinkSendOutcome::Sent);
        assert_eq!(clear.pipe().writes.borrow().concat(), batch(&close));
    }

    /// A link closed while a frame waits behind the owed one writes both as far as the stream
    /// takes them, owed first, and gives back both slots. Turned red by a close that keeps the
    /// waiting frame's slot or writes it ahead of the owed one.
    #[test]
    fn a_link_closed_with_a_frame_waiting_writes_it_behind_the_owed_one() {
        let link = trying();
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        assert_eq!(send_lent(&link, b"close", Some(0)), LinkSendOutcome::Sent);
        link.pipe().takes.set(None);
        link.close_blocking();
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            [batch(b"first"), batch(b"close")].concat()
        );
        assert!(link.pipe().shut.get());
        let one = link.tx_lend(16, Priority::DEFAULT).expect("a slot is back");
        let two = link.tx_lend(16, Priority::DEFAULT).expect("and the other");
        link.tx_slot_abort(one.grant.slot);
        link.tx_slot_abort(two.grant.slot);
    }

    /// A link that owes nothing has room at once however full its stream is, also while every
    /// slot is with the session, whose open batches take the message or are sent first and the
    /// slot lent again, and has room once it has ended, so the send that follows reports the end.
    /// Turned red by a question of room that waits for the stream, or one that counts the slots the
    /// session holds (the book read in place of `claimable`), which answers congested below.
    #[test]
    fn a_link_that_owes_nothing_has_room_whatever_slots_its_session_holds() {
        let link = trying();
        link.pipe().full.set(true);
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, RoomWait::Drop { wait_us: 1_000 }),
            RoomAnswer::at_once(LinkRoom::Free)
        );
        let one = link.tx_lend(16, Priority::DEFAULT).expect("a free slot");
        let two = link.tx_lend(16, Priority::DEFAULT).expect("the other");
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, RoomWait::Block { wait_us: 5_000_000 }),
            RoomAnswer::at_once(LinkRoom::Free),
            "every slot is with the session, which settles its own"
        );
        link.end(LostCause::PeerClosed);
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, RoomWait::Drop { wait_us: 1_000 }),
            RoomAnswer::at_once(LinkRoom::Free),
            "an ended link has room, for its send to report the end"
        );
        assert!(
            link.pipe().room_waits.borrow().is_empty(),
            "the stream was never asked"
        );
        link.tx_slot_abort(one.grant.slot);
        link.tx_slot_abort(two.grant.slot);
    }

    /// A droppable message's question of room waits for the send half another thread holds, as a
    /// read's service holds it to write and look at what the link owes, and answers room once it
    /// is let go of: the read's hold is no send standing in front of the message, and a question
    /// that took it for congestion would have its message dropped with success. The hold is the
    /// test's own here, and the question is asked from another thread. CONTROL: a question asked
    /// with the half free answers room at once. Turned red by a droppable question that only tries
    /// the half (`try_hold` for a droppable message), which answers congested while it is held.
    #[test]
    fn a_droppable_question_waits_for_a_service_holding_the_send_half() {
        use core::sync::atomic::{AtomicBool, Ordering};
        use core::time::Duration;

        /// The link, handed to the thread that asks it.
        struct Asked<'a>(&'a Trying);

        // SAFETY: while the asking thread runs, the test's thread reaches nothing of the link but
        // the half's hold, which is atomic, and it joins that thread before it reads the link.
        unsafe impl Send for Asked<'_> {}

        impl<'a> Asked<'a> {
            fn link(self) -> &'a Trying {
                self.0
            }
        }

        let drop_wait = RoomWait::Drop { wait_us: 1_000 };
        let link = trying();
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, drop_wait),
            RoomAnswer::at_once(LinkRoom::Free),
            "CONTROL: the half free"
        );
        let (asking, answered) = (AtomicBool::new(false), AtomicBool::new(false));
        let service = link.tx.hold();
        let answer = std::thread::scope(|scope| {
            let asked = Asked(&link);
            let (asking, answered) = (&asking, &answered);
            let asker = scope.spawn(move || {
                let link = asked.link();
                asking.store(true, Ordering::SeqCst);
                let answer = link.wait_for_room(Priority::DEFAULT, drop_wait);
                answered.store(true, Ordering::SeqCst);
                answer
            });
            while !asking.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
            std::thread::sleep(Duration::from_millis(100));
            let early = answered.load(Ordering::SeqCst);
            drop(service);
            let answer = asker.join().expect("the asking thread");
            assert!(
                !early,
                "no answer while the service holds the half: {answer:?}"
            );
            answer
        });
        assert_eq!(
            answer,
            RoomAnswer::at_once(LinkRoom::Free),
            "room once let go"
        );
        assert!(
            link.pipe().room_waits.borrow().is_empty(),
            "the stream was never asked"
        );
    }

    /// A link lent one slot, as the pico ABI lends its links one
    /// (`LINK_TX_SLOTS`), has room while its session's open batch holds that slot: the message
    /// joins the batch, or sends it and takes the slot again, as zenoh-pico appends to the batch
    /// its one write buffer holds or flushes it first. Turned red by a question that counts the
    /// slot the session holds (the book read in place of `claimable`), which answers congested
    /// and has the session drop a blocking message and settle its expiry.
    #[test]
    fn a_link_whose_one_slot_holds_its_sessions_open_batch_has_room() {
        let link: StreamFlow = StreamFlow::over(Pipe::<true>::default(), buffer(), slotted(1, 32));
        let open = link
            .tx_lend(16, Priority::DEFAULT)
            .expect("the one slot, for the session's open batch");
        assert!(
            link.tx_lend(16, Priority::DEFAULT).is_none(),
            "CONTROL: the open batch holds the link's one slot"
        );
        for wait in [
            RoomWait::Block { wait_us: 5_000_000 },
            RoomWait::Drop { wait_us: 1_000 },
        ] {
            assert_eq!(
                link.wait_for_room(Priority::DEFAULT, wait),
                RoomAnswer::at_once(LinkRoom::Free),
                "{wait:?}"
            );
        }
        assert!(
            link.pipe().room_waits.borrow().is_empty(),
            "the stream was never asked"
        );
        link.tx_slot_abort(open.grant.slot);
    }

    /// A link of a pool whose one slot another link's open batch holds is congested at once,
    /// whatever the message may wait, and has room once the slot is back: the pool is the
    /// session's other links', which no step of this one frees. Turned red by a question that does
    /// not ask its store (`claimable`) under the hold, which answers room below.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_link_of_a_pool_with_no_slot_left_is_congested_at_once() {
        let (tables, links) = pooled_tx_links(2, 1);
        let held = links[0]
            .tx_lend(16, Priority::DEFAULT)
            .expect("the pool's one slot");
        assert_eq!(tables.tx_in_use(), 1);
        for wait in [
            RoomWait::Drop { wait_us: 1_000 },
            RoomWait::Block { wait_us: 1_000_000 },
        ] {
            assert_eq!(
                links[1].wait_for_room(Priority::DEFAULT, wait),
                RoomAnswer::at_once(LinkRoom::Congested),
                "{wait:?}"
            );
        }
        links[0].tx_slot_abort(held.grant.slot);
        assert_eq!(
            links[1].wait_for_room(Priority::DEFAULT, RoomWait::Block { wait_us: 1_000 }),
            RoomAnswer::at_once(LinkRoom::Free),
            "the slot is back in the pool"
        );
        assert!(
            links[1].pipe().room_waits.borrow().is_empty(),
            "the stream was never asked"
        );
    }

    /// A write the stream fails ends the link with the failure kept, and the frame's slot goes
    /// back with it. Turned red by a failed write that keeps the slot (the
    /// release skipped on the error), or that is not reported.
    #[test]
    fn a_failed_write_ends_the_link_and_gives_back_its_slot() {
        let link = trying();
        link.pipe().write_fails.set(true);
        assert_eq!(
            send_lent(&link, b"lost", None),
            LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
        );
        assert_eq!(link.lost(), Some(LostCause::OsError(BROKEN_NUMBER)));
        assert_eq!(
            link.error(),
            Some(SocketFault {
                lost: Some(LostCause::OsError(BROKEN_NUMBER)),
                lost_datagram: None,
            })
        );
        assert!(link.pipe().writes.borrow().is_empty(), "nothing written");
        let one = link
            .tx_lend(16, Priority::DEFAULT)
            .expect("the frame's slot is back");
        let two = link.tx_lend(16, Priority::DEFAULT).expect("and the other");
        link.tx_slot_abort(one.grant.slot);
        link.tx_slot_abort(two.grant.slot);
    }

    /// A session of this engine over the stream link, and what a droppable and a blocking message
    /// do when the stream takes no more bytes: the same decisions the tokio engine's session makes
    /// over its writer's queue. Built where the session sends a Push: `switchboard` is the feature
    /// of this crate that brings the session core's Push codec into its build.
    #[cfg(all(
        feature = "switchboard",
        feature = "held-sessions",
        not(feature = "session-slot")
    ))]
    mod session_room {
        extern crate std;

        #[cfg(all(feature = "transport-qos", feature = "transport-batching"))]
        use std::vec::Vec;
        use wz_session_core::qos::CongestionControl;
        use wz_session_core::qos::Priority;
        use wz_session_core::sample::QosLevel;
        use wz_session_core::session_init_params::{SessionInitParams, TxQueueConf};
        use wz_session_core::signing_key::SigningKey;

        use super::Pipe;
        use crate::ip_link::{owned_link, OwnedLink};
        use crate::link_body::LinkBody;
        use crate::link_cells::OneTask;
        use crate::link_storage::TxRegion;
        use crate::owned_session::{owned_actions, OwnedLinkParts};
        use crate::session_runtime::SessionHandle;
        use crate::stream_link::{StreamFlow, STREAM_RX_CAPACITY};
        use crate::sync::Shared;
        use crate::time::{ClockSource, CoopTime};
        use crate::CoopRuntime;

        /// The session's waits, each of its own so an ask names the one it spent.
        const DROP_WAIT_US: u64 = 1_234;
        const CLOSE_WAIT_US: u64 = 4_242;

        #[derive(Clone, Copy)]
        struct Stopped;

        impl ClockSource for Stopped {
            fn now_us(&self) -> u64 {
                1_000_000
            }
        }

        type Heap = LinkBody<Pipe>;

        /// What the test's pipe under `link`, made as a stream, recorded.
        fn pipe(link: &Heap) -> &super::PipeState {
            match link {
                LinkBody::Stream(flow) => flow.pipe(),
                _ => panic!("the test's link is made over a stream"),
            }
        }

        /// A session whose frames each leave at once (no batch window), with the waits above.
        fn params() -> SessionInitParams {
            SessionInitParams {
                whatami: wz_session_core::WhatAmI::Peer,
                zid: [0x0A, 0x0B, 0x0C, 0x0D].into(),
                seq_num_res: wz_session_core::policy::SnResolution::Bits32,
                req_id_res: 2,
                batch_size: 1024,
                lease_ms: 10_000,
                keep_alive: wz_session_core::session_init_params::KeepAliveConf::PICO,
                initial_sn: 0,
                cookie: wz_session_core::session_init_params::cookie_bytes([0u8; 16]),
                tx_queue: TxQueueConf {
                    wait_before_drop_us: DROP_WAIT_US,
                    wait_before_close_us: CLOSE_WAIT_US,
                    batching: false,
                    ..TxQueueConf::of_snapshot(
                        &wz_session_core::policy::SessionPolicy::defaults(),
                        &wz_session_core::limits::SessionLimits::BUILD,
                    )
                },
                link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
                policy: wz_session_core::policy::SessionPolicy::defaults(),
                limits: wz_session_core::limits::SessionLimits::BUILD,
                cookie_signing_key: SigningKey::new(std::vec![7u8; 32])
                    .expect(">=32-byte key")
                    .into(),
                region: None,
                key_gate: wz_session_core::session_init_params::OutboundKeyGate::Canon,
            }
        }

        /// A link over a stream that writes without waiting, as much as it takes.
        #[cfg(any(feature = "transport-keepalive", feature = "codec-close"))]
        fn trying_link() -> crate::link_cells::CellRc<Heap> {
            trying_link_of(4)
        }

        /// [`trying_link`] with `slots` outbound slots.
        #[cfg(any(feature = "transport-keepalive", feature = "codec-close"))]
        fn trying_link_of(slots: usize) -> crate::link_cells::CellRc<Heap> {
            crate::link_cells::CellRc::try_boxed(Heap::from(StreamFlow::with_buffers(
                Pipe::<true>::default(),
                STREAM_RX_CAPACITY,
                TxRegion::heap(slots, 2048),
            )))
            .expect("the heap has room")
        }

        /// A link over a stream that cannot write without waiting.
        fn link() -> crate::link_cells::CellRc<Heap> {
            crate::link_cells::CellRc::try_boxed(Heap::from(StreamFlow::with_buffers(
                Pipe::<false>::default(),
                STREAM_RX_CAPACITY,
                TxRegion::heap(4, 2048),
            )))
            .expect("the heap has room")
        }

        /// The session's parts and its handle on its actions, as the session's pump holds both.
        type Owned = (
            SessionHandle<Stopped, Heap, Shared>,
            OwnedLinkParts<Stopped, Heap, Shared, OwnedLink<Heap, OneTask>>,
        );

        /// The actions of a session over `link`, which the session's parts own, on `runtime`'s
        /// clock: the session's handle on the actions, and the parts, which keep the link and the
        /// actions while a test reads them, declared after the handle so it goes first.
        fn owned(link: crate::link_cells::CellRc<Heap>, runtime: &CoopRuntime<Stopped>) -> Owned {
            owned_with(link, runtime, params())
        }

        /// [`owned`], the session made with `params`.
        fn owned_with(
            link: crate::link_cells::CellRc<Heap>,
            runtime: &CoopRuntime<Stopped>,
            params: SessionInitParams,
        ) -> Owned {
            let Ok(opened) = owned_link(link) else {
                panic!("a link made just now has one handle");
            };
            let (_key, parts) =
                owned_actions::<Stopped, Heap, Shared, _>(opened, params, CoopTime::new(runtime))
                    .expect("the heap has room");
            (parts.actions().clone(), parts)
        }

        /// [`owned`], established as a session that completed its handshake stands
        /// (`SessionLinkActions::enter_established`): a data send before establishment is
        /// refused before it asks the stream for room, and each case here is about that ask.
        fn established(
            link: crate::link_cells::CellRc<Heap>,
            runtime: &CoopRuntime<Stopped>,
        ) -> Owned {
            let (actions, held) = owned(link, runtime);
            actions.enter_established();
            (actions, held)
        }

        /// The stream is told the most one frame of its session's negotiated batch takes once the
        /// session is established, the batch behind its length, which the batch counts: what a
        /// stream that holds what its peer has not taken answers room by. CONTROL: nothing is
        /// told before. Turned red by a link that keeps the queue's shape from its stream, or a
        /// frame counted other than its batch.
        #[test]
        fn an_established_session_tells_its_stream_the_frame_of_its_batch() {
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = owned(link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            assert_eq!(
                pipe(&link).low_water.get(),
                None,
                "CONTROL: nothing told before the session is established"
            );
            actions.enter_established();
            let batch = actions.negotiated_batch_mtu();
            assert!(
                batch < STREAM_RX_CAPACITY,
                "CONTROL: a batch below the largest a stream carries ({batch})"
            );
            assert_eq!(pipe(&link).low_water.get(), Some(batch));
        }

        /// A droppable message on a stream that takes no more bytes is owed whole, nothing written
        /// and nothing waited for; one behind it is dropped at once, closing nothing; once the
        /// stream takes bytes again the owed one is written first, then the next. Turned red by a
        /// question of room that waits for the stream within the message's wait, or a send that
        /// writes a stream with no room.
        #[test]
        fn a_droppable_message_on_a_full_stream_is_owed_and_the_next_dropped_at_once() {
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = established(link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            pipe(&link).full.set(true);
            for key in ["home/owed", "home/drop"] {
                actions
                    .send_push_literal_qos(key, b"D", true, Priority::DEFAULT)
                    .expect("a congestion drop is not the caller's error");
            }
            assert!(
                pipe(&link).writes.borrow().is_empty(),
                "nothing reached the stream"
            );
            assert!(
                pipe(&link)
                    .room_waits
                    .borrow()
                    .iter()
                    .all(|&wait| wait == 0),
                "nothing waited for the stream: {:?}",
                pipe(&link).room_waits.borrow()
            );
            assert!(
                !actions.take_congestion_close(),
                "dropping a droppable message closes nothing"
            );
            pipe(&link).full.set(false);
            actions
                .send_push_literal_qos("home/next", b"N", true, Priority::DEFAULT)
                .expect("a stream that takes bytes is written");
            assert_eq!(
                pipe(&link).writes.borrow().len(),
                2,
                "the owed message, then the next; the one behind it was dropped"
            );
        }

        /// A blocking message on a stream that takes no more bytes is owed whole and its send
        /// returns: nothing waits for the stream, nothing is written, and nothing closes. Once the
        /// stream takes bytes the next send writes it first. Turned red by a question of room
        /// that waits for the stream, which closes the session after the message's wait.
        ///
        /// The session reads a message's congestion control off the message's own QoS, as
        /// upstream does, so the Push here carries `Block` in its QoS extension. A session built
        /// without `pubsub-qos` writes no QoS on the Pushes it publishes, every one of which is
        /// then droppable, but it still honours the QoS of a Push that carries one; asking for
        /// `Block` through the publish metadata would hold this test to that feature.
        #[test]
        fn a_blocking_message_on_a_full_stream_is_owed_and_closes_nothing() {
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = established(link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            pipe(&link).full.set(true);
            let mut push = wz_session_core::push_build::build_push_literal("home/block", b"B")
                .expect("a literal Put encodes");
            wz_session_core::declare_ext_qos::set_push_qos(
                &mut push,
                QosLevel::DEFAULT.with_congestion(CongestionControl::Block),
            )
            .expect("a message's extension chain takes its QoS");
            actions
                .send_network_message_qos(
                    wz_session_core::network_message::NetworkMessage::Push(alloc::boxed::Box::new(
                        push,
                    )),
                    true,
                    false,
                    Priority::DEFAULT,
                )
                .expect("the message is handed over");
            assert!(
                pipe(&link).writes.borrow().is_empty(),
                "nothing reached the stream"
            );
            assert!(
                pipe(&link)
                    .room_waits
                    .borrow()
                    .iter()
                    .all(|&wait| wait == 0),
                "nothing waited for the stream: {:?}",
                pipe(&link).room_waits.borrow()
            );
            assert!(!actions.take_congestion_close(), "nothing closes");
            pipe(&link).full.set(false);
            actions
                .send_push_literal_qos("home/next", b"N", true, Priority::DEFAULT)
                .expect("a stream that takes bytes is written");
            assert_eq!(
                pipe(&link).writes.borrow().len(),
                2,
                "the owed message, then the next"
            );
        }

        /// Two conduits alternate reliable messages in one window over a stream link that holds
        /// the slots its session needs (`TxRegion::for_link`): every message reaches the stream
        /// once, each conduit's in the order it was sent, as before the link sent its bytes
        /// through its slots. Turned red by a link that holds fewer slots than its session needs
        /// (`TxRegion::for_link` without its `max`), whose frames are refused for want of one.
        #[cfg(all(feature = "transport-qos", feature = "transport-batching"))]
        #[test]
        fn two_conduits_alternating_on_a_stream_lose_no_message() {
            use wz_session_core::link::STREAM_BATCH_LENGTH_BYTES;
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = owned(
                crate::link_cells::CellRc::try_boxed(Heap::from(StreamFlow::with_buffers(
                    Pipe::<false>::default(),
                    STREAM_RX_CAPACITY,
                    TxRegion::for_link(0, 0, 1024 + STREAM_BATCH_LENGTH_BYTES),
                )))
                .expect("the heap has room"),
                &runtime,
            );
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            assert!(
                actions.set_qos_offer(true),
                "the session carries a conduit for each priority"
            );
            // Established after its offer is set, as a handshake settles the offer first: a data
            // send before establishment is refused.
            actions.enter_established();
            let payloads: Vec<Vec<u8>> = (0..6u8).map(|n| std::vec![0xE0 | n; 4]).collect();
            actions.batch_start().expect("a window opens");
            for (n, payload) in payloads.iter().enumerate() {
                let priority = if n % 2 == 0 {
                    Priority::Data
                } else {
                    Priority::DataHigh
                };
                actions
                    .send_push_literal_qos("home/two", payload, true, priority)
                    .expect("a push");
            }
            actions.batch_stop().expect("the window closes");
            let wire = pipe(&link).writes.borrow().concat();
            let at = |payload: &[u8]| {
                wire.windows(payload.len())
                    .position(|bytes| bytes == payload)
            };
            for payload in &payloads {
                assert_eq!(
                    wire.windows(payload.len())
                        .filter(|bytes| *bytes == payload.as_slice())
                        .count(),
                    1,
                    "{payload:?} reaches the stream once"
                );
            }
            for lane in 0..2 {
                let order: Vec<usize> = payloads
                    .iter()
                    .skip(lane)
                    .step_by(2)
                    .filter_map(|payload| at(payload.as_slice()))
                    .collect();
                assert_eq!(order.len(), 3, "conduit {lane} sent all three");
                assert!(
                    order.windows(2).all(|pair| pair[0] < pair[1]),
                    "conduit {lane} leaves in the order it was sent: {order:?}"
                );
            }
        }

        /// The frames of a stream's wire, each read by its length.
        #[cfg(any(feature = "transport-keepalive", feature = "codec-close"))]
        fn frames_of(wire: &[u8]) -> std::vec::Vec<&[u8]> {
            let mut frames = std::vec::Vec::new();
            let mut rest = wire;
            while let Some((&head, after)) = rest.split_first_chunk::<2>() {
                let len = usize::from(u16::from_le_bytes(head));
                assert!(after.len() >= len, "a frame cut short: {wire:?}");
                let (frame, next) = after.split_at(len);
                frames.push(frame);
                rest = next;
            }
            assert!(rest.is_empty(), "bytes past the last frame: {wire:?}");
            frames
        }

        /// The session's transport messages `sent`, made while the stream has taken only part of
        /// a data frame, wait behind that frame and leave whole once the stream takes the rest and
        /// the drive offers what the conduits keep: the wire is the data frame, then one frame for
        /// each message, of the transport message ids `mids` in that order. The CONTROL is the
        /// wire before the stream takes more, the data frame's first bytes alone.
        #[cfg(any(feature = "transport-keepalive", feature = "codec-close"))]
        fn wait_behind_a_frame_taken_in_part(
            sent: impl FnOnce(&SessionHandle<Stopped, Heap, Shared>),
            mids: &[u8],
        ) {
            wait_behind_a_frame_taken_in_part_on(trying_link(), sent, mids);
        }

        /// [`wait_behind_a_frame_taken_in_part`] over `link`.
        #[cfg(any(feature = "transport-keepalive", feature = "codec-close"))]
        fn wait_behind_a_frame_taken_in_part_on(
            link: crate::link_cells::CellRc<Heap>,
            sent: impl FnOnce(&SessionHandle<Stopped, Heap, Shared>),
            mids: &[u8],
        ) {
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = established(link, &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            pipe(&link).takes.set(Some(3));
            actions
                .send_push_literal_qos("home/first", b"F", true, Priority::Data)
                .expect("begun: the stream takes a part");
            assert_eq!(
                pipe(&link).writes.borrow().concat().len(),
                3,
                "CONTROL: the data frame's first bytes alone"
            );
            sent(&actions);
            assert_eq!(
                pipe(&link).writes.borrow().concat().len(),
                3,
                "nothing of a message cuts into the frame"
            );
            pipe(&link).takes.set(None);
            crate::session_drive::SessionDatagramLink::service(&*link);
            actions.offer_kept();
            let wire = pipe(&link).writes.borrow().concat();
            let frames = frames_of(&wire);
            assert!(frames[0].windows(10).any(|bytes| bytes == b"home/first"));
            let headers: std::vec::Vec<u8> = frames[1..]
                .iter()
                .filter_map(|frame| frame.first().map(|header| header & 0x1f))
                .collect();
            assert_eq!(headers, mids, "the data frame, then each message: {wire:?}");
        }

        /// A KeepAlive the session sends while its link has written only part of a data frame
        /// is answered by that frame and not written: the wire is the data frame alone once the
        /// stream takes the rest, as upstream's tracker is reset by the batch its tx task wrote.
        /// Turned red by a link that writes a KeepAlive behind an owed frame.
        #[cfg(feature = "transport-keepalive")]
        #[test]
        fn a_keep_alive_sent_while_a_frame_stands_in_part_is_answered_by_it() {
            wait_behind_a_frame_taken_in_part(|actions| actions.send_keep_alive(), &[]);
        }

        /// A Close the session sends while its link has written only part of a data frame is
        /// not lost: it waits behind the frame and leaves once the stream takes the rest. Turned
        /// red by a Close lost behind an owed frame.
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_sent_while_a_frame_stands_in_part_leaves_behind_it() {
            wait_behind_a_frame_taken_in_part(
                |actions| {
                    actions
                        .send_close_with_reason(wz_session_core::close_reason::CloseReason::Generic)
                },
                &[wz_session_core::wire_const::T_MID_CLOSE],
            );
        }

        /// A Close sent behind a KeepAlive that a frame the stream took in part answers is not
        /// lost: the Close is kept apart as the link's last write and leaves behind the frame,
        /// with no KeepAlive between them. Turned red by a KeepAlive written behind the owed
        /// frame, or a Close lost behind it.
        #[cfg(all(feature = "transport-keepalive", feature = "codec-close"))]
        #[test]
        fn a_close_sent_behind_an_answered_keep_alive_leaves_behind_the_frame() {
            wait_behind_a_frame_taken_in_part(
                |actions| {
                    actions.send_keep_alive();
                    actions
                        .send_close_with_reason(wz_session_core::close_reason::CloseReason::Generic)
                },
                &[wz_session_core::wire_const::T_MID_CLOSE],
            );
        }

        /// A Close sent while its link has no slot free, the link holding one of its two for a
        /// data frame the stream took in part and the test the other, is not lost: the link keeps
        /// its two bytes apart, no slot asked, and writes them behind the frame once the stream
        /// takes the rest. The CONTROL is a lend of the link before the Close, which finds no
        /// slot. Turned red by a Close written into a slot of the link (`send_control_lent`, or a
        /// copy of its bytes), which finds none free.
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_its_link_has_no_slot_for_is_the_links_last_write() {
            use wz_session_core::link::BoxedLinkDriver;

            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = established(trying_link_of(2), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            pipe(&link).takes.set(Some(3));
            actions
                .send_push_literal_qos("home/first", b"F", true, Priority::Data)
                .expect("begun: the stream takes a part");
            let other =
                BoxedLinkDriver::tx_lend(&*link, 16, Priority::DEFAULT).expect("the other slot");
            assert!(
                BoxedLinkDriver::tx_lend(&*link, 16, Priority::DEFAULT).is_none(),
                "CONTROL: no slot free"
            );
            actions.send_close_with_reason(wz_session_core::close_reason::CloseReason::Generic);
            pipe(&link).takes.set(None);
            crate::session_drive::SessionDatagramLink::service(&*link);
            actions.offer_kept();
            let wire = pipe(&link).writes.borrow().concat();
            let frames = frames_of(&wire);
            assert!(frames[0].windows(10).any(|bytes| bytes == b"home/first"));
            let headers: std::vec::Vec<u8> = frames[1..]
                .iter()
                .filter_map(|frame| frame.first().map(|header| header & 0x1f))
                .collect();
            assert_eq!(
                headers,
                [wz_session_core::wire_const::T_MID_CLOSE],
                "the data frame, then the Close: {wire:?}"
            );
            BoxedLinkDriver::tx_slot_abort(&*link, other.grant.slot);
        }

        /// A Close of a link taken down at once (`close_for_capacity`), sent behind a KeepAlive
        /// that a data frame the stream took in part answers, is not lost: the link keeps its two
        /// bytes as its last write, and they leave behind the frame once the stream takes the
        /// rest. Turned red by a link that drops a Close behind an owed frame (`NoRoom`), or
        /// writes the KeepAlive.
        #[cfg(all(feature = "transport-keepalive", feature = "codec-close"))]
        #[test]
        fn a_close_at_once_behind_an_answered_keep_alive_is_the_links_last_write() {
            wait_behind_a_frame_taken_in_part(
                |actions| {
                    actions.send_keep_alive();
                    actions.close_for_capacity();
                },
                &[wz_session_core::wire_const::T_MID_CLOSE],
            );
        }

        /// A Close leaves behind the data staged before it: a message of another conduit kept
        /// behind a frame the stream took in part goes first, then the Close, as upstream's Close
        /// waits in the Background queue behind what was queued before it. The CONTROL is the
        /// wire after the link's own step alone: the frame, and neither the kept message nor the
        /// Close. Asked of a build whose places keep what the link refuses. Turned red by a Close
        /// written by the link ahead of the batches the places keep.
        #[cfg(all(feature = "codec-close", feature = "transport-qos"))]
        #[test]
        fn a_close_leaves_behind_the_data_staged_before_it() {
            if !wz_session_core::link::SESSION_KEEPS_REFUSED {
                return;
            }
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = owned(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            assert!(
                actions.set_qos_offer(true),
                "the session carries a conduit for each priority"
            );
            actions.enter_established();
            pipe(&link).takes.set(Some(3));
            actions
                .send_push_literal_qos("home/first", b"F", true, Priority::Data)
                .expect("begun: the stream takes a part");
            let mut push = wz_session_core::push_build::build_push_literal("home/second", b"S")
                .expect("a literal Put encodes");
            wz_session_core::declare_ext_qos::set_push_qos(
                &mut push,
                QosLevel::DEFAULT.with_congestion(CongestionControl::Block),
            )
            .expect("a message's extension chain takes its QoS");
            actions
                .send_network_message_qos(
                    wz_session_core::network_message::NetworkMessage::Push(alloc::boxed::Box::new(
                        push,
                    )),
                    true,
                    false,
                    Priority::DataHigh,
                )
                .expect("the message is handed over");
            actions.send_close_with_reason(wz_session_core::close_reason::CloseReason::Generic);
            pipe(&link).takes.set(None);
            crate::session_drive::SessionDatagramLink::service(&*link);
            assert_eq!(
                frames_of(&pipe(&link).writes.borrow().concat()).len(),
                1,
                "CONTROL: the frame alone"
            );
            actions.offer_kept();
            let wire = pipe(&link).writes.borrow().concat();
            let frames = frames_of(&wire);
            let last = frames.last().expect("frames");
            assert_eq!(
                last.first().map(|header| header & 0x1f),
                Some(wz_session_core::wire_const::T_MID_CLOSE),
                "the Close last: {wire:?}"
            );
            let second = wire
                .windows(11)
                .position(|bytes| bytes == b"home/second")
                .expect("the kept message left");
            assert!(
                second < wire.len() - last.len(),
                "the kept message before the Close: {wire:?}"
            );
        }

        /// A lean message sent while the stream owes the rest of an earlier one, behind a
        /// KeepAlive that owed message answers, is not lost: its send place writes it as a batch
        /// of its own and keeps it, and it leaves behind the earlier one once the stream takes the
        /// rest and the drive offers what the conduits keep, no KeepAlive written. The CONTROL is
        /// the wire after the link's own step alone, which holds the earlier message and not the
        /// kept one. Asked of a build whose places keep what the link refuses. Turned red by a
        /// lean message lost behind the owed one, or a KeepAlive written behind it.
        #[cfg(all(feature = "transport-lowlatency", feature = "transport-keepalive"))]
        #[test]
        fn a_lean_message_behind_an_answered_keep_alive_is_kept_not_lost() {
            if !wz_session_core::link::SESSION_KEEPS_REFUSED {
                return;
            }
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = owned(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            assert!(actions.set_lowlatency_offer(true), "a lean session");
            actions.enter_established();
            pipe(&link).takes.set(Some(3));
            actions
                .send_push_literal_qos("home/first", b"F", true, Priority::Data)
                .expect("begun: the stream takes a part");
            actions.send_keep_alive();
            let mut push = wz_session_core::push_build::build_push_literal("home/second", b"S")
                .expect("a literal Put encodes");
            wz_session_core::declare_ext_qos::set_push_qos(
                &mut push,
                QosLevel::DEFAULT.with_congestion(CongestionControl::Block),
            )
            .expect("a message's extension chain takes its QoS");
            actions
                .send_network_message_qos(
                    wz_session_core::network_message::NetworkMessage::Push(alloc::boxed::Box::new(
                        push,
                    )),
                    true,
                    false,
                    Priority::Data,
                )
                .expect("the message is handed over");
            pipe(&link).takes.set(None);
            crate::session_drive::SessionDatagramLink::service(&*link);
            let has =
                |wire: &[u8], what: &[u8]| wire.windows(what.len()).any(|bytes| bytes == what);
            let control = pipe(&link).writes.borrow().concat();
            assert!(has(&control, b"home/first"), "CONTROL: {control:?}");
            assert!(!has(&control, b"home/second"), "CONTROL: kept, {control:?}");
            actions.offer_kept();
            let wire = pipe(&link).writes.borrow().concat();
            let frames = frames_of(&wire);
            let first = frames
                .iter()
                .position(|frame| has(&frame[..], b"home/first"))
                .expect("the earlier message left");
            let second = frames
                .iter()
                .position(|frame| has(&frame[..], b"home/second"))
                .expect("the kept message left");
            assert!(first < second, "behind the earlier message: {wire:?}");
            assert!(
                !frames.iter().any(|frame| {
                    frame.first().map(|header| header & 0x1f)
                        == Some(wz_session_core::wire_const::T_MID_KEEP_ALIVE)
                }),
                "no KeepAlive written: {wire:?}"
            );
        }

        /// A session over `link`, established with a conduit for each priority, whose stream took
        /// the first bytes of a data frame and no more since: a blocking message for each key of
        /// `window` in the Data conduit's open window, and behind the owed frame an express one
        /// of the more urgent DataHigh conduit (`home/express`), which leaves its own window and
        /// none other and waits in the link.
        #[cfg(all(
            feature = "transport-batching",
            feature = "transport-qos",
            feature = "transport-keepalive"
        ))]
        fn window_behind_a_waiting_frame(
            actions: &SessionHandle<Stopped, Heap, Shared>,
            link: &Heap,
            window: &[&str],
        ) {
            assert!(
                actions.set_qos_offer(true),
                "the session carries a conduit for each priority"
            );
            actions.enter_established();
            pipe(link).takes.set(Some(3));
            actions
                .send_push_literal_qos("home/first", b"F", true, Priority::Data)
                .expect("begun: the stream takes a part");
            actions.batch_start().expect("a window opens");
            let blocking = |key: &str, express: bool, priority: Priority| {
                let mut push = wz_session_core::push_build::build_push_literal(key, b"B")
                    .expect("a literal Put encodes");
                wz_session_core::declare_ext_qos::set_push_qos(
                    &mut push,
                    QosLevel::DEFAULT.with_congestion(CongestionControl::Block),
                )
                .expect("a message's extension chain takes its QoS");
                actions
                    .send_network_message_qos(
                        wz_session_core::network_message::NetworkMessage::Push(
                            alloc::boxed::Box::new(push),
                        ),
                        true,
                        express,
                        priority,
                    )
                    .expect("the message is handed over");
            };
            for key in window {
                blocking(key, false, Priority::Data);
            }
            blocking("home/express", true, Priority::DataHigh);
        }

        /// A window's batch flushed while the stream owes the rest of a frame and another frame
        /// waits behind it is not lost in a build whose send places keep nothing the link refuses:
        /// the batch waits in the link for the stream to take what is before it, and leaves behind
        /// the frame that waited. The CONTROL is the wire before the flush, which holds none of
        /// the window's message. Turned red by a link that answers the flushed batch with no room
        /// (`NoRoom`) and drops it.
        #[cfg(all(
            feature = "transport-batching",
            feature = "transport-qos",
            feature = "transport-keepalive"
        ))]
        #[test]
        fn a_window_flushed_behind_a_waiting_frame_waits_for_the_stream() {
            if wz_session_core::link::SESSION_KEEPS_REFUSED {
                return;
            }
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = owned(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            window_behind_a_waiting_frame(&actions, &link, &["home/second"]);
            let has =
                |wire: &[u8], what: &[u8]| wire.windows(what.len()).any(|bytes| bytes == what);
            let control = pipe(&link).writes.borrow().concat();
            assert!(
                !has(&control, b"home/second"),
                "CONTROL: in the window, {control:?}"
            );
            pipe(&link).room_after_wait.set(Some(4096));
            actions.batch_flush().expect("the window is flushed");
            pipe(&link).takes.set(None);
            crate::session_drive::SessionDatagramLink::service(&*link);
            let wire = pipe(&link).writes.borrow().concat();
            let frames = frames_of(&wire);
            let at = |key: &[u8]| frames.iter().position(|frame| has(&frame[..], key));
            let second = at(b"home/second").expect("the window's message left");
            let express = at(b"home/express").expect("the express message left");
            assert!(express < second, "behind the frame that waited: {wire:?}");
            assert!(!actions.take_congestion_close(), "nothing closes");
        }

        /// Two sessions on one thread, each over a stream its peer does not read while the other
        /// runs, so that neither reads what the other writes: each flushes a window behind a frame
        /// that waits, one after the other, and neither waits for good. Each flush returns once a
        /// lease of the session's (the one `enter_established` states to the link, not the one
        /// a link bounds its waits by before) passed with
        /// nothing of what its link owes taken, and its link ends as lost (`Timeout`); nothing
        /// of either window reached its stream. Turned red by a wait for the stream with no bound,
        /// which never returns, or a link that waits past the lease or not as long.
        #[cfg(all(
            feature = "transport-batching",
            feature = "transport-qos",
            feature = "transport-keepalive"
        ))]
        #[test]
        fn two_ends_that_read_each_other_not_end_their_waits_within_the_lease() {
            if wz_session_core::link::SESSION_KEEPS_REFUSED {
                return;
            }
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            // Not the lease a link bounds its waits by before its session states one.
            let lease_ms = 3_000;
            let leased = || SessionInitParams {
                lease_ms,
                ..params()
            };
            let ends = [
                owned_with(trying_link(), &runtime, leased()),
                owned_with(trying_link(), &runtime, leased()),
            ];
            let window = ["home/w0", "home/w1", "home/w2", "home/w3"];
            for (actions, held) in &ends {
                // SAFETY: the copy is read while the link's parts, which hold its sink, live.
                let link = unsafe { held.pump().reference() };
                window_behind_a_waiting_frame(actions, &link, &window);
            }
            let lease_us = lease_ms * 1_000;
            for (actions, held) in &ends {
                // SAFETY: as above.
                let link = unsafe { held.pump().reference() };
                actions.batch_flush().expect("the flush returns");
                let LinkBody::Stream(flow) = &*link else {
                    panic!("the test's link is made over a stream");
                };
                assert_eq!(
                    flow.lost(),
                    Some(wz_session_core::link::LostCause::Timeout),
                    "the link ended"
                );
                assert_eq!(
                    pipe(&link).room_waits.borrow().iter().sum::<u64>(),
                    lease_us,
                    "a lease of waits, and no more"
                );
                let wire = pipe(&link).writes.borrow().concat();
                assert!(
                    !wire.windows(7).any(|bytes| bytes == b"home/w0"),
                    "nothing of the window reached the stream: {wire:?}"
                );
            }
        }

        /// A blocking message of another conduit sent while the stream still owes a frame is
        /// written into a slot and kept by its conduit's send place, not begun by the link: once
        /// the stream takes the owed frame, the drive's offer of the kept batches writes the
        /// message whole behind it, and nothing closes. The CONTROL is the stream after the
        /// link's own step alone, which holds the owed frame and nothing of the kept one. In a build
        /// whose session keeps nothing the link refuses, the message waits in the link behind the
        /// owed frame instead, and the link's own step writes both. Turned
        /// red by a link that begins a frame behind one it owes (a stream link answering
        /// `tx_offer` as the provided form does), or by a kept batch the offer does not reach.
        #[cfg(feature = "transport-qos")]
        #[test]
        fn a_message_of_another_conduit_waits_whole_behind_an_owed_frame() {
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = owned(link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            assert!(
                actions.set_qos_offer(true),
                "the session carries a conduit for each priority"
            );
            actions.enter_established();
            pipe(&link).full.set(true);
            actions
                .send_push_literal_qos("home/first", b"F", true, Priority::Data)
                .expect("owed whole: the stream takes nothing");
            let mut push = wz_session_core::push_build::build_push_literal("home/second", b"S")
                .expect("a literal Put encodes");
            wz_session_core::declare_ext_qos::set_push_qos(
                &mut push,
                QosLevel::DEFAULT.with_congestion(CongestionControl::Block),
            )
            .expect("a message's extension chain takes its QoS");
            actions
                .send_network_message_qos(
                    wz_session_core::network_message::NetworkMessage::Push(alloc::boxed::Box::new(
                        push,
                    )),
                    true,
                    false,
                    Priority::DataHigh,
                )
                .expect("the message is handed over");
            assert!(
                pipe(&link).writes.borrow().is_empty(),
                "nothing reached the stream"
            );
            pipe(&link).full.set(false);
            crate::session_drive::SessionDatagramLink::service(&*link);
            let has = |write: &[u8], key: &[u8]| write.windows(key.len()).any(|bytes| bytes == key);
            if wz_session_core::link::SESSION_KEEPS_REFUSED {
                let writes = pipe(&link).writes.borrow();
                assert_eq!(writes.len(), 1, "CONTROL: the owed frame alone");
                assert!(has(&writes[0], b"home/first"));
            }
            actions.offer_kept();
            let writes = pipe(&link).writes.borrow();
            assert_eq!(writes.len(), 2, "the kept message, once");
            assert!(
                has(&writes[1], b"home/second") && !has(&writes[1], b"home/first"),
                "whole, in a frame of its own, behind the owed one"
            );
            assert!(!actions.take_congestion_close(), "nothing closes");
        }
    }

    /// A session's own senders pacing its link's window (`SessionLinkActions::pace_link_window`),
    /// on a clock the test moves: a put made while the link was written within the quiet floor,
    /// or past it with nothing heard, joins the open batch and wakes the flusher once, and the
    /// batch leaves by the flush the wake owes, by the next put past the batching time limit, or
    /// by the window's end. Each case is measured
    /// against the same session's puts before it paced the window, each a write of its own.
    #[cfg(all(
        feature = "switchboard",
        feature = "held-sessions",
        feature = "paced-window",
        target_has_atomic = "ptr",
        not(feature = "session-slot")
    ))]
    mod paced_window {
        extern crate std;

        use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
        use std::sync::Arc;
        use std::vec::Vec;

        use wz_session_core::link::SENDER_QUIET_FLOOR_US;
        use wz_session_core::session_init_params::{SessionInitParams, TxQueueConf};
        use wz_session_core::signing_key::SigningKey;

        use super::Pipe;
        use crate::ip_link::{owned_link, OwnedLink};
        use crate::link_body::LinkBody;
        use crate::link_cells::OneTask;
        use crate::link_storage::TxRegion;
        use crate::owned_session::{owned_actions, OwnedLinkParts};
        use crate::session_runtime::SessionHandle;
        use crate::stream_link::{StreamFlow, STREAM_RX_CAPACITY};
        use crate::sync::Shared;
        use crate::time::{ClockSource, CoopTime};
        use crate::CoopRuntime;

        /// Where each test's clock starts, in microseconds.
        const START_US: u64 = 1_000_000;

        /// The puts of a burst, more than one so the batch the window holds is told apart from a
        /// write of one.
        const BURST: u8 = 5;

        /// A clock the test moves, each test's own.
        #[derive(Clone, Copy)]
        struct Hand(&'static AtomicU64);

        impl ClockSource for Hand {
            fn now_us(&self) -> u64 {
                self.0.load(Ordering::SeqCst)
            }
        }

        impl Hand {
            fn advance_us(self, us: u64) {
                self.0.fetch_add(us, Ordering::SeqCst);
            }
        }

        type Heap = LinkBody<Pipe>;

        /// What the test's pipe under `link`, made as a stream, recorded.
        fn pipe(link: &Heap) -> &super::PipeState {
            match link {
                LinkBody::Stream(flow) => flow.pipe(),
                _ => panic!("the test's link is made over a stream"),
            }
        }

        /// How many writes reached the stream.
        fn writes(link: &Heap) -> usize {
            pipe(link).writes.borrow().len()
        }

        /// Whether the write `at` carries `payload`.
        fn carries(link: &Heap, at: usize, payload: &[u8]) -> bool {
            pipe(link).writes.borrow()[at]
                .windows(payload.len())
                .any(|bytes| bytes == payload)
        }

        /// The payload of the `n`th put, which no other put and no header byte repeats.
        fn payload(n: u8) -> Vec<u8> {
            std::vec![0xE0 | n; 4]
        }

        /// A session whose queue batches (`TxQueueConf::batching`), as the window the senders
        /// pace needs.
        fn params() -> SessionInitParams {
            SessionInitParams {
                whatami: wz_session_core::WhatAmI::Peer,
                zid: [0x0A, 0x0B, 0x0C, 0x0D].into(),
                seq_num_res: wz_session_core::policy::SnResolution::Bits32,
                req_id_res: 2,
                batch_size: 1024,
                lease_ms: 10_000,
                keep_alive: wz_session_core::session_init_params::KeepAliveConf::PICO,
                initial_sn: 0,
                cookie: wz_session_core::session_init_params::cookie_bytes([0u8; 16]),
                tx_queue: TxQueueConf {
                    batching: true,
                    ..TxQueueConf::of_snapshot(
                        &wz_session_core::policy::SessionPolicy::defaults(),
                        &wz_session_core::limits::SessionLimits::BUILD,
                    )
                },
                link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
                policy: wz_session_core::policy::SessionPolicy::defaults(),
                limits: wz_session_core::limits::SessionLimits::BUILD,
                cookie_signing_key: SigningKey::new(std::vec![7u8; 32])
                    .expect(">=32-byte key")
                    .into(),
                region: None,
                key_gate: wz_session_core::session_init_params::OutboundKeyGate::Canon,
            }
        }

        /// The session's parts and its handle on its actions, the handle declared first so it
        /// goes first.
        type Owned = (
            SessionHandle<Hand, Heap, Shared>,
            OwnedLinkParts<Hand, Heap, Shared, OwnedLink<Heap, OneTask>>,
        );

        /// An established session over a stream that takes every byte, on `runtime`'s clock.
        fn established(runtime: &CoopRuntime<Hand>) -> Owned {
            let link = crate::link_cells::CellRc::try_boxed(Heap::from(StreamFlow::with_buffers(
                Pipe::<false>::default(),
                STREAM_RX_CAPACITY,
                TxRegion::heap(4, 2048),
            )))
            .expect("the heap has room");
            let Ok(opened) = owned_link(link) else {
                panic!("a link made just now has one handle");
            };
            let (_key, parts) =
                owned_actions::<Hand, Heap, Shared, _>(opened, params(), CoopTime::new(runtime))
                    .expect("the heap has room");
            let actions = parts.actions().clone();
            actions.enter_established();
            (actions, parts)
        }

        /// A wake that counts its calls in `woken`.
        fn counting(woken: &Arc<AtomicUsize>) -> Arc<dyn Fn() + Send + Sync> {
            let woken = Arc::clone(woken);
            Arc::new(move || {
                woken.fetch_add(1, Ordering::SeqCst);
            })
        }

        /// Put the payloads of `puts` on the session, one put each.
        fn put(actions: &SessionHandle<Hand, Heap, Shared>, puts: core::ops::Range<u8>) {
            for n in puts {
                actions
                    .send_push_literal("home/paced", &payload(n), true)
                    .expect("a stream that takes bytes is written");
            }
        }

        /// A burst at one instant leaves in two writes where the window is paced: the first put
        /// at once, the link quiet, and the rest together by the one flush their wake owes, which
        /// is rung once. The same session's burst before it paced the window is a write a put.
        /// Turned red by a paced put that writes the link it found written within the floor
        /// (`TxConduits::paced_may_write`), a burst that rings the wake for each put
        /// (`TxConduits::owe_paced`), or a flush that writes nothing owed.
        #[test]
        fn a_burst_in_a_paced_window_leaves_in_two_writes() {
            static NOW: AtomicU64 = AtomicU64::new(START_US);
            let runtime = CoopRuntime::try_new(Hand(&NOW)).expect("the heap has room");
            let (actions, held) = established(&runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            put(&actions, 0..BURST);
            assert_eq!(
                writes(&link),
                usize::from(BURST),
                "CONTROL: a window nobody paces writes each put"
            );

            let woken = Arc::new(AtomicUsize::new(0));
            actions.pace_link_window(counting(&woken));
            let before = writes(&link);
            put(&actions, BURST..2 * BURST);
            assert_eq!(writes(&link) - before, 1, "the first put leaves at once");
            assert!(carries(&link, before, &payload(BURST)));
            assert_eq!(woken.load(Ordering::SeqCst), 1, "the burst rings once");

            assert!(actions.flush_paced(), "the burst's rest was owed");
            assert_eq!(writes(&link) - before, 2, "the rest leave in one write");
            for n in BURST + 1..2 * BURST {
                assert!(carries(&link, before + 1, &payload(n)), "put {n} in it");
            }
            assert!(!actions.flush_paced(), "nothing is owed after it");
            assert_eq!(writes(&link) - before, 2);
            assert_eq!(woken.load(Ordering::SeqCst), 1);
        }

        /// A put of a one-way stream made once the batching time limit has passed since the link's
        /// last write writes what the window held with it; one at the quiet floor, and one a
        /// microsecond short of the limit, are held, the link having heard nothing. Turned red by a
        /// sender that writes at the floor alone, or a limit read as passed only past it.
        #[test]
        fn a_put_past_the_batching_time_limit_writes_what_the_window_held() {
            static NOW: AtomicU64 = AtomicU64::new(START_US);
            let clock = Hand(&NOW);
            let runtime = CoopRuntime::try_new(clock).expect("the heap has room");
            let (actions, held) = established(&runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            let woken = Arc::new(AtomicUsize::new(0));
            actions.pace_link_window(counting(&woken));

            let limit_us = params().tx_queue.batching_time_limit_us;
            assert!(
                limit_us > SENDER_QUIET_FLOOR_US,
                "CONTROL: the limit lies past the floor"
            );
            put(&actions, 0..1);
            assert_eq!(writes(&link), 1, "a lone put leaves at once");
            clock.advance_us(SENDER_QUIET_FLOOR_US);
            put(&actions, 1..2);
            assert_eq!(writes(&link), 1, "at the floor, a stream's put is held");
            assert_eq!(woken.load(Ordering::SeqCst), 1);
            clock.advance_us(limit_us - SENDER_QUIET_FLOOR_US - 1);
            put(&actions, 2..3);
            assert_eq!(writes(&link), 1, "short of the limit, the put is held");
            clock.advance_us(1);
            put(&actions, 3..4);
            assert_eq!(writes(&link), 2, "at the limit, the put writes the window");
            for n in 1..4 {
                assert!(carries(&link, 1, &payload(n)), "with put {n} it held");
            }
            assert!(!actions.flush_paced(), "the put's write left nothing owed");
            assert_eq!(writes(&link), 2);
        }

        /// The window's end writes what it holds, and every put after it is a write of its own,
        /// the clock standing still. Turned red by an end that leaves the held batch in the
        /// window, or one that leaves the window open.
        #[test]
        fn the_paced_window_s_end_writes_what_it_holds() {
            static NOW: AtomicU64 = AtomicU64::new(START_US);
            let runtime = CoopRuntime::try_new(Hand(&NOW)).expect("the heap has room");
            let (actions, held) = established(&runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            let woken = Arc::new(AtomicUsize::new(0));
            actions.pace_link_window(counting(&woken));
            put(&actions, 0..2);
            assert_eq!(writes(&link), 1, "the second put is held");

            actions.end_paced_window();
            assert_eq!(writes(&link), 2, "the end writes it");
            assert!(carries(&link, 1, &payload(1)));
            put(&actions, 2..2 + BURST);
            assert_eq!(
                writes(&link),
                2 + usize::from(BURST),
                "a write a put once the window is closed"
            );
            assert_eq!(woken.load(Ordering::SeqCst), 1, "and nothing more rings");
        }
    }
}
