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
//! A link writes a frame where the session encoded it, and the stream answers how much of it it
//! took. What becomes of the rest is one of two modules'. `in_call`, the default, waits for the
//! stream and hands it the rest until it took the frame whole, as zenoh-pico's send does in its
//! socket's write under its transmit lock (`vendor/zenoh-pico/src/link/link.c` @
//! `z_result_t _z_link_send_wbuf(`): the send returns with its frame written whole, and a stream that takes nothing
//! for the session's `wait_before_close` ends its link.
//!
//! `rest`, in a build whose reader waits for no link (`keeps-rest`), waits for no stream. A send
//! writes what the stream takes now, and the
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
//!
//! A write the stream fails ends what the link writes at once, and what it reads once the receive
//! has handed over what the stream holds: a peer that closes with bytes of ours unread resets the
//! connection, and what it sent before the reset still waits in the stream, which hands it over
//! before it reports the reset, as upstream's reader takes it. So the receive reads on until the
//! stream gives its end, fails a read, or holds nothing more, and the link is lost then, for the
//! failure the stream reported first. A link that writes nothing more keeps no peer: no keep-alive
//! leaves it, so waiting for the stream's end would hold its face until a lease ran out, where
//! zenoh-pico's client ends its transport at the first keep-alive its link fails to send
//! (`vendor/zenoh-pico/src/transport/unicast/lease.c` @ `_Z_INFO("Send keep alive failed.");`).

use core::cell::{Cell, RefCell};
use core::ffi::c_int;
use core::fmt::Debug;
use core::hint::cold_path;
use core::mem::MaybeUninit;
use core::net::{IpAddr, SocketAddr};
#[cfg(feature = "placed-reads")]
use core::ptr::NonNull;
#[cfg(feature = "link-interfaces")]
use wz_session_core::link::{InterfaceBounds, InterfaceNames};

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use alloc::vec;

#[cfg(feature = "close-tells-peers")]
use wz_session_core::close_confirm::{AnswerScan, CloseAnswer};
use wz_session_core::close_confirm::{CloseAsks, CloseQuestion};
use wz_session_core::close_reason::CLOSE_BYTES;
#[cfg(feature = "transport-compression")]
use wz_session_core::compression::BATCH_HEADER_BYTES;
use wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES;
use wz_session_core::link::records::TxLane;
#[cfg(wz_room_promises)]
use wz_session_core::link::RoomPermit;
use wz_session_core::link::{
    Carried, CloseWait, LinkCause, LinkCauseKind, LinkDropCause, LinkEnds, LinkRoom,
    LinkSendOutcome, LostCause, RoomAnswer, RoomWait, TxLent, TxSlot, Unacknowledged, UnitPart,
    DEFAULT_LINK_MTU, STREAM_BATCH_LENGTH_BYTES, UDP_LINK_MTU,
};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;
use wz_session_core::session_init_params::TcpConnection;
use wz_session_core::tx_ring::Marked;

use crate::atomic::{AtomicU8, Ordering};
use crate::erased_socket::{
    Absent, AnySide, Carry, DatagramSide, ErasedSocket, HoldsSocket, PlacedSockets, Side,
    SocketFault, StreamSide,
};
use crate::link_storage::{RxRegion, TxRegion, Unwritten};
use crate::read_right::ReadRight;
use crate::session_drive::{
    AfterUnit, CloseClock, CloseTurn, HeldUnit, LinkProto, PostedRead, WalkedBy, CLOSE_OVER_US,
};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::session_drive::{LinkWait, WaitOn};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::udp_link::DatagramSocket;
use crate::udp_link::{ends_fit, SERVICE_WAIT_MS};
#[cfg(feature = "handshake-sieve")]
use wz_session_core::handshake_sieve::HandshakeSieve;
#[cfg(all(feature = "serial", feature = "handshake-sieve"))]
use wz_session_core::serial_link::FrameThrough;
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

mod ahead;
mod datagram;
// What becomes of the bytes a stream did not take as it was handed a frame: one of the two.
#[cfg(not(feature = "keeps-rest"))]
mod in_call;
#[cfg(feature = "fragment-pacing")]
mod paced;
#[cfg(feature = "keeps-rest")]
mod rest;
pub use datagram::DatagramPeer;
#[cfg(all(
    test,
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "fragment-pacing"
))]
pub(crate) use paced::PACED_FRAMES;

/// The receive buffer of a link that takes the largest batch zenoh can negotiate: its length and
/// the batch behind it.
pub const STREAM_RX_CAPACITY: usize = u16::MAX as usize + STREAM_BATCH_LENGTH_BYTES;

/// The longest an open that waits for its connection or its handshake waits, in microseconds: the
/// connect timeout of a zenoh-pico session. A dial a session begins waits for nothing and is timed
/// by the session.
pub const OPEN_WAIT_US: u64 = 10_000_000;

/// Whether a link over a stream names its peer by the certificate it presented
/// ([`StreamSocket::peer_common_name`], the subject's `cert_common_name`): a build of the heap
/// profile that names them (`peer-cert-names`) over a secure channel. The name is owned text and
/// the slot profile links no allocator (`session-slot`), so a build of that profile names none,
/// whichever crate turned the switch on. Where it does, a stream whose
/// peer's end certificate cannot be read as one is refused at its handshake's end, before a link
/// is made of it, as upstream's links refuse it; a build that names no peer reads no certificate.
pub const NAMES_PEERS_BY_CERTIFICATE: bool = cfg!(all(
    feature = "peer-cert-names",
    feature = "secure-stream",
    feature = "alloc",
    not(feature = "session-slot")
));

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

/// Whether the build links a stream that may hold its input in places of its own
/// (`StreamSocket::holds_its_input`): a constant the compiler drops what such a stream alone needs by, so
/// a build without one keeps none of it.
const PLACED_READS: bool = cfg!(feature = "placed-reads");

/// Input a stream holds in a place of its own, lent to its link to read where it lies
/// (`StreamSocket::hold_input`).
#[cfg(feature = "placed-reads")]
#[derive(Debug)]
pub struct HeldInput(NonNull<[u8]>);

#[cfg(feature = "placed-reads")]
impl HeldInput {
    /// The input that lies in `run`.
    ///
    /// # Safety
    /// Every byte of `run` is written, and until the link lets go of the input
    /// (`StreamSocket::let_go_input`) or the stream is dropped the run stays where it is, reached by
    /// this value alone.
    pub const unsafe fn over(run: NonNull<[u8]>) -> Self {
        Self(run)
    }

    /// The bytes.
    ///
    /// # Safety
    /// The caller reads and writes them no more once it lets go of the input.
    unsafe fn bytes<'a>(self) -> &'a mut [u8] {
        // SAFETY: as `Self::over` was promised, and the caller's.
        unsafe { &mut *self.0.as_ptr() }
    }
}

/// What ended a wait of a send for its stream ([`StreamSocket::wait_to_write`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteWake {
    /// The stream takes more bytes, or has failed, which the write that follows reports.
    Room,
    /// The stream holds input unread and has no room.
    Input,
    /// The peer ended its half of the stream and there is no room: a peer that sends no more reads
    /// no more, as neither zenoh nor zenoh-pico ends one half alone.
    PeerLeft,
    /// The time was up first.
    Spent,
}

impl WriteWake {
    /// What a wait for room alone answers.
    pub const fn of_room(room: bool) -> Self {
        if room {
            Self::Room
        } else {
            Self::Spent
        }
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
    /// ([`LostCause::Stated`]). No answer is provided: a stream whose failures carry no cause says
    /// so itself, and one that forgot them does not compile.
    fn lost_cause_of(error: &Self::Error) -> LostCause;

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

    /// Whether a stream of this type can be made at all: `Absent` for [`NoStream`], the stream
    /// of a dial a stack does not carry, and `Present` for every stream that is one. A stack that
    /// names no stream it can make holds links with none of the stream flow's state or code
    /// (`crate::erased_socket::PlacedSockets::Streams`). The datagram twin is
    /// `DatagramSocket::Carried`.
    type Carried: Carry;

    /// Whether the stack resets the connection when the stream is let go of with input of its
    /// peer's still unread, and throws away what it had not yet delivered of the stream's own, as
    /// a TCP does (RFC 1122 4.2.2.13; lwIP's `tcp_close`, `vendor/lwip/src/core/tcp.c` @
    /// `if ((pcb->refused_data != NULL) || (pcb->rcv_wnd != TCP_WND_MAX(pcb))) {`). The
    /// reader of a link over such a stream reads the peer out before the stream is let go, to its
    /// end or until it was quiet with every byte in its stack ([`Self::holds_sent`],
    /// `StreamFlow::read_out_turn`); a link over one that resets nothing lets it go once the
    /// peer has every byte, and carries none of that read. The provided answer is `true`, so a stream
    /// that does not say is closed the careful way.
    const CLOSE_WITH_UNREAD_RESETS: bool = true;

    /// Whether a write that answers none of its bytes taken may have given the stream below a part
    /// of them, to be finished by the next write of the same bytes, as a secure channel's record
    /// is: such a write has begun its frame. The provided answer is `false`, a stream that counts
    /// every byte it takes.
    const TAKES_UNCOUNTED: bool = false;

    /// Whether a read short of its room says nothing of what the stream holds behind it, as a secure
    /// channel's does: it opens one record, however many the stream below delivered. The link reads on
    /// until a read finds none. The provided answer is `false`, a stream whose read takes all there is.
    const READS_RECORDS: bool = false;

    /// Write `bytes`, in order, as far as the stream takes them: how many it took. A stream that
    /// writes without waiting ([`Self::WRITES_NOW`]) takes what it has room for, `0` when
    /// it has none and fewer than all when it has some; one that does not returns once it has
    /// taken them all. A failure is the stream's end for its reads as well, once they gave what
    /// the stream holds: the link writes nothing more and is lost where its receive meets that end.
    fn write(&self, bytes: &[u8]) -> Result<usize, Self::Error>;

    /// [`Self::write`] of `parts`, one after another as one run of bytes, as far as the stream
    /// takes them: how many it took, counted from the first byte of the first part, fewer than
    /// all only where the stream had no room for more. The link hands it every record its ring has
    /// published, so a stack that takes several buffers in one call (a socket's `sendmsg`) writes
    /// them in one. The provided form writes them part by part, a write each, up to the first the
    /// stream did not take whole.
    fn write_gather(&self, parts: &[&[u8]]) -> Result<usize, Self::Error> {
        let mut taken = 0usize;
        for part in parts {
            let took = self.write(part)?;
            taken = taken.saturating_add(took);
            if took < part.len() {
                break;
            }
        }
        Ok(taken)
    }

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
    /// which is lost as a best-effort frame may be. A failure ends what the link writes, as
    /// upstream ends the pair on its companion's failed write, and the link once its receive meets
    /// the connection's end, which a failure is for its reads as one of [`Self::write`] is. Asked
    /// only of a connection that carries frames apart ([`Self::apart_mtu`]); the provided form
    /// takes none.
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

    /// The session over the connection is established. A connection that carries more than its one
    /// stream reads that stream alone until then, for the handshake is on it and nothing orders it
    /// before what the peer sends beside it once it is established itself: upstream starts the
    /// read tasks of a link and of its companion only then
    /// (`io/zenoh-transport/src/unicast/universal/transport.rs` @
    /// `associated_link.start_rx(transport, other_lease);`). The provided form reads one stream.
    #[cfg(feature = "quic")]
    fn session_established(&self) {}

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

    /// [`Self::wait_writable`] for a send whose own call is what steps its link, as nothing else
    /// reads the link while the send waits: a wait its peer's leaving ends too, and, where `input`,
    /// the stream's input, which may hold the peer's word that it leaves. Room is answered before
    /// either. The provided form is the wait for room of a stream that tells of nothing else.
    fn wait_to_write(&self, timeout_us: u64, input: bool) -> (WriteWake, u64) {
        let _ = input;
        let (room, took_us) = self.wait_writable(timeout_us);
        (WriteWake::of_room(room), took_us)
    }

    /// Have the stream answer room ([`Self::wait_writable`]) only while it can take `bytes`
    /// more: the most one frame of its link takes, which the link learns once its session has
    /// negotiated its batch (`BoxedLinkDriver::shape_tx_queue`), as a socket's send low-water
    /// mark (`SO_SNDLOWAT`) is the room its writability asks for. A stream whose room its
    /// platform answers keeps nothing, the provided form.
    fn set_send_low_water(&self, bytes: usize) {
        let _ = bytes;
    }

    /// [`Self::wait_readable`] of the stream's reader, by its right: a read it posted
    /// ([`Self::read_posted_by`]) is settled first, since what that read takes never ends the wait.
    /// The provided form is the wait of a stream that posts none.
    fn wait_readable_by(&self, right: ReadRight<'_>, timeout_ms: c_int) {
        let _ = right;
        self.wait_readable(timeout_ms);
    }

    /// Read what is queued into `buf` without blocking, by the stream's one right to be read:
    /// `Ok(Some(n))` for `n` bytes, `Ok(Some(0))` when the peer has closed the stream, `Ok(None)`
    /// when nothing is queued.
    fn try_read_by(
        &self,
        right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, Self::Error>;

    /// [`Self::try_read_by`] of a stream its caller holds alone, which nothing reads beside it.
    fn try_read(&mut self, buf: &mut [u8]) -> Result<Option<usize>, Self::Error> {
        // SAFETY: the stream is borrowed alone for the read, so no other right reads it.
        let right = unsafe { ReadRight::of_one_socket() };
        self.try_read_by(right, buf)
    }

    /// Whether a read of this stream by its link is posted into the buffer it is given and
    /// completes there after the call returns, as a socket on a completion port does
    /// (docs/size/win-budget/win-io-structure.md section 4.1), in place of a read of what is queued:
    /// the link then reads through [`Self::read_posted_by`], keeps its buffer where it is while a read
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
    unsafe fn read_posted_by(
        &self,
        right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, Self::Error> {
        self.try_read_by(right, buf)
    }

    /// Whether the stream holds its input in places of its own, where the link reads it
    /// ([`Self::hold_input`]) rather than in its buffer: that takes only a batch that lies whole in
    /// no place, read there by [`Self::try_read_by`]. Asked once, where the link is made. The
    /// provided answer is no.
    #[cfg(feature = "placed-reads")]
    fn holds_its_input(&self) -> bool {
        false
    }

    /// The oldest input that lies in one piece, for the link to read where it lies until it lets
    /// go of it ([`Self::let_go_input`]), by the stream's one right to be read; an empty run and
    /// `None` as [`Self::try_read_by`] answers `0` and `None`. Asked only of a stream that holds
    /// its input ([`Self::holds_its_input`]).
    #[cfg(feature = "placed-reads")]
    fn hold_input(&self, right: ReadRight<'_>) -> Result<Option<HeldInput>, Self::Error> {
        let _ = right;
        Ok(None)
    }

    /// The link reads nothing of what it held ([`Self::hold_input`]) any more: its first `read`
    /// bytes are read, and the next hold begins behind them. Whether the stream holds more unread
    /// ([`Self::holds_unread`]), as it stood when it had them back.
    #[cfg(feature = "placed-reads")]
    fn let_go_input(&self, read: usize) -> bool {
        let _ = read;
        false
    }

    /// Where the read the stream last posted ([`Self::read_posted_by`]) stands. The provided answer
    /// is that none is, which a stream whose reads complete in the call answers always.
    fn posted_read(&self) -> PostedRead {
        PostedRead::None
    }

    /// Whether a write of this stream by its link may leave the rest of a record standing on the
    /// stack, posted from where its bytes lie in the link's ring and taken from there after the
    /// call returns, as a socket on a completion port does once its stack has no room
    /// (docs/size/win-budget/win-io-structure.md section 4.2): the link then writes the records of
    /// its ring through [`Self::write_posted`], keeps a record where it lies while a write of it
    /// stands, and ends one still standing ([`Self::end_posted_write`]) before it lets the record
    /// go. The provided answer is no; a build whose streams all answer so leaves out the
    /// `posted-writes` feature and compiles none of it, and such a build refuses a stream that says
    /// yes.
    const COMPLETES_FROM_BUFFER: bool = false;

    /// Write `bytes`, the rest of a record of the link's ring, as far as the stack takes them now,
    /// and leave what it has no room for standing, or take what the write standing completed with:
    /// `Ok(Some(n))` for `n` bytes taken, a write of `bytes[n..]` standing after it where the
    /// stack took fewer than all; `Ok(None)` while a write of `bytes` stands and none of them is
    /// taken yet. Asked only of a stream that completes from the buffer
    /// ([`Self::COMPLETES_FROM_BUFFER`]); the provided form is [`Self::write`].
    ///
    /// # Safety
    ///
    /// While a write stands the stack may read the bytes it stands for, until a later call answers
    /// what it completed with, [`Self::end_posted_write`] answers `true`, or the stream is dropped.
    /// Until then the caller hands the next call exactly those bytes, the same address and length,
    /// writes none of them, keeps them where they lie, writes nothing else to the stream, and lets
    /// them go only after one of the three; the stream's drop ends a write still standing before it
    /// returns.
    unsafe fn write_posted(&self, bytes: &[u8]) -> Result<Option<usize>, Self::Error> {
        self.write(bytes).map(Some)
    }

    /// End a write still standing ([`Self::write_posted`]), as the stream's drop does: cancel it
    /// and wait for it to complete. `true` once none stands, the bytes it stood for the caller's
    /// again; `false` where it did not complete in time, and they stay the stream's until its
    /// drop. The provided form has none standing.
    fn end_posted_write(&self) -> bool {
        true
    }

    /// Whether a connection begun without waiting ([`StreamDial::dial_started`]) has been made:
    /// `Ok(true)` once it carries bytes, `Ok(false)` while it is still being made, the failure once
    /// the other end or the stack refused it. Asked without waiting. Once made, the stream is read
    /// and written as a dialled one is and names its two ends as they are. A stream whose dial
    /// waited is made from the start.
    fn connected(&mut self) -> Result<bool, Self::Error> {
        Ok(true)
    }

    /// What a dial answers for `why`, the failure [`Self::connected`] answered. The provided form is
    /// the other end not taking the link, as a refused connection is; a secure channel tells a
    /// memory with no room and a policy that makes no session apart.
    fn open_refused(why: Self::Error) -> LinkOpenError {
        let _ = why;
        LinkOpenError::Refused
    }

    /// Wait up to `timeout_us` microseconds for what the stream being made waits for
    /// ([`Self::connected`] answered `Ok(false)`), and answer how many were spent. The provided form
    /// is a wait for room, as a stack reports the end of a connect.
    fn wait_opening(&self, timeout_us: u64) -> u64 {
        self.wait_writable(timeout_us).1
    }

    /// What a thread other than the link's waits on for the stream to be made or refused, while
    /// [`Self::connected`] answers `Ok(false)`: the wait of a session with nothing else to do ends
    /// as the network answers its dial. `None`, the provided form, for a stream whose stack gives
    /// no such wait, which is asked at the pace of a dial under way.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn opening_wait(&self) -> Option<LinkWait> {
        None
    }

    /// Whether [`Self::opening_wait`] may name a wait: a build whose streams never do leaves the
    /// gathering of such an entry out.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    const NAMES_OPENING: bool = false;

    /// End the stream's sending direction: the peer reads every byte written before, then the end
    /// of the stream (a TCP stream's FIN). The receiving direction stays open, so what the peer
    /// still sends is read rather than refused, and the connection ends whole when the stream is
    /// let go of. It may come beside a wait for room of another thread
    /// ([`Self::wait_writable`]), which it ends, and the write behind that wait fails.
    fn shutdown(&self);

    /// Whether every byte written before the stream's sending direction ended
    /// ([`Self::shutdown`]) has reached the peer as far as letting go of the stream is concerned.
    /// A stream whose protocol runs in its system's stack is sent on by that stack after it is let
    /// go of, so the provided answer is `true`; a stream whose protocol runs in the link itself (a
    /// QUIC connection) closes with whatever its peer has not acknowledged, and answers `false`
    /// until the peer has. Asked without waiting, after the shutdown alone.
    fn delivered(&self) -> bool {
        true
    }

    /// Whether the system's stack still holds bytes written before the stream's sending direction
    /// ended ([`Self::shutdown`]) that the peer's stack has not acknowledged. They reach the peer only
    /// while the connection stands: a stream let go of meanwhile
    /// ([`Self::CLOSE_WITH_UNREAD_RESETS`]) is reset by the peer's next send, which throws them away.
    /// With none held, the peer's program may still have some to read, and the peer's stack may throw
    /// those away at that reset, as Windows does: the link waits for the peer's end until the peer
    /// was quiet for long enough to send nothing more (`StreamFlow::set_lease`). The provided answer
    /// is `true`, a stack that cannot tell, whose link waits for the peer's end. Asked without
    /// waiting, after the shutdown alone.
    fn holds_sent(&self) -> bool {
        true
    }

    /// What the stack counts of the stream's peer ([`PeerCounts`]). What it acknowledged tells of a
    /// stream with no room whether its peer reads: a stack that filled takes nothing more
    /// until a part of what it holds went, however evenly the peer reads, so no write says it
    /// meanwhile; and what the stack holds rises with each short frame it still takes, so its size
    /// does not say it either. What came from it tells of a stream no one reads whether its peer
    /// still sends. The provided answer is `None`, a stack that cannot tell. Asked without waiting.
    ///
    /// [`PeerCounts`]: crate::session_drive::PeerCounts
    fn peer_counts(&self) -> Option<crate::session_drive::PeerCounts> {
        None
    }

    /// Whether the peer reads every byte it was sent though this end is let go of first and the peer
    /// sends on, so nothing of the peer's is waited for once the stack holds none
    /// ([`Self::holds_sent`]). The provided answer is `false`, a TCP's.
    #[cfg(feature = "unixsock-stream")]
    fn end_spares_unread(&self) -> bool {
        false
    }

    /// The zid of the key the peer proved when the stream was opened, for a stream that is a
    /// secure channel (decision D1); `None` for a plain connection, which proves nobody.
    fn peer_credential_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        None
    }

    /// The TCP connection the stream is, as its socket reads it: its own address's family and the
    /// MSS its stack answers for it, asked when the link over the stream takes its place under a
    /// session, which bounds the batch it advertises by it (`BoxedLinkDriver::tcp_connection`). A
    /// secure channel over a TCP connection answers its connection's, as upstream's TLS link reads
    /// the MSS of its TCP socket (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @
    /// `let mss = socket.mss().unwrap_or(mtu as u32) / 2;`). A stack whose sockets read no MSS
    /// answers [`TcpMss::Unread`](wz_session_core::session_init_params::TcpMss::Unread).
    /// `None`, the provided form, for a stream that is no TCP connection.
    fn tcp_connection(&self) -> Option<TcpConnection> {
        None
    }

    /// Hand `read` the common name of the certificate the peer presented, for a stream that is a
    /// secure channel whose peer presented one naming one
    /// (`wz_session_core::credential_identity::end_common_name`): asked once, when the link over
    /// the stream is made, for the subject the link reports. A stream whose peer's certificate
    /// does not read was refused before (`NAMES_PEERS_BY_CERTIFICATE`). The provided form, a
    /// plain connection's, names none.
    fn peer_common_name(&self, read: &mut dyn FnMut(&str)) {
        let _ = read;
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
    /// link over the stream waits in its own loop whatever it was asked. A stream that tells
    /// what it holds unread (a secure channel's records, the program's queue) does so in
    /// [`Self::holds_unread`].
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn input_wait(&self) -> Option<WaitOn> {
        None
    }

    /// Whether the stream holds input no read has taken yet, told without a wait and without a
    /// call of the system's: a secure channel's records the stream below delivered and its
    /// session did not open, or bytes it opened, which no wait on [`Self::input_wait`] finds; or
    /// what the program queued on a link of its own transport, which only the engine can tell the
    /// program of. The link's next read takes it without a wait, in a build that asks
    /// (`secure-stream`, which a crate that makes such a stream turns on, or `app-link`). The
    /// provided form holds none: a system's socket is asked by the wait.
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

    /// Whether what the calling thread writes waits for a step of the program's, which drives the
    /// stream's session on another thread and is called for the stream on that one alone: `None`,
    /// the provided form, for a stream any thread writes. `stepped` says that the stream is known
    /// to be one the program steps, so that it need not be looked up whether it is.
    #[cfg(feature = "app-link")]
    fn left_to_step(&self, stepped: bool) -> Option<bool> {
        let _ = stepped;
        None
    }

    /// How long, in milliseconds and rounded up, until the stream is to be read whatever comes in:
    /// a stream over a protocol with timers of its own (a QUIC connection's acknowledgement, loss
    /// and idle timers) runs them in its calls, so an owner that waits on its input
    /// (`Self::input_wait`) ends its wait by then. `None`, the provided form, for a stream that
    /// has no timer, which input alone wakes.
    #[cfg(wz_link_steps)]
    fn step_due_ms(&self) -> Option<u64> {
        None
    }

    /// Whether the stream ever names such a time: a stream that answers [`Self::step_due_ms`] with
    /// one says so here, or no wait of its owner's asks. The provided form is one with no timer.
    #[cfg(wz_link_steps)]
    fn keeps_timer(&self) -> bool {
        false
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
/// dial that sizes its socket lays over its link kind's, and what one that does not refuses, as the
/// one reading of the text read them (`crate::locator_text::link_config`). That reading refused a
/// value its row refuses as the text naming no link, so one met here is refused as a key no dial
/// applies.
#[cfg(feature = "stream-socket-buffers")]
pub fn endpoint_buffers(
    endpoint: &str,
) -> Result<wz_session_core::locator_grammar::StreamBuffers, LinkOpenError> {
    // An endpoint with no config states none: its text is not read again to say so.
    if wz_session_core::locator_grammar::endpoint_config(endpoint).is_empty() {
        return Ok(wz_session_core::locator_grammar::StreamBuffers::NONE);
    }
    crate::locator_text::link_config(endpoint)
        .map(|row| row.buffers)
        .map_err(|_| LinkOpenError::Unsupported)
}

/// [`LinkOpenError::Unsupported`] for `endpoint` where it states an option of its link's socket: a
/// buffer of its stream ([`endpoint_buffers`]), or where the socket is bound and how its packets are
/// marked ([`crate::socket_place`]). The answer of a stack, a dial or a listener that applies none,
/// so none opens a link and leaves a key the endpoint states unapplied; each key is one only a
/// build whose links read it is asked of (`stream-socket-buffers`, `link-socket-place`), as the
/// reader of any other refuses the text.
pub fn refuse_stated_options(endpoint: &str) -> Result<(), LinkOpenError> {
    // Each option is a key of the config: an endpoint with none states none, and is not read again.
    #[cfg(any(feature = "stream-socket-buffers", feature = "link-socket-place"))]
    if wz_session_core::locator_grammar::endpoint_config(endpoint).is_empty() {
        return Ok(());
    }
    #[cfg(feature = "stream-socket-buffers")]
    if endpoint_buffers(endpoint)? != wz_session_core::locator_grammar::StreamBuffers::NONE {
        return Err(LinkOpenError::Unsupported);
    }
    #[cfg(feature = "link-socket-place")]
    if crate::locator_text::place_words(endpoint).any() {
        return Err(LinkOpenError::Unsupported);
    }
    let _ = endpoint;
    Ok(())
}

/// `stream`, begun without waiting ([`StreamDial::dial_for`]), waited for in the call until it is
/// made, for at most `wait_ms` milliseconds; `u64::MAX` is no bound. One the other end has not
/// answered by then is given up and refused, as one it did not take is, so a host that drops the
/// dial holds the caller no longer than that, and not for the stack's own time to give up. For a
/// caller that needs its link made as the call returns; a session a program steps asks the stream
/// at its steps instead.
pub fn made_within<S: StreamSocket>(stream: S, wait_ms: u64) -> Result<S, LinkOpenError> {
    made_in_waits(stream, wait_ms.saturating_mul(1_000), u64::MAX)
}

/// [`made_within`], for at most `left_us` microseconds in waits of at most `each_us` each.
pub(crate) fn made_in_waits<S: StreamSocket>(
    mut stream: S,
    mut left_us: u64,
    each_us: u64,
) -> Result<S, LinkOpenError> {
    loop {
        match stream.connected() {
            Ok(true) => return Ok(stream),
            Ok(false) => {}
            Err(why) => return Err(S::open_refused(why)),
        }
        if left_us == 0 {
            stream.shutdown();
            return Err(
                LinkOpenError::Refused.told_by(|| LinkCause::new(LinkCauseKind::Timeout, 0))
            );
        }
        // A wait that tells no time still spends the bound, so it is over whatever the stack says.
        left_us = left_us.saturating_sub(stream.wait_opening(left_us.min(each_us)).max(1));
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

    /// Begin a dial of `to` as one address of `peer`, the endpoint the stack dials, without waiting
    /// for its connection, as [`Self::dial_started`] does: what the stack calls for every stream it
    /// dials. Whoever holds the stream asks it ([`StreamSocket::connected`]) and gives it up once
    /// its time is spent, or waits for it in the call ([`made_within`]). A stream that names no peer
    /// of its own (a plain connection) is the dial of the address; a secure channel checks the
    /// server by the host `peer` names, and takes the material of that endpoint. The provided form
    /// is the dial of the address: for a dial that sizes no socket, which refuses an endpoint that
    /// states one of its options ([`refuse_stated_options`]).
    fn dial_for(&self, to: SocketAddr, peer: DialPeer<'_>) -> Result<Self::Stream, LinkOpenError> {
        refuse_stated_options(peer.endpoint())?;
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
    /// calls for every port it listens on, as [`Self::dial_for`] is for a dial. `row` is the
    /// endpoint's among those the session listens on, `None` for a port no row of them holds: a
    /// secure dial finds the endpoint's own material by it, since two ports may be asked for at one
    /// address, port 0. A listener that applies no option to its socket refuses an endpoint that
    /// states one ([`refuse_stated_options`]).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn listen_for(
        &self,
        at: SocketAddr,
        endpoint: &str,
        row: Option<usize>,
    ) -> Result<Self::Listener, LinkOpenError> {
        let _ = row;
        refuse_stated_options(endpoint)?;
        self.listen(at)
    }
}

/// What an accept came to ([`StreamListen::accept`], and a port's): the connection itself, when one
/// was taken, is written into the place the caller handed the accept, so it is laid down once where
/// the link is made from and not moved out of an answer, as zenoh-pico's accept fills the socket it
/// is handed (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @
/// `sock_out->_fd = con_socket;`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    /// A connection, written into the place.
    Link,
    /// None waits, or the one that did gave up before it was taken: nothing to take.
    Nothing,
    /// The stack had no descriptor, socket, buffer or memory to give it: it stays queued or is
    /// closed, as the stack says, and a later call tries again.
    NoRoom,
    /// The listener is broken for good, which no later call mends.
    Gone,
}

impl Taken {
    /// What an accept whose link's making in its place came to `made` answers: [`Self::Link`]
    /// once the place is written, or the refusal of its making sorted as an accept's
    /// ([`Self::of`]).
    #[inline(always)]
    pub fn written(made: Result<(), LinkOpenError>) -> Self {
        match made {
            Ok(()) => Self::Link,
            Err(refused) => Self::of(refused),
        }
    }

    /// The refusal a caller that reads an accept as one value is answered ([`StreamListen::accepted`]):
    /// [`LinkOpenError::Exhausted`] for no room, [`LinkOpenError::Unsupported`] for a listener
    /// gone, and none for an accept that took a connection or found none.
    pub const fn refused(self) -> Option<LinkOpenError> {
        match self {
            Self::Link | Self::Nothing => None,
            Self::NoRoom => Some(LinkOpenError::Exhausted),
            Self::Gone => Some(LinkOpenError::Unsupported),
        }
    }

    /// What a refusal of a link's making answers an accept: no room for
    /// ([`LinkOpenError::Exhausted`], [`LinkOpenError::NoMemory`]), and gone for good otherwise.
    pub const fn of(refused: LinkOpenError) -> Self {
        match refused {
            LinkOpenError::Exhausted | LinkOpenError::NoMemory => Self::NoRoom,
            _ => Self::Gone,
        }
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

    /// Take the connection waiting on the listener without blocking, written into `into` when
    /// one is taken ([`Taken::Link`]); `into` is left as it was otherwise. [`Taken::Nothing`] when
    /// none waits (or when the one that did gave up before it was taken), [`Taken::NoRoom`] when
    /// the platform had no descriptor to give it, which leaves it queued for the next call, and
    /// [`Taken::Gone`] when the listener itself is broken.
    fn accept(&self, into: &mut Option<Self::Stream>) -> Taken;

    /// [`Self::accept`] read as one value, for a caller that holds no place of its own: the
    /// connection taken, `Ok(None)` when none waited, and the refusal otherwise
    /// ([`Taken::refused`]).
    fn accepted(&self) -> Result<Option<Self::Stream>, LinkOpenError> {
        let mut into = None;
        match self.accept(&mut into).refused() {
            None => Ok(into),
            Some(refused) => Err(refused),
        }
    }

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

    /// Whether a connection lies on the listener only while its wait (`Self::input_wait`)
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

    /// Whether the listener's wait (`Self::input_wait`) ends for room as well as for input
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

    fn accept(&self, into: &mut Option<Self::Stream>) -> Taken {
        (**self).accept(into)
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

    /// Whether a socket of the family may hold bytes its peer's stack has not taken
    /// ([`StreamSocket::holds_sent`]): a Unix-domain socket's write lies in its peer's queue once it
    /// returns, which the peer reads whatever becomes of this end.
    pub const fn holds_sent(self) -> bool {
        match self {
            #[cfg(feature = "unixsock-stream")]
            Self::UnixsockStream => false,
            #[cfg(feature = "vsock")]
            Self::Vsock => true,
        }
    }

    /// What a link of the family reports of itself to a connectivity plane: its kind, on no
    /// interface this engine names.
    #[cfg(any(feature = "alloc", feature = "link-interfaces"))]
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
    fn interfaces(self) -> Option<InterfaceNames> {
        match self {
            #[cfg(feature = "unixsock-stream")]
            Self::UnixsockStream => Some(InterfaceNames::NONE),
            #[cfg(feature = "vsock")]
            Self::Vsock => InterfaceNames::one(InterfaceBounds::BUILD, "vsock"),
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
    /// the build's pair of locators, a named one as a face's row holds it
    /// ([`LinkEnds::held_whole`]).
    pub fn fit(self) -> bool {
        match self {
            Self::Ip { proto, local, peer } => ends_fit(proto, || local, peer),
            #[cfg(feature = "unixpipe")]
            named @ Self::Unixpipe { .. } => named.link_ends().held_whole().is_ok(),
            #[cfg(any(feature = "unixsock-stream", feature = "vsock"))]
            named @ Self::Socket { .. } => named.link_ends().held_whole().is_ok(),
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
    /// this end's, `None` when it cannot say; for ends with none, what the family states. Held to
    /// the build's bounds, which a stack lowers to the runtime's (`StreamFlow::hold_interfaces_to`).
    #[cfg(feature = "link-interfaces")]
    fn interfaces(
        self,
        ask: impl FnOnce(IpAddr, &mut dyn FnMut(&str)) -> bool,
    ) -> Option<InterfaceNames> {
        match self {
            Self::Ip { local, .. } => {
                InterfaceNames::collect(InterfaceBounds::BUILD, |each| ask(local.ip(), each))
            }
            // Upstream's unixpipe link states no NIC
            // (`io/zenoh-links/zenoh-link-unixpipe/src/unix/unicast.rs` @ `vec![]`).
            #[cfg(feature = "unixpipe")]
            Self::Unixpipe { .. } => Some(InterfaceNames::NONE),
            #[cfg(any(feature = "unixsock-stream", feature = "vsock"))]
            Self::Socket { family, .. } => family.interfaces(),
            #[cfg(feature = "quic")]
            Self::Quic { local, .. } => {
                InterfaceNames::collect(InterfaceBounds::BUILD, |each| ask(local.ip(), each))
            }
            #[cfg(not(any(feature = "unixpipe", feature = "unixsock-stream", feature = "vsock")))]
            Self::Never(never, _) => match never {},
        }
    }

    /// The kind of a link over the stream, its subject's ([`Self::subject`]).
    #[cfg(any(feature = "alloc", feature = "link-interfaces"))]
    pub fn kind(self) -> wz_session_core::link::LinkKind {
        match self {
            Self::Ip { proto, .. } => proto.kind(),
            #[cfg(feature = "unixpipe")]
            Self::Unixpipe { .. } => wz_session_core::link::LinkKind::Unixpipe,
            #[cfg(any(feature = "unixsock-stream", feature = "vsock"))]
            Self::Socket { family, .. } => family.kind(),
            #[cfg(feature = "quic")]
            Self::Quic { datagrams, .. } => crate::session_drive::quic_kind(datagrams),
            #[cfg(not(any(feature = "unixpipe", feature = "unixsock-stream", feature = "vsock")))]
            Self::Never(never, _) => match never {},
        }
    }

    /// What a link over the stream reports of itself to a connectivity plane: its kind, which
    /// says whether it is streamed and how reliable.
    #[cfg(any(feature = "alloc", feature = "link-interfaces"))]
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
/// building its frames in `tx`; unsupported where the place holds no stream of its type.
pub fn link_over<S, P, C>(
    socket: S,
    rx: RxRegion<C>,
    tx: TxRegion<C>,
) -> Result<StreamFlow<P, C>, LinkOpenError>
where
    S: StreamSocket + 'static,
    P: PlacedSockets,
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
) -> Result<&mut StreamFlow<P, C>, LinkOpenError>
where
    S: StreamSocket + 'static,
    P: PlacedSockets,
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

    type Carried = Absent;

    fn lost_cause_of(error: &core::convert::Infallible) -> wz_session_core::link::LostCause {
        match *error {}
    }

    fn ends(&self) -> StreamEnds<'_> {
        match *self {}
    }

    fn write(&self, _bytes: &[u8]) -> Result<usize, Self::Error> {
        match *self {}
    }

    fn wait_readable(&self, _timeout_ms: c_int) {
        match *self {}
    }

    fn try_read_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<usize>, Self::Error> {
        match *self {}
    }

    fn shutdown(&self) {
        match *self {}
    }
}

/// The listener of a dial that never listens (`StreamDial::Listener`): no value of it exists,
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

    fn accept(&self, _: &mut Option<S>) -> Taken {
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
    /// A unit this end cannot read: the link ends by this end's refusal
    /// ([`LostCause::Unreadable`]), the peer still reading, and not as the peer's end.
    Refused,
}

/// A unit longer than the link's receive buffer, read through as a handshake message whose
/// extensions the session does not run are passed over as their bytes arrive
/// ([`HandshakeSieve`]): the framing's own bytes (a length, a WebSocket frame's heads, a serial
/// frame's stuffing and CRC) are taken out of the unit's as the framing reads them, and what
/// stays lies at the front of the buffer behind the framing's first head, so the buffer stays as
/// long as it is. Kept by the link between the receives that read the unit.
#[cfg(feature = "handshake-sieve")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Through {
    sieve: HandshakeSieve,
    /// The bytes of the unit that stay, behind [`Self::at`].
    kept: u16,
    /// Where the framing stands in the unit.
    unwrap: Unwrap,
}

/// Where a framing stands in a unit it reads through.
#[cfg(feature = "handshake-sieve")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unwrap {
    /// zenoh's framing: the unit's bytes follow its length as they are, and the sieve counts
    /// them.
    Length,
    #[cfg(feature = "ws")]
    Ws(crate::ws_link::WsThrough),
    #[cfg(feature = "serial")]
    Serial(FrameThrough),
}

/// The unit a link reads through, between the receives that read it. Whether there is one is asked
/// by a flag of its own: the state of one ([`Through`]) is many words, and a link whose session is
/// open asks at every receive and reads none.
#[cfg(feature = "handshake-sieve")]
struct ReadingThrough {
    on: Cell<bool>,
    unit: Cell<Option<Through>>,
    /// How many times the unit's state was read, which the tests count.
    #[cfg(test)]
    looked: Cell<usize>,
}

#[cfg(feature = "handshake-sieve")]
impl ReadingThrough {
    /// No unit read through.
    const fn none() -> Self {
        Self {
            on: Cell::new(false),
            unit: Cell::new(None),
            #[cfg(test)]
            looked: Cell::new(0),
        }
    }

    /// Whether the link reads a unit through.
    #[inline(always)]
    fn is_on(&self) -> bool {
        self.on.get()
    }

    /// The unit the link reads through.
    fn unit(&self) -> Option<Through> {
        #[cfg(test)]
        self.looked.set(self.looked.get() + 1);
        if self.on.get() {
            self.unit.get()
        } else {
            None
        }
    }

    /// The link reads `unit` through.
    fn keep(&self, unit: Through) {
        self.unit.set(Some(unit));
        self.on.set(true);
    }

    /// The unit was passed over, or refused.
    #[inline(always)]
    fn end(&self) {
        self.on.set(false);
    }
}

#[cfg(feature = "handshake-sieve")]
impl Through {
    /// Where the unit's bytes start, from the unit's start: behind its length, or its first
    /// frame's head.
    fn at(&self) -> usize {
        match &self.unwrap {
            Unwrap::Length => STREAM_BATCH_LENGTH_BYTES,
            #[cfg(feature = "ws")]
            Unwrap::Ws(ws) => ws.at(),
            #[cfg(feature = "serial")]
            Unwrap::Serial(_) => 0,
        }
    }

    /// Whether the framing read the unit to its end.
    fn ended(&self) -> bool {
        match &self.unwrap {
            Unwrap::Length => self.sieve.done(),
            #[cfg(feature = "ws")]
            Unwrap::Ws(ws) => ws.ended(),
            #[cfg(feature = "serial")]
            Unwrap::Serial(frame) => frame.ended(),
        }
    }

    /// The fewest bytes of the unit still to come, `tail` being those the framing read and has
    /// not yet taken: a read of these never passes the unit's end.
    fn owed(&self, tail: &[u8]) -> usize {
        match &self.unwrap {
            Unwrap::Length => {
                let _ = tail;
                self.sieve.unread()
            }
            #[cfg(feature = "ws")]
            Unwrap::Ws(ws) => ws.owed(tail),
            #[cfg(feature = "serial")]
            Unwrap::Serial(frame) => frame.rest(),
        }
    }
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
    /// ([`STREAM_BATCH_LENGTH_BYTES`]), an empty batch among them.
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

    /// The bytes a batch of `batch` bytes takes behind the headroom where it is sealed
    /// ([`Self::seal`]): the batch itself, which a head in front of it leaves where it lies, and
    /// for a serial line the frame its stuffing writes over the batch, which grows with it.
    fn sealed_room(&self, batch: usize) -> usize {
        match self {
            Self::LengthPrefix => batch,
            #[cfg(feature = "ws")]
            Self::Ws(_) => batch,
            #[cfg(feature = "serial")]
            Self::Serial(_) => crate::serial_link::SerialFraming::frame_room(batch),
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
    #[cfg(feature = "keeps-rest")]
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

    /// Where the unit `part` is the front of ends, from its start, as far as the part tells: the
    /// unit's end, or the end of the head that says how long it is while the head has not all
    /// arrived, so a read up to it never passes the unit's end. What zenoh's own framing and the
    /// lean transport's answered the part with says it (`need`, [`Front::Partial`]); a framing
    /// whose front asks only for one byte more reads the part. `None` once the unit is whole, and
    /// for bytes the framing reads as no unit, which the receive's front answers. A link that
    /// shares its receive buffer reads no further than that (`StreamFlow::room_end`).
    #[cfg(feature = "session-unicast-accept")]
    #[inline(always)]
    fn unit_end(&self, part: &[u8], need: usize) -> Option<usize> {
        #[cfg(any(feature = "ws", feature = "serial"))]
        let behind = |rest: usize| part.len().saturating_add(rest);
        #[cfg(not(any(feature = "ws", feature = "serial")))]
        let _ = part;
        match self {
            Self::LengthPrefix => Some(need),
            #[cfg(feature = "ws")]
            Self::Ws(_) => crate::ws_link::WsFraming::rest(part).map(behind),
            #[cfg(feature = "serial")]
            Self::Serial(_) => crate::serial_link::SerialFraming::rest(part).map(behind),
        }
    }

    /// Start reading through `unit`, the front of what the buffer holds, a unit longer than a
    /// receive buffer of `rx_len` bytes, as a handshake message ([`Through`]): the sieve the
    /// message's bytes are handed to, and where the framing stands in the unit. Every unit of a
    /// framing is read through but one that says it is no batch (a WebSocket message that
    /// starts with no Binary frame).
    #[cfg(feature = "handshake-sieve")]
    fn through(&self, unit: &[u8], rx_len: usize) -> Option<Through> {
        let (unwrap, sieve) = match self {
            Self::LengthPrefix => {
                let prefix = unit.first_chunk::<STREAM_BATCH_LENGTH_BYTES>()?;
                let sieve = HandshakeSieve::new(
                    usize::from(u16::from_le_bytes(*prefix)),
                    rx_len.saturating_sub(STREAM_BATCH_LENGTH_BYTES),
                );
                (Unwrap::Length, sieve)
            }
            #[cfg(feature = "ws")]
            Self::Ws(ws) => {
                let (through, sieve) = ws.through(unit, rx_len)?;
                (Unwrap::Ws(through), sieve)
            }
            // The frame's bytes leave one byte of the buffer free, for the stream to be read on.
            #[cfg(feature = "serial")]
            Self::Serial(_) => (
                Unwrap::Serial(FrameThrough::new()),
                HandshakeSieve::new(0, rx_len.saturating_sub(1)),
            ),
        };
        Some(Through {
            sieve,
            kept: 0,
            unwrap,
        })
    }

    /// Read the bytes of the unit `through` reads, `region[from..held]`, into the unit's own
    /// bytes, written from `region[from]` on (the framing's own bytes taken out of them),
    /// telling its sieve each part's length as the framing reads it: where the unit's bytes then
    /// end, and where the bytes the framing has not read yet start. `Err` with what the receive
    /// answers a unit the framing cannot read.
    #[cfg(feature = "handshake-sieve")]
    fn unwrap(
        &self,
        through: &mut Through,
        region: &mut [u8],
        held: usize,
        from: usize,
    ) -> Result<(usize, usize), Front> {
        match (&mut through.unwrap, self) {
            (Unwrap::Length, _) => {
                let _ = (region, from);
                Ok((held, held))
            }
            #[cfg(feature = "ws")]
            (Unwrap::Ws(ws_through), Self::Ws(ws)) => {
                ws.unwrap(ws_through, &mut through.sieve, region, held, from)
            }
            #[cfg(feature = "serial")]
            (Unwrap::Serial(frame), _) => {
                let region = region.get_mut(..held).unwrap_or_default();
                let (mut out, mut raw) = (from, from);
                loop {
                    match frame.read(region, &mut out, &mut raw) {
                        Ok(Some(len)) => {
                            through
                                .sieve
                                .extend(len)
                                .map_err(|_| self.unreadable(raw))?;
                        }
                        Ok(None) => break Ok((out, raw)),
                        Err(_) => break Err(self.unreadable(raw)),
                    }
                }
            }
            #[cfg(feature = "ws")]
            (Unwrap::Ws(_), _) => Err(self.unreadable(held)),
        }
    }

    /// What a receive answers a unit it cannot read through, of which the framing read `read`
    /// bytes: the end of the link by this end's refusal, and on a serial line, where the line and
    /// not the peer decides what a frame holds, those bytes passed over, the reading finding the
    /// next frame past the next end marker as it finds one past a frame the line damaged.
    fn unreadable(&self, read: usize) -> Front {
        #[cfg(feature = "serial")]
        if let Self::Serial(_) = self {
            return Front::Skip(read.max(1));
        }
        let _ = read;
        Front::Refused
    }

    /// The first byte of the batch that lies at `body` of `unit`, whose front was read without
    /// consuming it ([`Self::front`]): `None` past the unit's end.
    fn header(&self, unit: &[u8], body: usize) -> Option<u8> {
        match self {
            // A client's frames lie masked until a front consumes them.
            #[cfg(feature = "ws")]
            Self::Ws(_) => crate::ws_link::WsFraming::header(unit, body),
            _ => unit.get(body).copied(),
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

    /// The kind of such a link, its subject's ([`Self::subject`]).
    #[cfg(all(feature = "alloc", not(feature = "link-interfaces")))]
    fn kind(&self, ends: Option<StreamEnds<'_>>) -> Option<wz_session_core::link::LinkKind> {
        match self {
            Self::LengthPrefix => ends.map(StreamEnds::kind),
            #[cfg(feature = "ws")]
            Self::Ws(_) => ends.map(|_| wz_session_core::link::LinkKind::Ws),
            #[cfg(feature = "serial")]
            Self::Serial(_) => Some(wz_session_core::link::LinkKind::Serial),
        }
    }

    /// What such a link reports of itself ([`StreamEnds::subject`]).
    #[cfg(any(feature = "alloc", feature = "link-interfaces"))]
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
            Self::Serial(serial) => serial.interfaces(),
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
    #[cfg(feature = "keeps-rest")]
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
    #[cfg(feature = "keeps-rest")]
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
    #[cfg(feature = "keeps-rest")]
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

/// How a link's units lie, read off what the link is ([`FlowKind`]): its stream's framing, or a
/// datagram socket's, whose unit is a datagram whole with no head of the link's own. Each question
/// is the framing's of a stream, answered here for a datagram, so the link asks one value whatever
/// it is over.
#[derive(Clone, Copy)]
enum Framing<'a> {
    /// A stream's or a serial line's.
    Stream(&'a StreamFraming),
    /// A datagram socket's.
    Datagram,
}

impl Framing<'_> {
    /// [`StreamFraming::frame_bound`]; a datagram is the batch whole.
    fn frame_bound(self, batch: usize) -> Option<usize> {
        match self {
            Self::Stream(framing) => framing.frame_bound(batch),
            Self::Datagram => Some(batch),
        }
    }

    /// [`StreamFraming::sealed_room`].
    fn sealed_room(self, batch: usize) -> usize {
        match self {
            Self::Stream(framing) => framing.sealed_room(batch),
            Self::Datagram => batch,
        }
    }

    /// [`StreamFraming::headroom`]; the socket writes a datagram's own headers.
    fn headroom(self) -> usize {
        match self {
            Self::Stream(framing) => framing.headroom(),
            Self::Datagram => 0,
        }
    }

    /// [`StreamFraming::length_prefixed`]; a datagram has no length of the link's own.
    fn length_prefixed(self) -> bool {
        match self {
            Self::Stream(framing) => framing.length_prefixed(),
            Self::Datagram => false,
        }
    }

    /// [`StreamFraming::header`]; a datagram's batch lies as it was sent.
    fn header(self, unit: &[u8], body: usize) -> Option<u8> {
        match self {
            Self::Stream(framing) => framing.header(unit, body),
            Self::Datagram => unit.get(body).copied(),
        }
    }

    /// [`StreamFraming::opening`]; a datagram link awaits no answer.
    #[cfg(feature = "keeps-rest")]
    #[inline(always)]
    fn opening(self) -> bool {
        match self {
            Self::Stream(framing) => framing.opening(),
            Self::Datagram => false,
        }
    }

    /// [`StreamFraming::open`].
    #[cfg(feature = "ws")]
    fn open(self, held: &[u8]) -> Option<Result<usize, ()>> {
        match self {
            Self::Stream(framing) => framing.open(held),
            Self::Datagram => None,
        }
    }

    /// [`StreamFraming::front`]. A datagram is read only into a buffer that holds nothing of its
    /// own, so what is held is one datagram whole; an empty one is passed over by the read.
    fn front(self, held: &mut [u8], capacity: usize, consume: bool) -> Front {
        match self {
            Self::Stream(framing) => framing.front(held, capacity, consume),
            Self::Datagram => match held.len() {
                0 => Front::Partial { need: 1 },
                len => Front::Batch {
                    at: 0,
                    len,
                    used: len,
                },
            },
        }
    }

    /// [`StreamFraming::unit_end`]; a datagram is whole or not read.
    #[cfg(feature = "session-unicast-accept")]
    #[inline(always)]
    fn unit_end(self, part: &[u8], need: usize) -> Option<usize> {
        match self {
            Self::Stream(framing) => framing.unit_end(part, need),
            Self::Datagram => None,
        }
    }

    /// [`StreamFraming::through`]. A datagram longer than the buffer was cut by the socket, and
    /// is refused whole.
    #[cfg(feature = "handshake-sieve")]
    fn through(self, unit: &[u8], rx_len: usize) -> Option<Through> {
        match self {
            Self::Stream(framing) => framing.through(unit, rx_len),
            Self::Datagram => None,
        }
    }

    /// [`StreamFraming::unwrap`], asked only of a unit [`Self::through`] began, which no
    /// datagram is.
    #[cfg(feature = "handshake-sieve")]
    fn unwrap(
        self,
        through: &mut Through,
        region: &mut [u8],
        held: usize,
        from: usize,
    ) -> Result<(usize, usize), Front> {
        match self {
            Self::Stream(framing) => framing.unwrap(through, region, held, from),
            Self::Datagram => Err(Front::Refused),
        }
    }

    /// [`StreamFraming::unreadable`].
    fn unreadable(self, read: usize) -> Front {
        match self {
            Self::Stream(framing) => framing.unreadable(read),
            Self::Datagram => Front::Refused,
        }
    }

    /// [`StreamFraming::passed`].
    fn passed(self) {
        if let Self::Stream(framing) = self {
            framing.passed();
        }
    }

    /// [`StreamFraming::seal`]; a datagram is sent as it lies.
    fn seal(self, slot: &mut [u8], start: usize, end: usize) -> Option<(usize, usize)> {
        match self {
            Self::Stream(framing) => framing.seal(slot, start, end),
            Self::Datagram => (end <= slot.len() && start <= end).then_some((start, end)),
        }
    }

    /// [`StreamFraming::mtu`]; a frame is one datagram, held to UDP's link MTU as zenoh-pico's
    /// is.
    fn mtu(self, slot_len: usize) -> usize {
        match self {
            Self::Stream(framing) => framing.mtu(slot_len),
            Self::Datagram => slot_len.min(UDP_LINK_MTU),
        }
    }

    /// [`StreamFraming::rx_capacity`].
    fn rx_capacity(self, rx_len: usize) -> usize {
        match self {
            Self::Stream(framing) => framing.rx_capacity(rx_len),
            Self::Datagram => rx_len,
        }
    }

    /// [`StreamFraming::owes_control`]; a datagram socket has no unit of its own.
    #[cfg(feature = "keeps-rest")]
    fn owes_control(self) -> bool {
        match self {
            Self::Stream(framing) => framing.owes_control(),
            Self::Datagram => false,
        }
    }

    /// [`StreamFraming::control_begun`].
    #[cfg(feature = "keeps-rest")]
    fn control_begun(self) -> bool {
        match self {
            Self::Stream(framing) => framing.control_begun(),
            Self::Datagram => false,
        }
    }

    /// [`StreamFraming::write_control`].
    #[cfg(feature = "keeps-rest")]
    fn write_control(
        self,
        write: &mut dyn FnMut(&[u8]) -> Result<usize, SocketFault>,
    ) -> Result<bool, SocketFault> {
        match self {
            Self::Stream(framing) => framing.write_control(write),
            Self::Datagram => Ok(true),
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

/// The most a link's close waits for its peer from its first turn, in microseconds
/// (`StreamFlow::close_turn`).
const CLOSE_LINGER_US: u64 = wz_session_core::caps::LINK_CLOSE_LINGER_US as u64;

/// Where the clock of a peer's reader begins among the times its link's close last heard the peer at,
/// in microseconds (`StreamState::quiet_from_us`): half of what they reach, so a silence that began
/// before the close is a time as well.
const CLOSE_BEGINS_AT: u64 = 1 << 31;

/// Tell the library's log what a close that gave up on its link's peer left: `unwritten` of what the link
/// was handed, and `unacknowledged` of what its stream took, the close's limit being `limit_us`. In a
/// build whose links count what they lose (`link-loss-count`) the link's owner says it instead, once for
/// all its links and by the number of the messages.
#[cfg(not(feature = "link-loss-count"))]
fn tell_close_left(unwritten: Unwritten, unacknowledged: Unacknowledged, limit_us: u64) {
    let left = wz_session_core::link::CloseLeft {
        never_left: unwritten.frames as u64,
        of: "frames",
        bytes: unwritten.bytes as u64,
        unacknowledged,
        limit_us,
    };
    if !left.is_none() {
        wz_session_core::diag_warn!(target: wz_session_core::diag::LINK_TARGET, "{left}");
    }
}

/// Whether the build ends links side by side, by turns that may leave one's close owing to whoever
/// closes it next (`crate::faces::FacePlaces::closes_side_by_side`). A build without closes each
/// link whole, in one call.
const DRAINS_BESIDE: bool = cfg!(any(test, feature = "listen", feature = "group"));

/// The most reads of what its peer still sends one turn of a link's close makes
/// (`StreamFlow::read_peer`): 4 KiB of the scratch's reads.
const CLOSE_READS_PER_TURN: usize = 256;

/// The scratch of the stack what its peer still sends is read into at a link's close, and let go
/// of (`StreamFlow::read_peer`). Small, as each turn clears it and keeps it on its frame;
/// the turn's bound is in its reads (`CLOSE_READS_PER_TURN`).
const CLOSE_SCRATCH_BYTES: usize = 16;

/// What the reads one turn of a link's close makes of its peer came to (`StreamFlow::read_peer`,
/// `StreamFlow::read_answer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PeerRead {
    /// The peer's end of the stream was read, or its answer to the close's question, or the stream
    /// failed.
    Ended,
    /// Nothing had arrived.
    Quiet,
    /// The peer had sent, and all that arrived was read.
    Spoke,
    /// The turn's reads ran out (`CLOSE_READS_PER_TURN`).
    More,
}

/// Whether a frame of `len` bytes at `priority` is the session's Close, which alone is as long as
/// one ([`is_close_len`]) at `Priority::Control` (`StreamFlow::tx_last`).
const fn is_close(priority: Priority, len: usize) -> bool {
    matches!(priority, Priority::Control) && is_close_len(len)
}

/// Whether a link's last write of `len` bytes is what its session asks its peer ahead of the Close
/// (`StreamFlow::tx_last`): never, in a build that asks nothing.
const fn is_question(len: usize) -> bool {
    CLOSE_MOST < len && CloseQuestion::takes(len)
}

/// The word a link keeps its Close in (`StreamState::kept_close`): of 32 bits where the link may
/// compress, which has a bit past the Close's bytes for the header of its batch.
#[cfg(all(feature = "close-tells-peers", not(feature = "transport-compression")))]
type CloseWord = u16;
#[cfg(all(feature = "close-tells-peers", feature = "transport-compression"))]
type CloseWord = u32;

/// What a link keeps of its close beside the Close it may keep, each a bit no Close's header has
/// (`StreamState::kept_close`).
#[cfg(feature = "close-tells-peers")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
enum CloseMark {
    /// The question ahead of the Close found no room and waits for it as the Close does: its bytes
    /// are its session's to make again (`StreamFlow::write_kept_close`).
    Question = 0x8000,
    /// The close's reader scans what the peer sends for the answer (`StreamFlow::read_answer`).
    Scans = 0x1000,
    /// The session asked through the link, whether the question left or waits for room
    /// (`StreamFlow::tx_last`): the close's reader reads for the answer.
    Asked = 0x0800,
}

#[cfg(feature = "close-tells-peers")]
impl CloseMark {
    /// The marks that stay once made: of the question asked, and of the close's reader.
    const STAY: CloseWord = Self::Asked as CloseWord | Self::Scans as CloseWord;
    /// Every mark.
    const ALL: CloseWord = Self::STAY | Self::Question as CloseWord;
    /// Past the Close's two bytes: it goes behind its batch's header.
    #[cfg(feature = "transport-compression")]
    const WRAPPED: CloseWord = 1 << 16;
}

#[cfg(feature = "close-tells-peers")]
const _: () = {
    use wz_session_core::wire_const::{FLAG_T_CLOSE_S, T_MID_CLOSE};
    let header = ((T_MID_CLOSE | FLAG_T_CLOSE_S) as CloseWord) << 8;
    assert!(header & CloseMark::ALL == 0);
};

/// Whether a frame is written whole in the call that sends it (`in_call`), so one its stream took
/// no byte of is let go there; of one it took in part a rest is left for the link's next write.
const WRITES_IN_CALL: bool = cfg!(not(feature = "keeps-rest"));

/// What a write of what a link owes its stream came to (`StreamFlow::write_owed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Wrote {
    /// Nothing is left to write now, or the link has ended, which drops what was published.
    done: bool,
    /// The stream took bytes of it; where each frame is written in its call and nothing is left,
    /// every frame of it whole.
    took: bool,
}

/// The mark a frame sent at `priority` is published with, which a stream that carries each
/// priority apart writes it by ([`StreamSocket::write_lane`]).
#[cfg(feature = "quic")]
fn lane_mark(priority: Priority) -> u8 {
    priority.wire_byte()
}

/// No stream of this build carries priorities apart: every frame is published alike.
#[cfg(not(feature = "quic"))]
fn lane_mark(_priority: Priority) -> u8 {
    0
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
/// as the flow of its link ([`LinkBody::Flow`](crate::link_body::LinkBody::Flow)), whether its
/// socket is a stream's or a datagram socket's (`FlowKind`).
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
/// stream of the links that compose it, so one body of the link serves them all. The place also
/// says which flows it carries, and the link lays out the state of those alone (`FlowKind`).
pub struct StreamFlow<P: PlacedSockets, C: CellFlag = Cell<bool>> {
    /// Dropped before the receive buffer (`rx`) and the ring (`tx`): a read the stream posted into
    /// the buffer ([`StreamSocket::read_posted_by`]), and a write it left standing on a record of the
    /// ring ([`StreamSocket::write_posted`]), end in the stream's drop, before their bytes go.
    /// Held as a socket of either flow, and read as the one its kind says it is
    /// ([`Self::stream_socket`], `Self::datagram_socket`).
    socket: ErasedSocket<P, C, AnySide>,
    /// What the link's receive keeps ([`RxHalf`]).
    rx: RxHalf<C>,
    /// What the link's sends keep ([`TxHalf`]).
    tx: TxHalf<C>,
    /// The failure the socket reported first, kept for the deploy to report. Once it holds one,
    /// the link writes nothing more (`Self::unwritable`), while its receive reads what the stream
    /// still holds, and ends the link once it holds nothing more (`Self::receive`).
    /// A datagram socket's failure is kept here only where it ends the link, a receive that says so
    /// or a send after which the socket sends no more, and its link's loss is read from it
    /// (`Self::lost`).
    /// Beside it what the link's sends found of its stream's room, where a send writes its frame
    /// whole (`tx_half::RoomFound`).
    error: FlowError,
    /// What the link keeps of the flow it is: a stream's framing, end and close, or a datagram
    /// socket's peer.
    kind: FlowKind<P, C>,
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

use stream_state::StreamState;

#[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
impl<P: PlacedSockets, C: CellFlag> StreamFlow<P, C> {
    /// The size of a link that holds each of its parts once and one flow's state: what
    /// `size_of` must answer, each part read by its type so that a field added is not counted.
    pub(crate) fn parts_size() -> usize {
        use core::mem::{align_of, size_of};
        let carried = |is: bool, size: usize| if is { size } else { 0 };
        let larger = carried(P::Streams::IS, size_of::<StreamState<C>>())
            .max(carried(P::Datagrams::IS, size_of::<DatagramPeer>()));
        // A place of both flows says which the link is, in a tag where the larger leaves no room.
        let both = P::Streams::IS && P::Datagrams::IS;
        let state = size_of::<FlowKind<P, C>>();
        let tag = carried(both, align_of::<FlowKind<P, C>>());
        assert!(
            (larger..=larger + tag).contains(&state),
            "{state} for a flow of {larger}"
        );
        let parts: &[usize] = &[
            size_of::<ErasedSocket<P, C, AnySide>>(),
            size_of::<RxHalf<C>>(),
            size_of::<TxHalf<C>>(),
            size_of::<FlowError>(),
            state,
            #[cfg(feature = "transport-lowlatency")]
            size_of::<C>(),
            #[cfg(feature = "link-interfaces")]
            size_of::<Option<wz_session_core::link::LinkSubject>>(),
        ];
        let held = parts.iter().sum::<usize>();
        held.next_multiple_of(align_of::<Self>())
    }
}

/// The most bytes of a Close as a link writes it: behind the header of its batch where the link
/// compresses, which is no shorter for being compressed.
#[cfg(feature = "transport-compression")]
const CLOSE_MOST: usize = CLOSE_BYTES + BATCH_HEADER_BYTES;
#[cfg(not(feature = "transport-compression"))]
const CLOSE_MOST: usize = CLOSE_BYTES;

/// Whether a frame of `len` bytes is as long as a Close: the bare message, or its batch on a link
/// that compresses.
#[inline(always)]
const fn is_close_len(len: usize) -> bool {
    matches!(len, CLOSE_BYTES..=CLOSE_MOST)
}

/// What a link over a stream or a serial line keeps beside what every link keeps
/// (`FlowKind::Stream`), apart in a module of its own so that what its close keeps is reached
/// only under a hold of the link's send half (`TxHold`), as the ring is.
mod stream_state {
    #[cfg(feature = "handshake-sieve")]
    use super::ReadingThrough;
    #[cfg(feature = "close-tells-peers")]
    use super::{CloseMark, CloseWord, CLOSE_MOST};
    use super::{Lost, StreamFraming, TxHold, CLOSE_BEGINS_AT, CLOSE_UNTIMED};
    #[cfg(feature = "link-loss-count")]
    use super::{CLOSE_ENDED, CLOSE_ENDED_UNACKNOWLEDGED};
    #[cfg(all(feature = "close-tells-peers", not(feature = "transport-compression")))]
    use crate::atomic::AtomicU16 as KeptClose;
    #[cfg(all(feature = "close-tells-peers", feature = "transport-compression"))]
    use crate::atomic::AtomicU32 as KeptClose;
    use crate::atomic::{AtomicU32, Ordering};
    use wz_session_core::byte_cells::CellFlag;
    #[cfg(feature = "link-loss-count")]
    use wz_session_core::link::Unacknowledged;
    use wz_session_core::runtime_cell::WordCell;

    /// How its batches lie, why it ended, the handshake message it reads through and its close. A
    /// link over a datagram socket keeps none of it, and a place that holds no stream lays none of
    /// it out. One struct, so that its flags lie in the room its words leave.
    pub(in crate::stream_link) struct StreamState<C: CellFlag> {
        /// How batches lie on the stream.
        pub(in crate::stream_link) framing: StreamFraming,
        /// Why the link is gone, once it is: written by a receive that reads the stream's end or
        /// fails a read, and by the link's own close, and read by a receive and a send, which may
        /// be two threads.
        pub(in crate::stream_link) lost: Lost,
        /// The handshake message the link reads through while its unit is longer than the buffer
        /// (`Through`), between the receives that read it, until it is passed over; none for any
        /// other unit.
        #[cfg(feature = "handshake-sieve")]
        pub(in crate::stream_link) through: ReadingThrough,
        /// Whether a handshake message longer than the buffer is read through or ends the link
        /// (`StreamFlow::read_handshakes_through`).
        #[cfg(feature = "handshake-sieve")]
        pub(in crate::stream_link) reads_through: bool,
        /// How long the link waits with the stream taking none of what it writes, in microseconds
        /// ([`Self::keep_waits`]): told by the session once it is established, and zero before,
        /// when no queue of the session's stands to drain; [`Self::WAITS_NO_MORE`] once it waits no
        /// more. Told once, before any close reads it, so no order is asked of it.
        close_wait_us: C::Word,
        /// Whether the link's close has begun: its framing told, so its own closing unit is
        /// written once. Read and written under a hold.
        closing: C,
        /// When the close gives up on the stream, on its closer's clock: `CLOSE_UNTIMED` while
        /// its wait starts at the next turn, `CLOSE_ENDED` once the stream's sending half has
        /// ended. Read and written under a hold.
        close_due_us: C::Word,
        /// Whether the close has ended the stream's sending direction, so it is ended once
        /// however many turns wait for its delivery. Read and written under a hold.
        shut: C,
        /// How long the link's close listens to a peer whose stack has every byte
        /// ([`Self::keep_quiet`]), in microseconds, in the high half, and when it last heard of it
        /// in the low, on the clock of the peer's reader begun at `CLOSE_BEGINS_AT`, naught before
        /// the first turn that reads it. Told once, before any close reads it, and written under a
        /// hold after.
        quiet: C::Word,
        /// What the stack counted of the peer when the link's close last asked ([`Self::counted`]),
        /// read and written under a hold, from the first time the close hears of the peer on (the low
        /// half of [`Self::quiet`]). Before it, when the session's look first found the stream taking
        /// nothing of what it is owed ([`Self::nothing_taken_ms`]): a session looks at no link told
        /// its end, and the close hears its peer anew at its first count whatever the word held
        /// ([`Self::quiet_from_us`]), so neither reads what the other wrote. Behind a close that ended,
        /// which counts its peer no more, what the peer's host had not acknowledged
        /// ([`Self::end_unacknowledged`]).
        counted: AtomicU32,
        /// The Close the link keeps for its ring of one record until the frame in it is written
        /// ([`Self::keep_close`]), its header first: none at zero, which no Close's header is. In
        /// the bits no Close's header has, what the link keeps of the question ahead of it
        /// ([`CloseMark`]). Written under a hold.
        #[cfg(feature = "close-tells-peers")]
        kept_close: KeptClose,
    }

    impl<C: CellFlag> StreamState<C> {
        /// Whether a thread beside a sender's may tell the link its peer is gone while that sender
        /// waits, or just before: only where the link's cells are shared. Elsewhere the step that
        /// tells it drops the link before it returns, so no send follows on it. A test's link is
        /// told inside the wait, or alone, instead.
        pub(in crate::stream_link) const TOLD_BESIDE: bool =
            <C::Count as wz_session_core::byte_cells::CountCell>::ATOMIC || cfg!(test);

        /// The wait a link keeps once it waits for its stream no more ([`Self::wait_no_more`]): its
        /// peer is gone, or its close was told to wait for nothing.
        const WAITS_NO_MORE: u64 = u64::MAX;

        /// The least word that stands for no wait, the one kept for a wait of nothing a session told
        /// its link, whose peer may be there: apart from [`Self::WAITS_NO_MORE`] where a send asks
        /// which it is.
        const NO_WAIT: u64 = Self::WAITS_NO_MORE - Self::TOLD_BESIDE as u64;

        /// The bit of [`Self::quiet`]'s high half that stands beside the lease for a close that listens
        /// for nothing once its peer's stack has every byte ([`Self::listen_no_more`]).
        const LISTENS_NO_MORE: u64 = 1 << 31;

        /// The longest wait a link that writes a frame whole in its send keeps, in microseconds: its
        /// two waits lie in one word, its close's in the high half and a write's in the low, and
        /// stay apart from the words that stand for none.
        #[cfg(not(feature = "keeps-rest"))]
        const MOST_WAIT_US: u64 = u32::MAX as u64 - 1;

        /// The state of a link whose batches lie as `framing` says, standing, read through
        /// nothing, and with no close begun or told its wait.
        pub(in crate::stream_link) fn new(framing: StreamFraming) -> Self {
            Self {
                framing,
                lost: Lost::standing(),
                #[cfg(feature = "handshake-sieve")]
                through: ReadingThrough::none(),
                #[cfg(feature = "handshake-sieve")]
                reads_through: true,
                close_wait_us: WordCell::new(0),
                closing: C::new(false),
                close_due_us: WordCell::new(CLOSE_UNTIMED),
                shut: C::new(false),
                quiet: WordCell::new(0),
                counted: AtomicU32::new(0),
                #[cfg(feature = "close-tells-peers")]
                kept_close: KeptClose::new(0),
            }
        }

        /// Keep the waits `pipeline` names for the stream: the close's, and where a frame is
        /// written whole in the call that sends it (`super::in_call`), that write's beside it.
        pub(in crate::stream_link) fn keep_waits(
            &self,
            pipeline: &wz_session_core::link::TxPipeline,
        ) {
            #[cfg(feature = "keeps-rest")]
            let wait_us = pipeline.close_wait_us;
            #[cfg(not(feature = "keeps-rest"))]
            let wait_us = match (pipeline.close_wait_us.min(Self::MOST_WAIT_US) << 32)
                | pipeline.write_wait_us.min(Self::MOST_WAIT_US)
            {
                0 => Self::NO_WAIT,
                waits => waits,
            };
            self.store_wait(wait_us);
        }

        /// Keep how long the link's close listens to a peer whose stack has every byte: the whole
        /// lease `lease_ms` it said, whichever end dialled. The lease is all a peer says of its silence:
        /// how often it speaks in one is its own setting, and one that paces its KeepAlives by a tick
        /// (`KeepAlivePace::Tick`) sends none at the end of a tick it spoke in, so it is silent for up
        /// to two of them.
        pub(in crate::stream_link) fn keep_quiet(&self, lease_ms: u64) {
            let quiet_us = lease_ms.saturating_mul(1_000);
            self.quiet.store(
                quiet_us.min(Self::LISTENS_NO_MORE - 1) << 32,
                core::sync::atomic::Ordering::Relaxed,
            );
        }

        /// The link's close, under `_tx`, listens for nothing of its peer once that peer's stack has
        /// every byte. The lease stays told ([`Self::keep_quiet`]): until then the peer is waited for
        /// as any other.
        #[cfg(feature = "alloc")]
        pub(in crate::stream_link) fn listen_no_more(&self, _tx: &TxHold<'_, C>) {
            let quiet = self.quiet.load(core::sync::atomic::Ordering::Relaxed);
            self.quiet.store(
                quiet | Self::LISTENS_NO_MORE << 32,
                core::sync::atomic::Ordering::Relaxed,
            );
        }

        /// Whether the link was told so ([`Self::listen_no_more`]).
        #[cfg(feature = "alloc")]
        pub(in crate::stream_link) fn listens_no_more(&self) -> bool {
            let quiet = self.quiet.load(core::sync::atomic::Ordering::Relaxed);
            (quiet >> 32) & Self::LISTENS_NO_MORE != 0
        }

        /// When a peer that says nothing from `now_us` on, the clock of its reader, was quiet for
        /// long enough ([`Self::keep_quiet`]), under `_tx`; `spoke` where the link heard of it now.
        /// A reader whose clock reads less than the one before it hears the peer anew.
        pub(in crate::stream_link) fn quiet_from_us(
            &self,
            _tx: &TxHold<'_, C>,
            now_us: u64,
            spoke: bool,
        ) -> u64 {
            let word = self.quiet.load(core::sync::atomic::Ordering::Relaxed);
            let quiet_us = (word >> 32) & !Self::LISTENS_NO_MORE;
            let heard = word & u64::from(u32::MAX);
            let now = now_us.saturating_add(CLOSE_BEGINS_AT);
            let heard = if spoke || heard == 0 || heard > now {
                self.keep_heard(now)
            } else {
                heard
            };
            // Of a peer that said no lease no silence tells anything.
            if quiet_us == 0 {
                return u64::MAX;
            }
            // The sum does not wrap: each half is half a word.
            heard.wrapping_add(quiet_us).saturating_sub(CLOSE_BEGINS_AT)
        }

        /// The link last heard of its peer at `heard`, which begins at `CLOSE_BEGINS_AT`: as kept.
        fn keep_heard(&self, heard: u64) -> u64 {
            let heard = heard.clamp(1, u64::from(u32::MAX));
            let quiet = self.quiet.load(core::sync::atomic::Ordering::Relaxed);
            self.quiet.store(
                (quiet & !u64::from(u32::MAX)) | heard,
                core::sync::atomic::Ordering::Relaxed,
            );
            heard
        }

        /// The peer was silent for `silent_us` as the close begins, under `_tx`: its silence counts
        /// from there ([`Self::quiet_from_us`]).
        #[cfg(feature = "keeps-rest")]
        pub(in crate::stream_link) fn silent_for(&self, _tx: &TxHold<'_, C>, silent_us: u64) {
            self.keep_heard(CLOSE_BEGINS_AT.saturating_sub(silent_us));
        }

        /// How long, in milliseconds up to `now_ms`, the stream took nothing of what it was owed at
        /// each of the session's looks, `untaken` being this one: naught at the first that finds it
        /// so, and at one that does not, which forgets those before it. The session's one judge of
        /// the link's deadlines asks, so no two looks race.
        #[cfg(feature = "reader-never-waits")]
        pub(in crate::stream_link) fn nothing_taken_ms(&self, now_ms: u64, untaken: bool) -> u32 {
            if !untaken {
                self.counted.store(0, Ordering::Relaxed);
                return 0;
            }
            // Naught stands for no such look, so the clock's own naught is told as one.
            let now = (now_ms as u32).max(1);
            match self.counted.load(Ordering::Relaxed) {
                0 => {
                    self.counted.store(now, Ordering::Relaxed);
                    0
                }
                since => now.wrapping_sub(since),
            }
        }

        /// Whether what the stack counts of the peer, `counts`, moved since this was last asked, under
        /// `_tx`: it sent bytes, or its stack took some.
        pub(in crate::stream_link) fn counted(
            &self,
            _tx: &TxHold<'_, C>,
            counts: crate::session_drive::PeerCounts,
        ) -> bool {
            let sum = counts.acked.wrapping_add(counts.came);
            let moved = self.counted.load(Ordering::Relaxed) != sum;
            self.counted.store(sum, Ordering::Relaxed);
            moved
        }

        /// The link's close ended, under `_tx`, with `left` of what the stream took unacknowledged by
        /// the peer's host: kept in the word the close counted its peer in, whose naught is a count
        /// nothing tells, until it is taken ([`Self::take_unacknowledged`]).
        #[cfg(feature = "link-loss-count")]
        pub(in crate::stream_link) fn end_unacknowledged(
            &self,
            _tx: &TxHold<'_, C>,
            left: Unacknowledged,
        ) {
            self.counted.store(left.bytes, Ordering::Relaxed);
            let ended = if left == Unacknowledged::NONE {
                CLOSE_ENDED
            } else {
                CLOSE_ENDED_UNACKNOWLEDGED
            };
            // Behind the count, which whoever reads the mark reads with no hold.
            self.close_due_us.store(ended, Ordering::Release);
        }

        /// What the peer's host had not acknowledged as the link's close ended
        /// ([`Self::end_unacknowledged`]), told once. Asked with no hold: a close that ended moves the
        /// words no more.
        #[cfg(feature = "link-loss-count")]
        pub(in crate::stream_link) fn take_unacknowledged(&self) -> Unacknowledged {
            if self.close_due_us.load(Ordering::Acquire) != CLOSE_ENDED_UNACKNOWLEDGED {
                return Unacknowledged::NONE;
            }
            let bytes = self.counted.load(Ordering::Relaxed);
            self.close_due_us.store(CLOSE_ENDED, Ordering::Relaxed);
            Unacknowledged {
                bytes,
                untold: bytes == 0,
            }
        }

        /// The link waits for its stream no more.
        pub(in crate::stream_link) fn wait_no_more(&self) {
            self.store_wait(Self::WAITS_NO_MORE);
        }

        /// Whether the link was told to wait for its stream no more ([`Self::wait_no_more`]), as
        /// far as a send asks: no, where it is told so beside none ([`Self::TOLD_BESIDE`]).
        pub(in crate::stream_link) fn waits_no_more(&self) -> bool {
            Self::TOLD_BESIDE
                && self
                    .close_wait_us
                    .load(core::sync::atomic::Ordering::Relaxed)
                    == Self::WAITS_NO_MORE
        }

        fn store_wait(&self, wait_us: u64) {
            self.close_wait_us
                .store(wait_us, core::sync::atomic::Ordering::Relaxed);
        }

        /// How long the link's close waits for the stream to take what the ring holds.
        pub(in crate::stream_link) fn close_wait_us(&self) -> u64 {
            match self
                .close_wait_us
                .load(core::sync::atomic::Ordering::Relaxed)
            {
                wait_us if wait_us >= Self::NO_WAIT => 0,
                #[cfg(feature = "keeps-rest")]
                wait_us => wait_us,
                #[cfg(not(feature = "keeps-rest"))]
                waits => waits >> 32,
            }
        }

        /// How long a write waits for a stream that takes nothing: zenoh's `wait_before_close` as its
        /// default has it until the session names its own.
        #[cfg(not(feature = "keeps-rest"))]
        pub(in crate::stream_link) fn write_wait_us(&self) -> u64 {
            match self
                .close_wait_us
                .load(core::sync::atomic::Ordering::Relaxed)
            {
                0 => wz_session_core::session_init_params::WAIT_BEFORE_CLOSE_US,
                waits if waits >= Self::NO_WAIT => 0,
                waits => waits & u64::from(u32::MAX),
            }
        }

        /// Mark the link's close begun, under `_tx`: `true` for the turn that begins it,
        /// `false` after.
        pub(in crate::stream_link) fn begin_close(&self, _tx: &TxHold<'_, C>) -> bool {
            !self.closing.load(Ordering::Relaxed) && {
                self.closing.store(true, Ordering::Relaxed);
                true
            }
        }

        /// Mark the stream's sending direction ended by the close, under `_tx`: `true` for the
        /// turn that ends it, `false` after.
        pub(in crate::stream_link) fn begin_shutdown(&self, _tx: &TxHold<'_, C>) -> bool {
            !self.shut.load(Ordering::Relaxed) && {
                self.shut.store(true, Ordering::Relaxed);
                true
            }
        }

        /// Whether the close ended the stream's sending direction ([`Self::begin_shutdown`]), under
        /// `_tx`.
        pub(in crate::stream_link) fn is_shut(&self, _tx: &TxHold<'_, C>) -> bool {
            self.shut.load(Ordering::Relaxed)
        }

        /// Keep `close`, the link's last write, under `_tx`, until its ring has room for it.
        #[cfg(feature = "close-tells-peers")]
        pub(in crate::stream_link) fn keep_close(&self, _tx: &TxHold<'_, C>, close: &[u8]) {
            let kept = match *close {
                [header, reason] => (CloseWord::from(header) << 8) | CloseWord::from(reason),
                // The header of a batch too short to compress is zero, so it is not kept.
                #[cfg(feature = "transport-compression")]
                [_, header, reason] => {
                    CloseMark::WRAPPED | (CloseWord::from(header) << 8) | CloseWord::from(reason)
                }
                _ => return,
            };
            let marks = self.kept_close.load(Ordering::Relaxed) & CloseMark::ALL;
            self.kept_close.store(marks | kept, Ordering::Relaxed);
        }

        /// The Close the link kept ([`Self::keep_close`]), the bytes from the place named with
        /// them on, of which there are none where it kept none, and whether it kept the question
        /// ahead of it ([`CloseMark::Question`]), under `_tx`, each kept no more; `None` where it
        /// kept neither.
        #[cfg(feature = "close-tells-peers")]
        pub(in crate::stream_link) fn take_close(
            &self,
            _tx: &TxHold<'_, C>,
        ) -> Option<([u8; CLOSE_MOST], usize, bool)> {
            let word = self.kept_close.load(Ordering::Relaxed);
            let kept = word & !CloseMark::STAY;
            if kept == 0 {
                return None;
            }
            self.kept_close
                .store(word & CloseMark::STAY, Ordering::Relaxed);
            let asks = kept & CloseMark::Question as CloseWord != 0;
            let close = (kept & !CloseMark::ALL).to_be_bytes();
            #[cfg(not(feature = "transport-compression"))]
            {
                let from = if close[0] == 0 { CLOSE_MOST } else { 0 };
                Some((close, from, asks))
            }
            #[cfg(feature = "transport-compression")]
            {
                let [_, wrapped, header, reason] = close;
                let from = match (header, wrapped) {
                    (0, _) => CLOSE_MOST,
                    (_, 0) => 1,
                    _ => 0,
                };
                Some(([0, header, reason], from, asks))
            }
        }

        /// Keep `mark` of the close, under `_tx`.
        #[cfg(feature = "close-tells-peers")]
        pub(in crate::stream_link) fn mark_close(&self, _tx: &TxHold<'_, C>, mark: CloseMark) {
            let word = self.kept_close.load(Ordering::Relaxed);
            self.kept_close
                .store(word | mark as CloseWord, Ordering::Relaxed);
        }

        /// Whether the link keeps `mark` of its close ([`Self::mark_close`]).
        #[cfg(feature = "close-tells-peers")]
        pub(in crate::stream_link) fn close_marked(&self, mark: CloseMark) -> bool {
            self.kept_close.load(Ordering::Relaxed) & mark as CloseWord != 0
        }

        /// The link asks its peer nothing for its session, under `_tx`: a question it kept is not
        /// written, and the peer is read as that of a link asked nothing.
        #[cfg(feature = "close-tells-peers")]
        pub(in crate::stream_link) fn unask(&self, _tx: &TxHold<'_, C>) {
            let asked = CloseMark::Asked as CloseWord | CloseMark::Question as CloseWord;
            let word = self.kept_close.load(Ordering::Relaxed);
            self.kept_close.store(word & !asked, Ordering::Relaxed);
        }

        /// Whether the session asked through the link ([`CloseMark::Asked`]).
        #[cfg(feature = "close-tells-peers")]
        #[inline(always)]
        pub(in crate::stream_link) fn was_asked(&self) -> bool {
            wz_session_core::close_confirm::CloseQuestion::MAY_ASK
                && self.close_marked(CloseMark::Asked)
        }

        /// Whether the link keeps its Close ([`Self::keep_close`]) or the question ahead of it,
        /// under `_tx`.
        #[inline(always)]
        pub(in crate::stream_link) fn keeps_close(&self, _tx: &TxHold<'_, C>) -> bool {
            #[cfg(feature = "close-tells-peers")]
            {
                self.kept_close.load(Ordering::Relaxed) & !CloseMark::STAY != 0
            }
            #[cfg(not(feature = "close-tells-peers"))]
            {
                false
            }
        }

        /// When the close gives up on the stream, under `_tx`: `CLOSE_UNTIMED` until its first
        /// turn, `CLOSE_ENDED` once it ended the stream's sending half.
        pub(in crate::stream_link) fn close_due_us(&self, _tx: &TxHold<'_, C>) -> u64 {
            self.close_due_us.load(Ordering::Relaxed)
        }

        /// Keep `due_us` as when the close gives up on the stream, under `_tx`.
        pub(in crate::stream_link) fn set_close_due_us(&self, _tx: &TxHold<'_, C>, due_us: u64) {
            self.close_due_us.store(due_us, Ordering::Relaxed);
        }
    }
}

/// What a link keeps of the flow it is, as its place carries it: a stream's state
/// ([`StreamState`]) or a datagram socket's peer ([`DatagramPeer`]). A flow its place carries
/// none of is held as a type of no value ([`Carry::Hold`]), so a link over a place of one flow
/// lays out that flow's state alone and no tag, and one over a place of both, the larger and a tag.
enum FlowKind<P: PlacedSockets, C: CellFlag> {
    /// A stream's or a serial line's.
    Stream(<P::Streams as Carry>::Hold<StreamState<C>>),
    /// A datagram socket's.
    Datagram(<P::Datagrams as Carry>::Hold<DatagramPeer>),
}

/// What a link of a flow its place carries none of is refused with.
const UNCARRIED: &str = "a link of a flow its place carries none of";

impl<P: PlacedSockets, C: CellFlag> FlowKind<P, C> {
    /// A stream's, its batches framed by `framing`. A place that carries no stream refuses it.
    fn stream(framing: StreamFraming) -> Self {
        Self::Stream(carried::<P::Streams, _>(StreamState::new(framing)))
    }

    /// A datagram socket's, bound to `peer`. A place that carries no datagram socket refuses it.
    fn datagram(peer: DatagramPeer) -> Self {
        Self::Datagram(carried::<P::Datagrams, _>(peer))
    }
}

/// `value` as the flow `F` holds it. A flow that is not carried refuses it.
fn carried<F: Carry, T>(value: T) -> F::Hold<T> {
    assert!(F::IS, "{UNCARRIED}");
    match F::hold(value) {
        Some(held) => held,
        // SAFETY: a flow holds every value where it is carried (`Carry::hold`), which the assertion
        // above holds.
        None => unsafe { core::hint::unreachable_unchecked() },
    }
}

/// What a stack opens a link over: a socket, held as the link holds it, and the flow it makes the
/// link. One type whatever the socket's, so one body opens every link of a stack
/// (`crate::ip_stack::LinkPlace::link`).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub(crate) struct Opening<P: PlacedSockets, C: CellFlag> {
    socket: ErasedSocket<P, C, AnySide>,
    flow: OpeningFlow<P>,
    /// Whether a datagram link keeps a frame its socket had no room for ([`Self::holding`],
    /// [`Self::of_group`]).
    #[cfg(feature = "multicast-send-hold")]
    holds: bool,
    /// Whether that frame is offered again once the socket has room, which the read of the link
    /// waits for ([`Self::holding`]), and not at a tick.
    #[cfg(feature = "app-link")]
    by_room: bool,
    /// Whether the link sends to a group and reads nothing ([`Self::of_group`]).
    #[cfg(feature = "group")]
    reads_nothing: bool,
}

/// The flow of an [`Opening`]: a flow its place carries none of has no value, as a link's has none
/// ([`FlowKind`]).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
enum OpeningFlow<P: PlacedSockets> {
    /// A stream framed as zenoh frames TCP ([`StreamFraming::LengthPrefix`]).
    Stream(<P::Streams as Carry>::Hold<()>),
    /// A datagram socket whose link sends to this peer, or, with none, to whoever first opens a
    /// session with it.
    Datagram(<P::Datagrams as Carry>::Hold<Option<SocketAddr>>),
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<P: PlacedSockets, C: CellFlag> Opening<P, C> {
    /// Over the connected `socket`; a link the build cannot open ([`LinkOpenError::Unsupported`])
    /// where the place holds no stream of its type.
    pub(crate) fn stream<S: StreamSocket + 'static>(socket: S) -> Result<Self, LinkOpenError>
    where
        C: HoldsSocket<S>,
    {
        Ok(Self {
            socket: ErasedSocket::stream(socket).ok_or(LinkOpenError::Unsupported)?,
            flow: OpeningFlow::Stream(carried::<P::Streams, _>(())),
            #[cfg(feature = "multicast-send-hold")]
            holds: false,
            #[cfg(feature = "app-link")]
            by_room: false,
            #[cfg(feature = "group")]
            reads_nothing: false,
        })
    }

    /// Over `socket`, its link bound to `peer`, or, with none, to whoever first opens a session.
    /// Only through [`DatagramSocket::kept_by`], so never over a socket type with no value. A link
    /// the build cannot open where the place holds no datagram socket of its type.
    pub(crate) fn datagram<S: DatagramSocket + 'static>(
        socket: S,
        peer: Option<SocketAddr>,
    ) -> Result<Self, LinkOpenError>
    where
        C: HoldsSocket<S>,
    {
        S::kept_by(socket, |socket| {
            Self::over_datagram(ErasedSocket::datagram(socket), peer)
        })
    }

    /// [`Self::datagram`] over a socket that moves and is shared between threads
    /// ([`ErasedSocket::shared_datagram`]): a group's, of its transport's own type.
    pub(crate) fn shared_datagram<S: DatagramSocket + Send + Sync + 'static>(
        socket: S,
        peer: Option<SocketAddr>,
    ) -> Result<Self, LinkOpenError> {
        S::kept_by(socket, |socket| {
            Self::over_datagram(ErasedSocket::shared_datagram(socket), peer)
        })
    }

    fn over_datagram(
        socket: Option<ErasedSocket<P, C, AnySide>>,
        peer: Option<SocketAddr>,
    ) -> Result<Self, LinkOpenError> {
        Ok(Self {
            socket: socket.ok_or(LinkOpenError::Unsupported)?,
            flow: OpeningFlow::Datagram(carried::<P::Datagrams, _>(peer)),
            #[cfg(feature = "multicast-send-hold")]
            holds: false,
            #[cfg(feature = "app-link")]
            by_room: false,
            #[cfg(feature = "group")]
            reads_nothing: false,
        })
    }

    /// The same opening, of the link a group's datagrams leave by: it reads nothing, so no receive
    /// buffer bounds the batch it sends, and it keeps a frame its socket had no room for and offers
    /// it again where `holds` (`multicast-send-hold`).
    pub(crate) fn of_group(self, holds: bool) -> Self {
        #[cfg(not(feature = "multicast-send-hold"))]
        let _ = holds;
        Self {
            #[cfg(feature = "multicast-send-hold")]
            holds,
            #[cfg(feature = "group")]
            reads_nothing: true,
            ..self
        }
    }

    /// The same opening, of a datagram link that keeps a frame its socket had no room for and
    /// offers it again once it has: one over the program's transport, whose send answers at once
    /// and whose session may be driven by the program's own steps, so no sender can wait there. The
    /// link says it owes its stack a write meanwhile, so whoever reads it waits for the room too.
    #[cfg(feature = "app-link")]
    pub(crate) fn holding(self) -> Self {
        Self {
            holds: true,
            by_room: true,
            ..self
        }
    }

    /// Whether the rows of the build name both ends of the link ([`StreamEnds::fit`],
    /// [`crate::udp_link::datagram_ends_fit`]), asked before the link is made.
    pub(crate) fn fits(&self) -> bool {
        match &self.flow {
            // SAFETY: the socket of a stream's opening is a stream (`Self::stream`).
            OpeningFlow::Stream(_) => unsafe { self.socket.as_side::<StreamSide>() }
                .ends()
                .is_some_and(StreamEnds::fit),
            // SAFETY: the socket of a datagram's opening is a datagram socket (`Self::datagram`).
            OpeningFlow::Datagram(peer) => unsafe { self.socket.as_side::<DatagramSide>() }
                .datagram_ends_fit(*P::Datagrams::held(peer)),
        }
    }
}

/// What a read of the link's socket takes: the buffer it reads into and the one right to read the
/// socket. Lent together for as long as a receive runs, what it lends to the session included, so
/// nothing reached from inside one reads the socket beside it.
struct Reading<C: CellFlag> {
    buf: RxRegion<C>,
    right: ReadRight<'static>,
}

/// The half of a [`StreamFlow`] a receive reaches: the buffer the stream is read into and what
/// of it was handed to the session. Nothing that sends reaches it, so a receive that holds it lends
/// a batch from it while a send runs beside the lend; the one way the receive reaches the send half
/// is the write of what the link owes before it answers the peer's end inside the framing.
struct RxHalf<C: CellFlag> {
    reading: RefCell<Reading<C>>,
    /// The length of `buf`: a batch's length and the batch behind it. Moved only where the link
    /// takes the receive pool its session keeps (`StreamFlow::keep_pool`).
    len: Cell<u32>,
    /// The receive pool the session told the link to keep, as how many buffers of how many bytes,
    /// until the link's receive takes it (`StreamFlow::keep_pool`).
    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    pool: Cell<Option<(usize, usize)>>,
    /// How many bytes at the front of `buf` were received.
    held: Cell<usize>,
    /// How many of those bytes the session is done with: where the unit it holds starts, or the
    /// next receive does, which moves what follows them to the front only when it must read the
    /// stream for the rest of a batch.
    spent: Cell<usize>,
    /// What lies behind the spent bytes, as the last receive left the buffer. Kept apart from the
    /// buffer so that asking it does not touch the bytes a lent batch may still be read from. What
    /// the part of a batch needs is not kept: the bytes held say it again.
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
    /// Whether the session holds a unit of the link's (`StreamFlow::next_unit`): no receive runs
    /// until it is done with it.
    out: Cell<bool>,
    /// The place of the stream's own the unit the session holds (`out`) is read in. `spent` and
    /// `held` count that place's bytes then, as the buffer holds nothing where a place is read.
    #[cfg(feature = "placed-reads")]
    place: Cell<Option<UnitPlace>>,
    /// Whether the stream holds its input in places of its own, read there
    /// (`StreamSocket::holds_its_input`, asked where the link is made).
    #[cfg(feature = "placed-reads")]
    in_place: bool,
    /// Whether the link's owner waits on its socket for input ([`StreamFlow::wait_by_owner`]), so
    /// its loop does not.
    owner_waits: bool,
    /// Whether a store keeps input of the link read ahead of what its socket holds
    /// ([`StreamFlow::take_back`]).
    #[cfg(feature = "keeps-rest")]
    aside: Cell<bool>,
}

/// Where a place of a stream's own starts that its link holds (`RxHalf::place`).
#[cfg(feature = "placed-reads")]
#[derive(Clone, Copy)]
struct UnitPlace(NonNull<u8>);

// SAFETY: the bytes are reached by the receive of the link that holds them alone
// (`HeldInput::over`), one receive at a time, on whichever thread it is made.
#[cfg(feature = "placed-reads")]
unsafe impl Send for UnitPlace {}

/// `bytes` as `RxHalf::len` counts them.
fn rx_len_word(bytes: usize) -> u32 {
    u32::try_from(bytes).unwrap_or(u32::MAX)
}

impl<C: CellFlag> RxHalf<C> {
    /// The length of the receive buffer.
    #[inline(always)]
    fn len(&self) -> usize {
        self.len.get() as usize
    }
}

/// What a receive found behind the bytes it spent, for what asks before the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Behind {
    /// Not read.
    Unread,
    /// The part of a unit, or nothing.
    Part,
    /// As `Part`, and the last read of the stream filled the room it was given, so the stack may
    /// hold more, which the next read takes with no wait (a socket's readiness read off its last
    /// read, as an edge-triggered wait is consumed); a read short of its room, or one that found
    /// nothing, says the stack held no more. So too behind a datagram or a secure channel's record: each
    /// read takes one, however many the socket holds, and only a read that finds none says it holds no
    /// more.
    PartMore,
    /// As `Part`, which the receive read more of: the peer spoke, though no unit says so yet.
    /// Told once (`StreamFlow::part_came`).
    PartCame,
    /// What the next receive takes with no read: a whole batch, an empty one included, or what
    /// ends the link, a length past the buffer or the peer's end inside the framing.
    Whole,
    /// As `Whole`, and the stack may hold more, as for `PartMore`.
    WholeMore,
}

impl Behind {
    /// What a receive leaves behind its spent bytes when `last` is the front it read last, or
    /// `None` when it leaves the front to be read again.
    fn after(last: Option<Front>, more: bool) -> Self {
        match last {
            Some(Front::Partial { .. }) if more => Self::PartMore,
            Some(Front::Partial { .. }) => Self::Part,
            Some(_) if more => Self::WholeMore,
            Some(_) => Self::Whole,
            None => Self::Unread,
        }
    }

    /// Whether the last read of the stream filled its room (`Self::PartMore`), or took a datagram.
    fn more(self) -> bool {
        matches!(self, Self::PartMore | Self::WholeMore)
    }

    /// Whether the next receive takes a unit with no read (`Self::Whole`).
    fn whole(self) -> bool {
        matches!(self, Self::Whole | Self::WholeMore)
    }
}

#[cfg(feature = "link-loss-count")]
use tx_half::CLOSE_ENDED_UNACKNOWLEDGED;
use tx_half::{close_ended, TxHalf, TxHold, CLOSE_ENDED, CLOSE_UNTIMED};

/// The half of a [`StreamFlow`] a send reaches, apart in a module of its own so that what it
/// keeps is reached only through a hold of it ([`TxHold`]).
mod tx_half {
    use crate::atomic::AtomicU8;
    use crate::atomic::Ordering;
    use crate::link_storage::TxRegion;
    use wz_session_core::byte_cells::CellFlag;

    /// The ring the session encodes its frames into and the link writes to its stream from. A
    /// send and a question of room reach it.
    ///
    /// Where what the stream does not take stays published, the ring's one tail (`super::rest`), a
    /// service's write and a receive, which writes what is published before the peer's end, reach
    /// it too, and a session whose read steps its link on one thread while another sends on it
    /// reaches it from both, so each reach holds it first: the read only by a try, which leaves
    /// what is published to the send that holds it, and a send by waiting for the holder. No
    /// holder waits for its stream inside its hold.
    ///
    /// Where a frame is written whole in its send (`super::in_call`), nothing but a send and the
    /// link's close reaches it, and the session makes each under its own transmit lock, as
    /// zenoh-pico makes every send under `_mutex_tx`
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_transport_tx_mutex_lock(ztc, true);`), so
    /// the half keeps no mark of a hold. A debug build on `std` checks that every hold of it made
    /// since a second thread first held it was made under one lock in common (`crate::lockset`).
    pub(super) struct TxHalf<C: CellFlag> {
        /// Whether a [`TxHold`] of the half stands ([`HELD`]), and whether the ring owed its stream
        /// a record as the last hold let go ([`OWED`]), and, while a hold stands, whether a step
        /// under it moved the ring ([`MOVED`]), and whether the stream took bytes of what it was
        /// owed since that was last asked ([`TOOK`]), and, where a send waits in the link, whether the
        /// link ended in such a wait ([`ENDED_A_WAIT`]), and whether a frame is kept for the room of a
        /// datagram link's socket ([`FOR_ROOM`]), and, over the program's transport, whether the
        /// link keeps what the program's next step writes ([`FOR_STEP`]): the ring is reached only
        /// under a hold, so what a let-go read of it stands until the next hold, and a teller of what the link owes
        /// reads it with no hold ([`TxHalf::owed_if_free`]).
        #[cfg(feature = "keeps-rest")]
        word: AtomicU8,
        /// The ring, and the memory it is laid over.
        region: TxRegion<C>,
        /// The locks every hold was made under since a second thread made one.
        #[cfg(all(
            debug_assertions,
            feature = "std",
            feature = "runtime",
            not(feature = "keeps-rest")
        ))]
        locks: crate::lockset::Lockset,
        /// What is left of the session's close, which a send that waits in the link gives up by
        /// (`wz_session_core::close_time`): lent as the link is placed.
        #[cfg(wz_close_time)]
        pub(super) close_time: wz_session_core::close_time::CloseTimeSeat,
        /// Where the frames of room the link promised are counted ([`TxHold::promise`]): the word
        /// of the row that holds the link, lent as the link is placed, counted up under a hold and
        /// down by a permit's drop, which may be on any thread and after the link went
        /// (`wz_session_core::promise_word`).
        #[cfg(wz_room_promises)]
        promises: wz_session_core::promise_word::PromiseSeat,
    }

    /// The stream took the last frame, or said since that it has room (`RoomFound`).
    #[cfg(not(feature = "keeps-rest"))]
    const HAD_ROOM: u8 = 0;

    /// The stream was found full by the last frame written to it (`RoomFound`).
    #[cfg(not(feature = "keeps-rest"))]
    const MET_FULL: u8 = 1;

    /// The stream took nothing for a whole wait (`RoomFound`).
    #[cfg(not(feature = "keeps-rest"))]
    const WAIT_SPENT: u8 = 2;

    /// A sender waits for the stream's room now (`RoomFound`).
    #[cfg(not(feature = "keeps-rest"))]
    const WAITS: u8 = 3;

    /// The link ended as a sender waited for the stream's room (`RoomFound`).
    #[cfg(not(feature = "keeps-rest"))]
    const ENDED_A_WAIT: u8 = 4;

    /// The rest of a frame the stream took in part leads the ring, beside any of the others
    /// (`RoomFound`).
    #[cfg(not(feature = "keeps-rest"))]
    const REST_LEFT: u8 = 1 << 3;

    /// What the last frame written to a link's stream found of its room, and a question of room since:
    /// [`HAD_ROOM`], [`MET_FULL`] or [`WAIT_SPENT`], [`WAITS`] while one of them waits and
    /// [`ENDED_A_WAIT`] once the link ended in such a wait; and, beside it, [`REST_LEFT`]. Kept
    /// beside the state of the link's first failure, whose word leaves room for it.
    #[cfg(not(feature = "keeps-rest"))]
    pub(super) struct RoomFound(AtomicU8);

    #[cfg(not(feature = "keeps-rest"))]
    impl RoomFound {
        /// Of a stream no frame was written to.
        pub(super) const fn new() -> Self {
            Self(AtomicU8::new(HAD_ROOM))
        }

        /// Whether the last frame found the stream full, and no one has found it room since: what a
        /// question of room asks the stream for, as a stream that took the last frame whole had room.
        pub(super) fn met_full(&self) -> bool {
            self.found() != HAD_ROOM
        }

        /// What was found of the stream's room, whether a rest is left aside.
        fn found(&self) -> u8 {
            self.0.load(Ordering::Relaxed) & !REST_LEFT
        }

        /// Note `found` of the stream's room, whether a rest is left as it was: under the hold of
        /// the link's send half, whose holder alone writes the word.
        fn note_found(&self, found: u8) {
            let rest = self.0.load(Ordering::Relaxed) & REST_LEFT;
            self.0.store(rest | found, Ordering::Relaxed);
        }

        /// Whether the rest of a frame the stream took in part leads the ring
        /// ([`Self::note_rest`]).
        pub(super) fn rest_left(&self) -> bool {
            self.0.load(Ordering::Relaxed) & REST_LEFT != 0
        }

        /// Note whether a write left the rest of its frame in the ring.
        pub(super) fn note_rest(&self, left: bool) {
            let rest = if left { REST_LEFT } else { 0 };
            self.0.store(rest | self.found(), Ordering::Relaxed);
        }

        /// Note a write that leaves no rest, and whether the stream was found full by it: the word is
        /// told anew, so nothing of what it said is read.
        pub(super) fn note_whole(&self, full: bool) {
            let found = if full { MET_FULL } else { HAD_ROOM };
            self.0.store(found, Ordering::Relaxed);
        }

        /// Whether the stream took nothing for the whole of a write's wait, and no byte since: no one
        /// waits for it again until it takes one.
        pub(super) fn wait_spent(&self) -> bool {
            self.found() == WAIT_SPENT
        }

        /// Note a whole wait spent on the stream in vain ([`Self::wait_spent`]).
        pub(super) fn note_spent(&self) {
            self.note_found(WAIT_SPENT);
        }

        /// Note that a sender waits for the stream's room from here ([`Self::waits`]), until what
        /// it found is noted.
        pub(super) fn note_waits(&self) {
            self.note_found(WAITS);
        }

        /// Whether a sender waits for the stream's room now.
        pub(super) fn waits(&self) -> bool {
            self.found() == WAITS
        }

        /// Note that the link ended as a sender waited for its stream's room.
        #[cold]
        pub(super) fn note_ended_a_wait(&self) {
            self.note_found(ENDED_A_WAIT);
        }

        /// Whether the link ended so since this was last asked ([`Self::note_ended_a_wait`]).
        pub(super) fn ended_a_wait(&self) -> bool {
            let ended = self.found() == ENDED_A_WAIT;
            if ended {
                self.note_full(true);
            }
            ended
        }

        /// Note whether the stream was found full ([`Self::met_full`]).
        pub(super) fn note_full(&self, full: bool) {
            self.note_found(if full { MET_FULL } else { HAD_ROOM });
        }
    }

    /// A hold of the half stands (`TxHalf::word`).
    #[cfg(feature = "keeps-rest")]
    pub(super) const HELD: u8 = 1;

    /// Whether the library is built for one thread; an image's interrupts never are.
    #[cfg(feature = "keeps-rest")]
    const ONE_THREAD: bool = {
        #[cfg(any(unix, windows))]
        {
            wz_host_sync::ONE_THREAD
        }
        #[cfg(not(any(unix, windows)))]
        {
            false
        }
    };

    /// The ring owed its stream a record as the last hold of the half let go (`TxHalf::word`).
    #[cfg(feature = "keeps-rest")]
    pub(super) const OWED: u8 = 1 << 1;

    /// A step under the standing hold moved the ring (`TxHold::ring_moves`): its let-go reads what
    /// the ring owes again (`TxHalf::word`).
    #[cfg(feature = "keeps-rest")]
    const MOVED: u8 = 1 << 2;

    /// The stream took bytes of what it was owed since it was last asked (`TxHalf::take_took`).
    #[cfg(feature = "keeps-rest")]
    const TOOK: u8 = 1 << 3;

    /// The stream took bytes of what it was owed since the session last looked
    /// (`TxHalf::owes_untaken`): apart from [`TOOK`], which another asker takes.
    #[cfg(feature = "reader-never-waits")]
    const TOOK_SINCE_LOOK: u8 = 1 << 6;

    /// What the stream took of what it was owed, as each asker finds it (`TxHalf::word`).
    #[cfg(feature = "keeps-rest")]
    const TOOK_MARKS: u8 = {
        #[cfg(feature = "reader-never-waits")]
        {
            TOOK | TOOK_SINCE_LOOK
        }
        #[cfg(not(feature = "reader-never-waits"))]
        {
            TOOK
        }
    };

    /// The link ended as a send waited in it for room (`TxHalf::ended_a_wait`).
    #[cfg(all(feature = "keeps-rest", wz_waits_in_call))]
    const ENDED_A_WAIT: u8 = 1 << 4;

    /// A datagram link, or its session or a sender of it, keeps a frame its socket had no room for,
    /// which is offered again once the socket has (`TxHold::note_for_room`).
    #[cfg(feature = "keeps-rest")]
    const FOR_ROOM: u8 = 1 << 5;

    /// The link keeps what another thread than the program's sent for the program's next step, which
    /// writes it (`TxHold::note_for_step`).
    #[cfg(feature = "app-link")]
    const FOR_STEP: u8 = 1 << 7;

    /// What says of a half let go of that the link owes its stack (`TxHalf::owed_if_free`).
    #[cfg(feature = "app-link")]
    const OWES: u8 = OWED | FOR_ROOM | FOR_STEP;
    #[cfg(all(feature = "keeps-rest", not(feature = "app-link")))]
    const OWES: u8 = OWED | FOR_ROOM;

    /// What stands in the half's word until it is asked.
    #[cfg(all(feature = "keeps-rest", wz_waits_in_call))]
    const ASKED: u8 = TOOK_MARKS | ENDED_A_WAIT;
    #[cfg(all(feature = "keeps-rest", not(wz_waits_in_call)))]
    const ASKED: u8 = TOOK_MARKS;

    /// What a let-go of the half keeps of its word (`TxHalf::let_go`).
    #[cfg(feature = "app-link")]
    const KEPT: u8 = ASKED | FOR_ROOM | FOR_STEP;
    #[cfg(all(feature = "keeps-rest", not(feature = "app-link")))]
    const KEPT: u8 = ASKED | FOR_ROOM;

    /// A close whose wait starts at its next turn (`StreamState::close_due_us`).
    pub(super) const CLOSE_UNTIMED: u64 = 0;

    /// A close that has ended its stream's sending half (`StreamState::close_due_us`).
    pub(super) const CLOSE_ENDED: u64 = u64::MAX;

    /// One that has, at its limit, with a peer that lived and whose host had not acknowledged every
    /// byte, as far as this end can tell (`StreamState::end_unacknowledged`).
    pub(super) const CLOSE_ENDED_UNACKNOWLEDGED: u64 = CLOSE_ENDED - 1;

    /// Whether a close at `due_us` (`StreamState::close_due_us`) has ended: every due it waits for
    /// lies below (`CLOSE_OVER_US`).
    pub(super) const fn close_ended(due_us: u64) -> bool {
        due_us >= CLOSE_ENDED_UNACKNOWLEDGED
    }

    impl<C: CellFlag> TxHalf<C> {
        /// The half of a link whose frames are built in `tx`, nothing lent and nothing published.
        pub(super) fn new(tx: TxRegion<C>) -> Self {
            Self {
                #[cfg(feature = "keeps-rest")]
                word: AtomicU8::new(0),
                region: tx,
                #[cfg(all(
                    debug_assertions,
                    feature = "std",
                    feature = "runtime",
                    not(feature = "keeps-rest")
                ))]
                locks: crate::lockset::Lockset::new(),
                #[cfg(wz_close_time)]
                close_time: wz_session_core::close_time::CloseTimeSeat::empty(),
                #[cfg(wz_room_promises)]
                promises: wz_session_core::promise_word::PromiseSeat::empty(),
            }
        }

        /// Count the link's promises in `word`, its row's, from now on.
        #[cfg(wz_room_promises)]
        pub(super) fn lend_promises(&self, word: wz_session_core::promise_word::PromiseLend) {
            self.promises.lend(word);
        }

        /// The half, held, when no other holder has it now. Out of line: every reach of the half
        /// that does not wait for it takes it here, one body for all.
        #[cfg(feature = "keeps-rest")]
        #[inline(never)]
        pub(super) fn try_hold(&self) -> Option<TxHold<'_, C>> {
            let was = self.mark_held(ONE_THREAD);
            // Made only where the take won: a hold made and dropped here would let go of another's.
            (was & HELD == 0).then(|| TxHold { half: self })
        }

        /// Mark the half held: the word as it stood before. Every reach of the half is a library
        /// call's or a step's, so in a build of `one_thread` none lies between the read and the
        /// write.
        #[cfg(feature = "keeps-rest")]
        #[inline(always)]
        pub(super) fn mark_held(&self, one_thread: bool) -> u8 {
            if one_thread {
                let was = self.word.load(Ordering::Acquire);
                self.word.store(was | HELD, Ordering::Relaxed);
                return was;
            }
            self.word.fetch_or(HELD, Ordering::Acquire)
        }

        /// Let go of the hold the caller has: the word kept with what the ring owes its stream,
        /// read again where a step under the hold moved the ring ([`MOVED`]), else as the hold
        /// found it. Under a hold only a try that fails touches the word besides its holder, and
        /// it adds [`HELD`] alone. Out of line: every let-go is this one body.
        #[cfg(feature = "keeps-rest")]
        #[inline(never)]
        pub(super) fn let_go(&self) {
            let word = self.word.load(Ordering::Relaxed);
            let owed = if word & MOVED == 0 {
                word & OWED
            } else if self.region.owes() && !self.region.parked() {
                OWED
            } else {
                0
            };
            self.word.store(owed | (word & KEPT), Ordering::Release);
        }

        /// Whether the link ended as a send waited in it since this was last asked
        /// ([`TxHold::note_ended_a_wait`]), asked by that send, which has no hold of the half.
        #[cfg(all(feature = "keeps-rest", wz_waits_in_call))]
        pub(super) fn ended_a_wait(&self) -> bool {
            self.word.load(Ordering::Relaxed) & ENDED_A_WAIT != 0
                && self.word.fetch_and(!ENDED_A_WAIT, Ordering::Relaxed) & ENDED_A_WAIT != 0
        }

        /// Whether the stream took bytes of what it was owed since this was last asked. Asked with
        /// no hold of the half: a holder that lets go meanwhile may leave the answer standing, which
        /// then says once more of the bytes just taken that they were.
        #[cfg(feature = "keeps-rest")]
        pub(super) fn take_took(&self) -> bool {
            self.word.load(Ordering::Relaxed) & TOOK != 0
                && self.word.fetch_and(!TOOK, Ordering::Relaxed) & TOOK != 0
        }

        /// Whether the ring owed its stream a record as the last hold let go, and the stream took no
        /// byte of what it was owed since this was last asked. Asked with no hold, as
        /// [`Self::take_took`] is: a holder beside it may leave the bytes just taken told twice,
        /// never untold.
        #[cfg(feature = "reader-never-waits")]
        pub(super) fn owes_untaken(&self) -> bool {
            let word = self.word.load(Ordering::Relaxed);
            if word & TOOK_SINCE_LOOK != 0 {
                self.word.fetch_and(!TOOK_SINCE_LOOK, Ordering::Relaxed);
            }
            word & (OWED | TOOK_SINCE_LOOK) == OWED
        }

        /// Whether the ring owed its stream a record, or its socket a frame kept for its room, as
        /// the last hold of the half let go, read with no hold of it; `None` while a hold stands,
        /// whose holder tells what it leaves as it lets go.
        #[cfg(feature = "keeps-rest")]
        pub(super) fn owed_if_free(&self) -> Option<bool> {
            let word = self.word.load(Ordering::Acquire);
            (word & HELD == 0).then_some(word & OWES != 0)
        }

        /// Whether a frame is kept for the room of the link's socket ([`TxHold::note_for_room`]).
        #[cfg(feature = "keeps-rest")]
        pub(super) fn keeps_for_room(&self) -> bool {
            self.word.load(Ordering::Acquire) & FOR_ROOM != 0
        }

        /// Whether the link keeps what the program's next step writes ([`TxHold::note_for_step`]).
        #[cfg(feature = "app-link")]
        pub(super) fn keeps_for_step(&self) -> bool {
            self.word.load(Ordering::Acquire) & FOR_STEP != 0
        }

        /// The half, held, once a holder that has it now lets go ([`TxHalf`]). No reach of the
        /// half is made from inside another's hold on the same thread: each step under a hold is
        /// handed that hold. Out of line: every reach of the half takes it here, one body for all.
        #[cfg(feature = "keeps-rest")]
        #[inline(never)]
        pub(super) fn hold(&self) -> TxHold<'_, C> {
            loop {
                if let Some(held) = self.try_hold() {
                    return held;
                }
                // The host's seam where there is a host, so a model checker's run gives way to
                // the holder.
                #[cfg(any(unix, windows))]
                wz_host_sync::spin_loop();
                #[cfg(not(any(unix, windows)))]
                core::hint::spin_loop();
            }
        }

        /// The half, held: the session that sends on the link sends one frame at a time
        /// ([`TxHalf`]), so the hold is the caller's word of it and takes nothing.
        #[cfg(not(feature = "keeps-rest"))]
        #[inline(always)]
        pub(super) fn hold(&self) -> TxHold<'_, C> {
            TxHold {
                half: self,
                #[cfg(all(
                    debug_assertions,
                    feature = "std",
                    feature = "runtime",
                    not(feature = "keeps-rest")
                ))]
                _sole: self.locks.take("a link's send half"),
            }
        }

        /// The half of a link borrowed alone, whose holds no send of a session is beside: the debug
        /// check of the holds' locks starts over.
        #[cfg(all(
            debug_assertions,
            feature = "std",
            feature = "runtime",
            not(feature = "keeps-rest")
        ))]
        pub(super) fn borrowed_alone(&mut self) {
            self.locks.start_over();
        }

        /// Drop what the ring holds published, unwritten, and take what was dropped so since this
        /// was last asked: of a link that writes nothing more, asked with no hold of the half.
        #[cfg(all(feature = "link-loss-count", not(feature = "keeps-rest")))]
        pub(super) fn take_unwritten(&self) -> wz_session_core::link::LostFrames {
            self.region.discard();
            self.region.take_unwritten()
        }

        /// Whether there is storage to lend: a fact of the store, which no hold changes.
        pub(super) fn lends(&self) -> bool {
            self.region.lends()
        }

        /// The most bytes one frame is written in.
        pub(super) fn slot_len(&self) -> usize {
            self.region.slot_len()
        }
    }

    /// A hold of a link's [`TxHalf`], the one way to its ring. Let go of as it drops.
    pub(super) struct TxHold<'a, C: CellFlag> {
        half: &'a TxHalf<C>,
        #[cfg(all(
            debug_assertions,
            feature = "std",
            feature = "runtime",
            not(feature = "keeps-rest")
        ))]
        _sole: crate::lockset::Serial<'a>,
    }

    impl<C: CellFlag> TxHold<'_, C> {
        /// The link's ring, for a step that reads it or lends of it: neither changes what it owes.
        pub(super) fn region(&self) -> &TxRegion<C> {
            &self.half.region
        }

        /// The link's ring, for a step that may change what it owes its stream (a publish, a
        /// write, an abort, a park, a discard): the hold's let-go reads the ring again for it.
        pub(super) fn ring_moves(&self) -> &TxRegion<C> {
            // The holder's own word while it holds: a try beside it adds `HELD` alone.
            #[cfg(feature = "keeps-rest")]
            self.mark(MOVED);
            &self.half.region
        }

        /// The stream took bytes of what the ring owes it ([`TxHalf::take_took`]).
        #[cfg(feature = "keeps-rest")]
        pub(super) fn note_took(&self) {
            self.mark(TOOK_MARKS);
        }

        /// The link ended as a send waited in it ([`TxHalf::ended_a_wait`]).
        #[cfg(all(feature = "keeps-rest", wz_waits_in_call))]
        #[cold]
        pub(super) fn note_ended_a_wait(&self) {
            self.mark(ENDED_A_WAIT);
        }

        /// Note whether a frame the link's socket had no room for is kept, by the link, its session or
        /// a sender of it, to be offered again once the socket has: what the link owes its stack then,
        /// beside its ring.
        #[cfg(feature = "keeps-rest")]
        pub(super) fn note_for_room(&self, kept: bool) {
            let word = self.half.word.load(Ordering::Relaxed) & !FOR_ROOM;
            let kept = if kept { FOR_ROOM } else { 0 };
            self.half.word.store(word | kept, Ordering::Relaxed);
        }

        /// Note whether the link keeps what the program's next step writes, published in its ring or
        /// in a frame its session still has open: what it owes its stack then.
        #[cfg(feature = "app-link")]
        pub(super) fn note_for_step(&self, kept: bool) {
            let word = self.half.word.load(Ordering::Relaxed) & !FOR_STEP;
            let kept = if kept { FOR_STEP } else { 0 };
            self.half.word.store(word | kept, Ordering::Relaxed);
        }

        #[cfg(feature = "keeps-rest")]
        fn mark(&self, bit: u8) {
            let word = self.half.word.load(Ordering::Relaxed);
            self.half.word.store(word | bit, Ordering::Relaxed);
        }

        /// How many frames of room the promises counted in the link's row hold now
        /// ([`TxHalf::promises`]).
        #[cfg(wz_room_promises)]
        pub(super) fn promised(&self) -> usize {
            self.half.promises.promised()
        }

        /// Promise the room of `frames` frames, counted under this hold in the link's row, until
        /// the permit drops.
        #[cfg(wz_room_promises)]
        pub(super) fn promise(&self, frames: usize) -> wz_session_core::link::RoomPermit {
            self.half.promises.promise(frames)
        }
    }

    impl<C: CellFlag> Drop for TxHold<'_, C> {
        // Where no hold is marked, a hold ends as it is let go of and has nothing to undo.
        fn drop(&mut self) {
            #[cfg(feature = "keeps-rest")]
            self.half.let_go();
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

/// What a link keeps of its socket's first failure (`StreamFlow::error`).
#[cfg(feature = "keeps-rest")]
type FlowError = FirstError<SocketFault>;
#[cfg(not(feature = "keeps-rest"))]
type FlowError = FirstError<SocketFault, StateBesideRoom>;

/// The state of a link's first failure, and in the room it leaves in its word what the link's sends
/// found of their stream's.
#[cfg(not(feature = "keeps-rest"))]
struct StateBesideRoom {
    state: AtomicU8,
    room: tx_half::RoomFound,
}

#[cfg(not(feature = "keeps-rest"))]
impl StateBesideRoom {
    /// No failure, and a stream no frame was written to.
    const fn new() -> Self {
        Self {
            state: AtomicU8::new(NO_ERROR),
            room: tx_half::RoomFound::new(),
        }
    }
}

#[cfg(not(feature = "keeps-rest"))]
impl core::borrow::Borrow<AtomicU8> for StateBesideRoom {
    fn borrow(&self) -> &AtomicU8 {
        &self.state
    }
}

/// The first failure a link's socket reported, written once by whichever reach met it (a receive
/// or a send, which may be two threads) and read once it is whole. Its state is a byte, held alone or
/// in `S` beside what its owner keeps in the rest of the word.
struct FirstError<E, S = AtomicU8> {
    state: S,
    error: core::cell::UnsafeCell<MaybeUninit<E>>,
}

impl<E: Copy> FirstError<E> {
    /// No failure yet.
    const fn none() -> Self {
        Self::stating(AtomicU8::new(NO_ERROR))
    }
}

impl<E: Copy, S: core::borrow::Borrow<AtomicU8>> FirstError<E, S> {
    /// No failure yet, as `state` says.
    const fn stating(state: S) -> Self {
        Self {
            state,
            error: core::cell::UnsafeCell::new(MaybeUninit::uninit()),
        }
    }

    /// Keep `error`, unless a failure is kept already. Out of line: every way a link ends comes
    /// here, one body for all of them.
    #[inline(never)]
    fn set(&self, error: E) {
        let state: &AtomicU8 = self.state.borrow();
        if state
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
            state.store(HELD_ERROR, Ordering::Release);
        }
    }

    /// Whether a failure is kept, whole.
    fn held(&self) -> bool {
        self.state.borrow().load(Ordering::Acquire) == HELD_ERROR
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
impl<P: PlacedSockets> StreamFlow<P> {
    /// The link over `socket`, receiving a batch of up to `rx_capacity` bytes with its length (the
    /// largest zenoh negotiates is [`STREAM_RX_CAPACITY`]) and encoding into the slots of `tx`.
    pub fn with_buffers<S: StreamSocket + 'static>(
        socket: S,
        rx_capacity: usize,
        tx: TxRegion,
    ) -> Result<Self, LinkOpenError> {
        Self::over(socket, RxRegion::own(vec![0u8; rx_capacity]), tx)
    }
}

impl<P: PlacedSockets, C: CellFlag> StreamFlow<P, C> {
    /// The link over the connected `socket`, receiving into `rx_buf` and building its frames in
    /// `tx`.
    pub fn over<S: StreamSocket + 'static>(
        socket: S,
        rx_buf: RxRegion<C>,
        tx: TxRegion<C>,
    ) -> Result<Self, LinkOpenError>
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
    ) -> Result<&mut Self, LinkOpenError>
    where
        C: HoldsSocket<S>,
    {
        Self::framed_in(place, socket, rx_buf, 0, tx, StreamFraming::LengthPrefix)
    }

    /// The link over the connected `socket`, its batches framed by `framing`, receiving into
    /// `rx_buf`, whose first `held` bytes were read off the stream already (what followed a
    /// handshake the link's maker ran in it), and building its frames in `tx`. A link the build
    /// cannot open ([`LinkOpenError::Unsupported`]) where the place holds no stream of its type.
    pub fn framed<S: StreamSocket + 'static>(
        socket: S,
        rx_buf: RxRegion<C>,
        held: usize,
        tx: TxRegion<C>,
        framing: StreamFraming,
    ) -> Result<Self, LinkOpenError>
    where
        C: HoldsSocket<S>,
    {
        let mut place = MaybeUninit::uninit();
        Self::framed_in(&mut place, socket, rx_buf, held, tx, framing)?;
        // SAFETY: `framed_in` wrote every field of the driver in `place`.
        Ok(unsafe { place.assume_init() })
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
    ) -> Result<&mut Self, LinkOpenError>
    where
        C: HoldsSocket<S>,
    {
        let socket = ErasedSocket::stream(socket).ok_or(LinkOpenError::Unsupported)?;
        Ok(Self::erased_in(place, socket, rx_buf, held, tx, framing))
    }

    /// [`Self::framed_in`] over a stream already held as a link holds its socket: written by no
    /// type of the stream's, so a stack's open over several stream types is one body.
    pub(crate) fn erased_in(
        place: &mut MaybeUninit<Self>,
        socket: ErasedSocket<P, C, AnySide>,
        rx_buf: RxRegion<C>,
        held: usize,
        tx: TxRegion<C>,
        framing: StreamFraming,
    ) -> &mut Self {
        Self::kind_in(place, socket, rx_buf, held, tx, |at| {
            at.write(FlowKind::stream(framing))
        })
    }

    /// The link a stack opens over `over`, receiving into `rx_buf` and building its frames in `tx`,
    /// written field by field in `place`, where it stays.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn opened_in(
        place: &mut MaybeUninit<Self>,
        over: Opening<P, C>,
        rx_buf: RxRegion<C>,
        tx: TxRegion<C>,
    ) -> &mut Self {
        let Opening {
            socket,
            flow,
            #[cfg(feature = "multicast-send-hold")]
            holds,
            #[cfg(feature = "app-link")]
            by_room,
            #[cfg(feature = "group")]
            reads_nothing,
        } = over;
        let link = Self::kind_in(place, socket, rx_buf, 0, tx, |at| match &flow {
            OpeningFlow::Stream(_) => at.write(FlowKind::stream(StreamFraming::LengthPrefix)),
            OpeningFlow::Datagram(peer) => {
                let peer = DatagramPeer::new(*P::Datagrams::held(peer));
                #[cfg(feature = "multicast-send-hold")]
                peer.paced.hold_refused(holds);
                #[cfg(feature = "app-link")]
                peer.paced.offer_by_room(by_room);
                #[cfg(feature = "group")]
                let peer = match reads_nothing {
                    true => peer.of_group(),
                    false => peer,
                };
                at.write(FlowKind::datagram(peer))
            }
        });
        #[cfg(feature = "group")]
        if reads_nothing {
            link.rx.len.set(rx_len_word(DEFAULT_LINK_MTU));
        }
        link
    }

    /// The link over `socket`, of the flow `kind` says, written field by field in `place`.
    fn kind_in(
        place: &mut MaybeUninit<Self>,
        socket: ErasedSocket<P, C, AnySide>,
        mut rx_buf: RxRegion<C>,
        held: usize,
        tx: TxRegion<C>,
        kind: impl FnOnce(&mut MaybeUninit<FlowKind<P, C>>) -> &mut FlowKind<P, C>,
    ) -> &mut Self {
        // A field added to the driver and not written below would be read uninitialised. This
        // names every field with no `..`, so adding one without naming it here (and so without
        // writing it below) does not compile.
        let _every_field_is_written = |driver: &Self| {
            let Self {
                socket: _,
                rx: _,
                tx: _,
                error: _,
                kind: _,
                #[cfg(feature = "transport-lowlatency")]
                    lean: _,
                #[cfg(feature = "link-interfaces")]
                    subject: _,
            } = driver;
        };
        let at = place.as_mut_ptr();
        // SAFETY: the field lies in the place, aligned for it and this call's alone, and is lent
        // once as the uninitialised place of its type; it is read as written from here on.
        let kind: &FlowKind<P, C> = kind(unsafe {
            &mut *core::ptr::addr_of_mut!((*at).kind).cast::<MaybeUninit<FlowKind<P, C>>>()
        });
        // A place states the flows a link over it may be (`FlowKind`): a link of a flow the place
        // carries none of was refused where its kind was made.
        let (framing, lent) = match kind {
            FlowKind::Stream(state) => (Some(&P::Streams::held(state).framing), 0),
            // SAFETY: a link of a datagram socket's kind is made over one alone.
            FlowKind::Datagram(_) => (
                None,
                unsafe { socket.as_side::<DatagramSide>() }.lent_capacity(),
            ),
        };
        // A socket that lends each datagram where it queued it is read there, so the link keeps
        // no receive memory: a buffer a stack handed it goes back to where it came from here.
        if lent != 0 {
            rx_buf = RxRegion::absent();
        }
        // SAFETY: a link of a stream's kind is made over a stream or a serial line; a datagram
        // socket's is made over one alone (`Self::with_peer_in`), and is not read as a stream.
        let stream = framing.map(|_| unsafe { socket.as_side::<StreamSide>() });
        #[cfg(feature = "placed-reads")]
        let in_place = stream.is_some_and(|stream| stream.holds_its_input());
        #[cfg(feature = "link-interfaces")]
        let subject = match kind {
            FlowKind::Stream(_) => stream.zip(framing).and_then(|(socket, framing)| {
                framing.made_subject(socket.ends(), |address, each| {
                    socket.interfaces_of(address, each)
                })
            }),
            // SAFETY: as above.
            FlowKind::Datagram(peer) => {
                Some(P::Datagrams::held(peer).subject(unsafe { socket.as_side() }))
            }
        };
        // A secure channel's peer is named by its certificate, which the subject carries for a
        // rule narrowed by `cert_common_names` and for the link's facts, as upstream's TLS link
        // reports it (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @
        // `let auth_identifier = get_server_cert_common_name(tls_conn)?;`).
        #[cfg(all(
            feature = "peer-cert-names",
            feature = "secure-stream",
            feature = "alloc",
            not(feature = "session-slot")
        ))]
        let subject = subject.map(|mut subject| {
            // The stream refused a certificate whose name is past the bound where it opened, so
            // the name it reads is held whole.
            let Some(socket) = stream else {
                return subject;
            };
            socket.peer_common_name(&mut |name| {
                subject.cert_common_name =
                    wz_session_core::credential_identity::held_common_name(name).ok();
            });
            subject
        });
        let _ = stream;
        // The batch a link reads where its socket lends it is the longest datagram it holds whole.
        let rx_len = if lent != 0 { lent } else { rx_buf.capacity() };
        // SAFETY: `at` is the place, aligned for the driver and this call's alone; each field is
        // written once, in place, and then the driver is whole.
        unsafe {
            core::ptr::addr_of_mut!((*at).socket).write(socket);
            core::ptr::addr_of_mut!((*at).rx).write(RxHalf {
                reading: RefCell::new(Reading {
                    buf: rx_buf,
                    // SAFETY: the socket came here by value and lies in the link's own field from
                    // here to its drop, read there by the link alone, with this right.
                    right: ReadRight::of_one_socket(),
                }),
                len: Cell::new(rx_len_word(rx_len)),
                #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
                pool: Cell::new(None),
                held: Cell::new(held.min(rx_len)),
                spent: Cell::new(0),
                behind: Cell::new(Behind::Unread),
                #[cfg(test)]
                moved: Cell::new(0),
                #[cfg(test)]
                fronts: Cell::new(0),
                #[cfg(test)]
                moves: Cell::new(0),
                #[cfg(test)]
                switches: Cell::new(0),
                out: Cell::new(false),
                #[cfg(feature = "placed-reads")]
                place: Cell::new(None),
                #[cfg(feature = "placed-reads")]
                in_place,
                owner_waits: false,
                #[cfg(feature = "keeps-rest")]
                aside: Cell::new(false),
            });
            core::ptr::addr_of_mut!((*at).tx).write(TxHalf::new(tx));
            #[cfg(feature = "keeps-rest")]
            core::ptr::addr_of_mut!((*at).error).write(FirstError::none());
            #[cfg(not(feature = "keeps-rest"))]
            core::ptr::addr_of_mut!((*at).error).write(FirstError::stating(StateBesideRoom::new()));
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
        self.rx.owner_waits = match self.datagram() {
            Some(_) => self.datagram_socket().input_wait().is_some(),
            None => self.stream_socket().input_wait().is_some(),
        };
    }

    /// Whether the link reads a handshake message longer than its buffer through, the extensions
    /// its session does not run passed over ([`HandshakeSieve`]), or ends on it as zenoh-pico's
    /// link does: the `handshake-sieve` policy of the session its stack serves, set where the
    /// stack makes the link. A link set by no stack reads it through.
    #[cfg(feature = "handshake-sieve")]
    pub fn read_handshakes_through(&mut self, through: bool) {
        if let FlowKind::Stream(state) = &mut self.kind {
            P::Streams::held_mut(state).reads_through = through;
        }
    }

    /// Whether the link's owner waits on its stream, so its loop does not: as the link was set
    /// when it was made (`wait_by_owner`).
    fn owner_waits_input(&self) -> bool {
        self.rx.owner_waits
    }

    /// What the link keeps of its stream, where it is over one: none for a datagram socket's
    /// link, and none built where the place holds no stream (`PlacedSockets::Streams`).
    #[inline(always)]
    fn stream(&self) -> Option<&StreamState<C>> {
        match &self.kind {
            FlowKind::Stream(state) => Some(P::Streams::held(state)),
            FlowKind::Datagram(_) => None,
        }
    }

    /// How the link's units lie ([`Framing`]).
    #[inline(always)]
    fn framing(&self) -> Framing<'_> {
        match self.stream() {
            Some(state) => Framing::Stream(&state.framing),
            None => Framing::Datagram,
        }
    }

    /// The handshake message the link reads through, where it is over a stream.
    #[cfg(feature = "handshake-sieve")]
    #[inline(always)]
    fn through(&self) -> Option<&ReadingThrough> {
        self.stream().map(|state| &state.through)
    }

    /// Whether the link reads a handshake message through now.
    #[cfg(feature = "handshake-sieve")]
    #[inline(always)]
    fn reading_through(&self) -> bool {
        self.through().is_some_and(ReadingThrough::is_on)
    }

    /// The link's socket read as the stream or serial line it is: asked only of a link its
    /// kind does not say is a datagram socket's, so the type the place names for streams is
    /// read with no table between.
    #[inline(always)]
    fn stream_socket(&self) -> &ErasedSocket<P, C, StreamSide> {
        debug_assert!(self.datagram().is_none());
        // SAFETY: asked only of a link not of a datagram socket's kind, which its maker made
        // over a stream or a serial line (`Self::erased_in`).
        unsafe { self.socket.as_side() }
    }

    /// The failure the socket reported first, if it has failed: the one that ended a stream's
    /// link, and a datagram socket's first failure that ended its link.
    pub fn error(&self) -> Option<SocketFault> {
        self.error.get()
    }

    /// The link is gone, for `cause`, or for the failure the stream reported first when it
    /// reported one (a write that failed before the receive read the stream's end), unless the
    /// receive then read why its peer ended the secure channel
    /// ([`LostCause::said_by_channel`]); the first cause is the one kept. A datagram link has no end of its own: its loss is its socket's failure,
    /// read off what it kept (`Self::lost`). `part` is what the link held of a unit whose rest its
    /// stream ended before (`LostCause::inside`).
    /// Out of line: every way a link ends comes here, one body for all of them.
    #[inline(never)]
    fn end_with(&self, cause: LostCause, part: UnitPart) {
        if let Some(state) = self.stream() {
            let cause = match self.error.get() {
                Some(first) if !cause.said_by_channel() => first.cause(),
                _ => cause,
            };
            state.lost.end(cause.inside(part));
        }
    }

    /// The stream read as ended: a writer inside its call is waited for, which keeps what it met
    /// (`Self::fail`) before the link ends. A stack tells a reset to whichever of a write and a read
    /// asks first, and the other finds an end or a pipe that broke.
    #[cfg(feature = "keeps-rest")]
    #[cold]
    fn past_a_write_under_way(&self) {
        drop(self.tx.hold());
    }

    /// [`Self::end_with`] of a link that ends between two units, or not at its stream's end.
    #[inline(always)]
    fn end(&self, cause: LostCause) {
        self.end_with(cause, UnitPart::NONE);
    }

    /// Whether the link is gone: a stream's link once it ended. A datagram link is never gone of
    /// itself.
    fn gone(&self) -> bool {
        self.stream().is_some_and(|state| state.lost.gone())
    }

    /// Whether the link writes nothing more: it is gone, or its socket failed a write or a read.
    fn unwritable(&self) -> bool {
        self.gone() || self.error.held()
    }

    /// Whether the link takes no frame of `len` bytes at `priority`: it writes nothing more, but for
    /// the session's Close ([`is_close`]), where the link ended by what it read, a unit it could not
    /// or the end of what its peer sends: the peer may read still, and is told of the end
    /// (`LostCause::may_tell_peer`).
    #[inline(always)]
    fn refuses(&self, priority: Priority, len: usize) -> bool {
        self.unwritable() && !(is_close(priority, len) && self.takes_close())
    }

    /// Whether a link that writes nothing more takes its session's Close all the same
    /// ([`Self::refuses`]): none behind the rest of a frame, which the peer would read it as.
    #[cold]
    fn takes_close(&self) -> bool {
        !self.error.held()
            && !self.rest_leads()
            && self
                .stream()
                .and_then(|state| state.lost.get())
                .is_some_and(LostCause::ended_by_reading)
    }

    /// Whether the next receive takes input without a wait for the stream: a whole batch in the
    /// buffer, which needs no read, or a stack the last read left more in: that read filled the
    /// room it was given, so the stream may hold the rest of what its peer sent, which the next
    /// receive reads at once, whether or not the buffer still holds a part of it (a pooled buffer
    /// spent to its end goes back to its pool, and the next receive takes one again). A read short
    /// of its room, or one that finds nothing, says the stack held no more, so a wait follows it.
    fn input_held(&self) -> bool {
        if self.datagram().is_some() {
            return self.datagram_held();
        }
        // A read posted into the buffer that completed holds its bytes there, unread by the link.
        if self.stream_socket().completes_into_buffer()
            && self.stream_socket().posted_read() == PostedRead::Done
        {
            return true;
        }
        let held = match self.rx.behind.get() {
            Behind::Whole | Behind::WholeMore | Behind::PartMore => true,
            Behind::Unread | Behind::Part | Behind::PartCame => false,
        };
        held || self.stream_holds_unread()
    }

    /// Whether the stream holds input unread (`StreamSocket::holds_unread`) the link can read
    /// now, whoever waits for the link's input: what the link says it holds is what a step's
    /// report is due by as well as what a wait is passed over for. A link whose pool is dry reads
    /// none of it until a buffer comes back (`Self::waits_for_buffer`).
    #[cfg(all(
        any(feature = "secure-stream", feature = "app-link"),
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    fn stream_holds_unread(&self) -> bool {
        self.reads_unread(self.stream_socket().holds_unread())
    }

    /// Whether the link can read now what its stream says it holds `unread`
    /// ([`Self::stream_holds_unread`]).
    #[cfg(all(
        any(feature = "secure-stream", feature = "app-link"),
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    #[inline(always)]
    fn reads_unread(&self, unread: bool) -> bool {
        // The stream first: a plain socket holds none, and its link's buffer is not asked.
        unread && !self.reads_none()
    }

    /// Never, as [`Self::stream_holds_unread`] of the same build.
    #[cfg(all(
        feature = "placed-reads",
        not(all(
            any(feature = "secure-stream", feature = "app-link"),
            feature = "alloc",
            not(feature = "session-slot")
        ))
    ))]
    #[inline(always)]
    fn reads_unread(&self, _unread: bool) -> bool {
        false
    }

    /// Never: the build links no stream that tells of input it holds.
    #[cfg(not(all(
        any(feature = "secure-stream", feature = "app-link"),
        feature = "alloc",
        not(feature = "session-slot")
    )))]
    #[inline(always)]
    fn stream_holds_unread(&self) -> bool {
        false
    }

    /// Whether the link's stream holds its input in places of its own, where the receive reads it
    /// (`RxHalf::in_place`).
    #[inline(always)]
    fn reads_in_place(&self) -> bool {
        #[cfg(feature = "placed-reads")]
        {
            self.rx.in_place
        }
        #[cfg(not(feature = "placed-reads"))]
        {
            false
        }
    }

    /// Whether the link's last read found its pool dry and it is dry still: it reads nothing its
    /// socket holds until a buffer comes back.
    fn starved(&self) -> bool {
        self.rx
            .reading
            .try_borrow()
            .is_ok_and(|reading| reading.buf.starved())
    }

    /// Whether the link's next receive reads nothing its socket holds: its pool is dry, or a store
    /// keeps what comes before that (`Self::take_back`).
    fn reads_none(&self) -> bool {
        #[cfg(feature = "keeps-rest")]
        if self.rx.aside.get() {
            return true;
        }
        self.starved()
    }

    /// Read the stream into `room`, the buffer behind the part of a batch the link holds, as its
    /// stack reads: what is queued now, or, for a stream whose reads complete into the buffer, a
    /// read posted there and taken once it completed. A buffer of a pool (`pooled`) is read in
    /// the call: a read posted into it would keep it the link's for as long as its peer is quiet,
    /// so a pool smaller than its links would leave the rest none to read their peers with.
    ///
    /// A datagram link reads the next datagram its binding admits, into a buffer that holds
    /// nothing of its own (`StreamFraming::front`); a failure is kept for the link to report and
    /// reads as nothing queued, the link's end read from it once a step finds nothing more
    /// ([`Self::lost`]).
    #[inline(always)]
    fn read_room(
        &self,
        right: ReadRight<'_>,
        room: &mut [u8],
        pooled: bool,
    ) -> Result<Option<usize>, SocketFault> {
        // What a store keeps of the link goes before what its socket holds. A callback may have had it
        // keep some while the walk that asks went on (`Self::read_aside`).
        #[cfg(feature = "keeps-rest")]
        if self.rx.aside.get() {
            cold_path();
            return Ok(None);
        }
        if let Some(peer) = self.datagram() {
            return Ok(self
                .next_admitted(peer, right, room, pooled)
                .unwrap_or_else(|fault| {
                    self.receive_failed(fault);
                    None
                }));
        }
        self.read_stream(right, room, pooled)
    }

    /// Read what the stream holds into `room`, a buffer of a pool (`pooled`) or a place that outlasts no
    /// call in the call itself, and one of the link's own as its stack reads (`Self::read_room`).
    #[inline(always)]
    fn read_stream(
        &self,
        right: ReadRight<'_>,
        room: &mut [u8],
        pooled: bool,
    ) -> Result<Option<usize>, SocketFault> {
        if self.stream_socket().completes_into_buffer() && !pooled {
            // SAFETY: a read is posted only here, into a buffer of the link's own, which it never
            // gives back: by the receive's read for the rest of a batch, after the part was moved
            // to the front of the buffer, and the receive then ends on that part
            // with nothing spent before it; so the next receive goes straight to this read again,
            // moves nothing (nothing lies before the part) and hands it the same room of the same
            // buffer (its end fixed by the part, `Self::room_end`), which it does not lend, since
            // no batch lies in it. And by the reader of a close (`Self::read_answer`), behind the last
            // receive, which hands it the room of the read it found posted, and that room at each
            // turn. The receive
            // buffer is dropped after the stream (the field order of `StreamFlow`), and the
            // stack that made the link lent a buffer that lies apart from it
            // (`StreamSocket::COMPLETES_INTO_BUFFER`).
            unsafe { self.stream_socket().read_posted_by(right, room) }
        } else {
            self.stream_socket().try_read_by(right, room)
        }
    }

    /// Read the stream into `room` for a send that waits (`Self::look_ahead`), with no read left
    /// posted there: the one the receive posted (`Self::read_room`), where it completed, and what
    /// is queued now where none is posted.
    fn read_ended(
        &self,
        right: ReadRight<'_>,
        room: &mut [u8],
    ) -> Result<Option<usize>, SocketFault> {
        let socket = self.stream_socket();
        if matches!(socket.posted_read(), PostedRead::Done) {
            // SAFETY: the read posted (`Self::read_room`) completed, so this takes it and posts
            // none, in the room that read was given: the link's own buffer from the part it holds,
            // which nothing moved since, as a read is posted with nothing spent before the part.
            unsafe { socket.read_posted_by(right, room) }
        } else {
            socket.try_read_by(right, room)
        }
    }

    /// Where the room a read for the rest of the batch `bytes[..held]` is part of ends. A link
    /// whose buffer is a pool's reads no further than the end of that batch's unit, or of the
    /// head that says where the unit ends (`StreamFraming::unit_end`), as zenoh-pico reads
    /// the rest of a peer's batch into a buffer of the batch's length
    /// (`vendor/zenoh-pico/src/transport/unicast/read.c` @
    /// `read_size = _z_link_socket_recv_zbuf(ztu->_common._link, &peer->flow_buff, peer->_socket);`):
    /// read on into the next batch, a link whose peer keeps sending would end every read inside a
    /// batch and hold its buffer for as long as its peer sends, while a link of the pool that
    /// holds none reads nothing and its peer's sends wait. Bounded, the buffer holds whole batches
    /// once the read completes the part, and goes back once they are handed over. A buffer that
    /// holds nothing yet, and one of the link's own, is read to its end. The end is fixed by
    /// `held`, the part's bytes and what the front answered them with (`need`) alone, so a read
    /// posted into the room is handed the same room again while the part waits for it.
    #[inline(always)]
    fn room_end(&self, bytes: &[u8], held: usize, need: usize, pooled: bool) -> usize {
        // A unit read through is read to its end and no further: the bytes behind it are the next
        // unit's, which the sieve would take for its own.
        // The receive moved the unit to the front of the buffer before it reads for the rest.
        #[cfg(feature = "handshake-sieve")]
        if self.reading_through() {
            cold_path();
            return self.room_through(bytes, held);
        }
        // Only the batch the front answered lies in no place whole: what follows it is read where
        // it lies.
        if PLACED_READS && self.reads_in_place() {
            return need.min(bytes.len());
        }
        #[cfg(feature = "session-unicast-accept")]
        if pooled && held > 0 {
            let part = bytes.get(..held).unwrap_or_default();
            if let Some(end) = self.framing().unit_end(part, need) {
                return end.min(bytes.len());
            }
        }
        #[cfg(not(feature = "session-unicast-accept"))]
        let _ = (held, need, pooled);
        bytes.len()
    }

    /// The next whole batch where the buffer holds it, the socket read until there is one or nothing
    /// more is queued; `None` when there is none. An empty batch is one, whose session says what it
    /// comes to: nothing of an open session, and no message of a handshake. The batch stays
    /// where it lies until the next receive, which its session's hold of it keeps off
    /// (`Self::unit_over`): the bytes behind it are moved to the front only when the stream must be
    /// read for the rest of a batch,
    /// as zenoh-pico compacts its buffer only before such a read
    /// (`vendor/zenoh-pico/src/transport/unicast/read.c` @
    /// `_z_zbuf_set_rpos(&ztu->_common._zbuf, _z_zbuf_get_rpos(&ztu->_common._zbuf) - _Z_MSG_LEN_ENC_SIZE);`).
    ///
    /// A stream that holds its input in places of its own is read here for the batch cut at a place's
    /// end alone (`Self::receive_placed`): the buffer then holds that batch and nothing behind it.
    /// `cut` is what the front of that batch needs, and 0 where none was read.
    // Out of line: the session's turn reaches it through one arm of the link's tag, and the copy
    // the compiler inlines there is larger than this body and a call (measured on the twin and
    // the client, size ledger, about 700 B each).
    #[inline(never)]
    fn receive(&self, #[cfg(feature = "placed-reads")] cut: usize) -> Option<HeldUnit> {
        // The arms said cold (`cold_path`) lie behind the body, so that the lines a common turn
        // passes hold the code it runs: an arm's place in the text costs the turn that does not
        // take it a line or a part of one.
        //
        // A socket that lends each datagram where it queued it is read there, with no buffer.
        if let Some(peer) = self.datagram() {
            if self.datagram_socket().lends_in_place() {
                return self.receive_lent(peer);
            }
        }
        if self.gone() {
            cold_path();
            return None;
        }
        let Ok(mut reading) = self.rx.reading.try_borrow_mut() else {
            cold_path();
            return None;
        };
        let Reading { buf, right } = &mut *reading;
        // A link of a pool that holds no buffer and finds none free reads nothing: what its peer
        // sent waits in the stack (`SessionDatagramLink::waits_for_buffer`).
        // The count of the buffer's holders is read beside its bytes, so a payload that shares the
        // buffer is seen where the link would write below where it has read to; only a buffer of a
        // pool counts its holders.
        let Some((mut bytes, mut holders)) = buf.bytes_watched() else {
            cold_path();
            return None;
        };
        let pooled = holders.is_some();
        let mut start = self.rx.spent.get();
        let mut held = self.rx.held.get();
        // Whether the stack may hold more than the buffer took, as the last read left it
        // (`Behind`), until this receive's own read says.
        let mut more = self.rx.behind.get().more();
        // A link whose end awaits the answer to its opening request reads it first, where its
        // frames will lie; nothing is handed over until it upgraded the connection.
        #[cfg(feature = "ws")]
        if self.framing().opening() && !self.open(right.lend(), bytes, &mut held, pooled) {
            self.rx.held.set(held);
            return None;
        }
        // The front is read at the end of a turn, so a receive starts as past a unit of no bytes. A
        // flag the first turn clears instead, false from the second turn on, has the compiler copy
        // the whole loop for the first.
        #[cfg(not(feature = "placed-reads"))]
        let mut unit = Front::Skip(0);
        #[cfg(feature = "placed-reads")]
        let mut unit = match cut {
            0 => Front::Skip(0),
            need => Front::Partial { need },
        };
        // What a unit refused below ends the link for.
        let mut refusal = LostCause::Unreadable;
        // The loop ends with the front it read last, or none where the next receive reads it again.
        let last = loop {
            match unit {
                Front::Skip(used) => start = start.wrapping_add(used),
                Front::Batch { at, len, used } => {
                    let body = start.wrapping_add(at);
                    let batch = bytes.get(body..body.wrapping_add(len)).unwrap_or_default();
                    self.rx.spent.set(start);
                    self.rx.held.set(held);
                    // What lies behind it is read once the session is done with it.
                    self.rx
                        .behind
                        .set(if more { Behind::PartMore } else { Behind::Part });
                    self.rx.out.set(true);
                    // SAFETY: the batch lies in the link's own receive buffer, which a receive
                    // alone writes, and none runs while the session holds a unit
                    // (`Self::next_unit`).
                    return Some(unsafe { HeldUnit::at(batch, used) });
                }
                // A handshake message longer than the buffer is read through, what the session
                // does not run passed over; any other unit is answered as the framing answers a
                // unit it cannot read. A link its session has shaped is past its handshake, so
                // there the length alone says it, with no byte of the unit waited for.
                #[cfg(feature = "handshake-sieve")]
                Front::TooLong
                    if self
                        .stream()
                        .is_some_and(|state| state.reads_through && state.close_wait_us() == 0) =>
                {
                    cold_path();
                    match self.through_from(bytes, start, held) {
                        Ok(now) => held = now,
                        Err(answer) => {
                            unit = answer;
                            continue;
                        }
                    }
                }
                // Without the sieve, or on a link its session keeps from reading through, a
                // handshake message longer than the buffer is answered as any such unit is: the
                // link ends, as zenoh-pico refuses a length its buffer cannot take
                // (`vendor/zenoh-pico/src/transport/common/rx.c` @
                // `return _Z_ERR_TRANSPORT_NO_SPACE;`), or the line's bytes are passed over.
                Front::TooLong => {
                    cold_path();
                    unit = self.framing().unreadable(held.wrapping_sub(start));
                    continue;
                }
                // The peer's end inside the framing is answered as the framing answers it, with
                // what the link owes written first, and the link ends.
                // A send that holds the send half now writes what is owed itself.
                Front::Closed => {
                    cold_path();
                    wz_session_core::diag_debug!(
                        target: wz_session_core::diag::LINK_TARGET,
                        "closed-by-peer decided at the framing: its peer's end among {held} bytes"
                    );
                    self.write_rest_last();
                    self.end(LostCause::PeerClosed);
                    break None;
                }
                // A unit this end cannot read ends the link by this end's refusal, with what the
                // link owes written first as for the peer's end: the link still carries bytes, so
                // the session's `loss-close` policy may have a Close tell the peer why.
                Front::Refused => {
                    cold_path();
                    self.write_rest_last();
                    self.end(refusal);
                    break None;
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
                        let shared = holders.is_some_and(|count| {
                            count.get(core::sync::atomic::Ordering::Acquire) > 1
                        });
                        if shared {
                            cold_path();
                            (bytes, holders) = match buf.leave(start, held) {
                                Some(view) => view,
                                None => break None,
                            };
                            #[cfg(test)]
                            self.rx.switches.set(self.rx.switches.get() + 1);
                        }
                        // A buffer handed over whole has nothing behind its spent bytes, and
                        // starts over at its front with no move: what a stream that cuts its
                        // batches where they end finds at every read.
                        if !shared && start < held {
                            cold_path();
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
                    let room = self.room_end(bytes, held, need, pooled);
                    let asked = room.saturating_sub(held);
                    // A read of no room reads no bytes, as one at the peer's end does. No part
                    // that needs more leaves none unless what the link counts of its buffer is
                    // wrong: that is this end's failure to read, and told as one.
                    if asked == 0 {
                        cold_path();
                        refusal = LostCause::found(LinkCauseKind::BrokenState, refusal);
                        unit = Front::Refused;
                        continue;
                    }
                    match self.read_room(
                        right.lend(),
                        bytes.get_mut(held..room).unwrap_or_default(),
                        pooled,
                    ) {
                        Ok(Some(0)) => {
                            cold_path();
                            wz_session_core::diag_debug!(
                                target: wz_session_core::diag::LINK_TARGET,
                                "closed-by-peer decided at the receive's read: 0 bytes into a room \
                                 of {asked}, {held} held of a part that needs {need}"
                            );
                            let part = UnitPart::held(held.wrapping_sub(start));
                            #[cfg(feature = "keeps-rest")]
                            self.past_a_write_under_way();
                            self.end_with(LostCause::PeerClosed, part);
                            break None;
                        }
                        // A read fills at most the room after `held`.
                        Ok(Some(n)) => {
                            held = held.wrapping_add(n);
                            // A datagram or a record says nothing of those behind it, a read alone
                            // does.
                            more = n == asked
                                || self.datagram().is_some()
                                || self.stream_socket().reads_records();
                            #[cfg(feature = "handshake-sieve")]
                            if self.reading_through() {
                                cold_path();
                                unit = self.read_through(bytes, start, &mut held, true);
                                continue;
                            }
                        }
                        // Nothing was added to the part of a batch the front found, or the read
                        // failed. A stream that failed a write has handed over all it holds, and
                        // the link ends for its first failure, as it does for a failed read. What a
                        // store keeps of it is handed over before.
                        read => {
                            more = false;
                            if let Err(e) = read {
                                cold_path();
                                self.error.set(e);
                            }
                            let Some(first) = self.error.get() else {
                                break Some(unit);
                            };
                            cold_path();
                            #[cfg(feature = "keeps-rest")]
                            if self.rx.aside.get() {
                                break Some(unit);
                            }
                            let cause = first.cause();
                            #[cfg(feature = "call-cause")]
                            let cause = read.err().map_or(cause, SocketFault::cause);
                            let part = UnitPart::held(held.wrapping_sub(start));
                            self.end_with(cause, part);
                            break None;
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
            unit = self.front_of(bytes, start, held, true);
        };
        // The part of a unit grew past the one the last receive left.
        let part = self.rx.held.get().wrapping_sub(self.rx.spent.get());
        let came = held.wrapping_sub(start) > part;
        // Nothing of the link's own is left in the buffer, no part of a batch: a pooled buffer goes
        // back for any link to read into. The facts of a part of a batch are
        // this link's (`held`, `spent`), so its buffer stays its own while one is there; no read
        // is posted into it (`Self::read_room`).
        if pooled && start == held {
            start = 0;
            held = 0;
            buf.idle();
        }
        self.rx.spent.set(start);
        self.rx.held.set(held);
        self.rx.behind.set(match last {
            // The last read of a receive that ends on a part found nothing, so `more` is not lost.
            Some(Front::Partial { .. }) if came => Behind::PartCame,
            _ => Behind::after(last, more),
        });
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        self.keep_pool(buf);
        None
    }

    /// [`Self::receive`] of a stream that holds its input in places of its own
    /// (`StreamSocket::hold_input`), nothing of it in the buffer: the next whole batch where it
    /// lies, its place the link's until the session is done with it (`Self::unit_over`). What does
    /// not lie whole in its place, a batch cut at the place's end or a unit the framing reads no
    /// batch in, is the buffer's to take, and `receive` reads it from there; with no buffer free it
    /// stays in its place, for the next receive.
    // Apart from `receive`, which asks at each step what only a buffer has: a count of its holders,
    // a front to move to, room to read into.
    #[cfg(feature = "placed-reads")]
    #[inline(never)]
    fn receive_placed(&self) -> Option<HeldUnit> {
        if self.gone() {
            cold_path();
            return None;
        }
        let Ok(mut reading) = self.rx.reading.try_borrow_mut() else {
            cold_path();
            return None;
        };
        // What the link holds yet, read on in from the batch behind the last one.
        let place = self.rx.place.take();
        let reads_on = place.is_some();
        let (mut bytes, mut start): (&mut [u8], usize) = match place {
            // SAFETY: the link holds the place still, its first `held` bytes as the stream wrote
            // them, and the session is done with what it was handed of it.
            Some(place) => (
                unsafe { NonNull::slice_from_raw_parts(place.0, self.rx.held.get()).as_mut() },
                self.rx.spent.get(),
            ),
            None => (Default::default(), 0),
        };
        self.rx.spent.set(0);
        self.rx.held.set(0);
        loop {
            let held = bytes.len();
            match self.front_of(bytes, start, held, true) {
                Front::Skip(used) => start = start.wrapping_add(used),
                Front::Batch { at, len, used } => {
                    let body = start.wrapping_add(at);
                    let batch = bytes.get(body..body.wrapping_add(len)).unwrap_or_default();
                    // SAFETY: the place is the link's until `unit_over` lets go of it, and the
                    // stream writes over none it has not back.
                    let unit = unsafe { HeldUnit::at(batch, used) };
                    self.rx.spent.set(start);
                    self.rx.held.set(held);
                    self.rx
                        .place
                        .set(Some(UnitPlace(NonNull::from(bytes).cast())));
                    self.rx.out.set(true);
                    return Some(unit);
                }
                Front::Partial { .. } if start == held => {
                    // Read to its end.
                    if held > 0 {
                        self.stream_socket().let_go_input(held);
                    }
                    start = 0;
                    let ended = match self.stream_socket().hold_input(reading.right.lend()) {
                        Ok(Some(input)) => {
                            // SAFETY: let go of before the next hold alone, here or as the session
                            // is done with a unit of it, and `bytes` is not reached past either:
                            // the next hold writes it anew.
                            bytes = unsafe { input.bytes() };
                            if !bytes.is_empty() {
                                continue;
                            }
                            wz_session_core::diag_debug!(
                                target: wz_session_core::diag::LINK_TARGET,
                                "closed-by-peer decided at the receive's hold: no bytes of it left"
                            );
                            #[cfg(feature = "keeps-rest")]
                            self.past_a_write_under_way();
                            Some(LostCause::PeerClosed)
                        }
                        // A stream that failed a write has handed over all it holds.
                        Ok(None) => self.error.get().map(|first| first.cause()),
                        Err(error) => {
                            self.error.set(error);
                            Some(error.cause())
                        }
                    };
                    self.rx.behind.set(match ended {
                        Some(_) => Behind::Unread,
                        None => Behind::Part,
                    });
                    if let Some(cause) = ended {
                        cold_path();
                        self.end(cause);
                    }
                    return None;
                }
                cut => {
                    let more = self.stream_socket().let_go_input(start);
                    self.rx.behind.set(Behind::Unread);
                    drop(reading);
                    // The place of a session that reads on ends here: the rest of the batch is taken
                    // now where the stream has it, by a later receive else.
                    if reads_on && !self.reads_unread(more) {
                        return None;
                    }
                    let need = match cut {
                        Front::Partial { need } => need,
                        // The buffer's front answers it again.
                        _ => STREAM_BATCH_LENGTH_BYTES,
                    };
                    return self.receive(need);
                }
            }
        }
    }

    /// The next unit of the link's input, where the link holds it until the session is done with it
    /// ([`Self::unit_over`]); `None` while the session holds one, and where there is none.
    pub(crate) fn next_unit(&self) -> Option<HeldUnit> {
        if self.rx.out.get() {
            cold_path();
            return None;
        }
        #[cfg(feature = "placed-reads")]
        if self.reads_in_place() && self.rx.spent.get() == self.rx.held.get() {
            return self.receive_placed();
        }
        self.receive(
            #[cfg(feature = "placed-reads")]
            0,
        )
    }

    /// The session is done with `unit`, the one it was handed last (`Self::next_unit`), and the link
    /// passes over it or keeps it as `after` says: whether it holds input the next receive takes with
    /// no wait.
    ///
    /// The front is read once more, only to say what lies behind the unit. A pooled buffer that
    /// holds nothing past it goes back for any link to read into, and a place of the stream's own is
    /// the stream's again.
    // Out of line, as `receive` is.
    #[inline(never)]
    pub(crate) fn unit_over(&self, unit: HeldUnit, after: AfterUnit) -> bool {
        self.rx.out.set(false);
        if self.datagram().is_some() && self.datagram_socket().lends_in_place() {
            self.lent_over(after);
            return self.input_held();
        }
        let mut start = self.rx.spent.get();
        let mut held = self.rx.held.get();
        if after != AfterUnit::Keep {
            start = start.wrapping_add(unit.used());
            self.unit_passed();
        }
        // Taken by nothing else: no receive ran while the session held the unit.
        let Ok(mut reading) = self.rx.reading.try_borrow_mut() else {
            cold_path();
            return false;
        };
        #[cfg(feature = "placed-reads")]
        let place = self.rx.place.take().map(|place| place.0);
        #[cfg(not(feature = "placed-reads"))]
        let place = None::<core::ptr::NonNull<u8>>;
        // No room was asked of a place, so none was read full: the stream itself tells of what it
        // holds past the place (`holds_unread`).
        let more = place.is_none() && self.rx.behind.get().more();
        let bytes = match place {
            // SAFETY: the link holds the place still, and the session is done with the unit in it.
            Some(place) => {
                Some(unsafe { core::ptr::NonNull::slice_from_raw_parts(place, held).as_mut() })
            }
            None => reading.buf.bytes(),
        };
        // What is read to its end holds nothing whose front is to be read.
        let last = bytes.map(|bytes| match start == held {
            true => Front::Partial { need: 0 },
            false => self.front_of(bytes, start, held, false),
        });
        self.rx.behind.set(Behind::after(last, more));
        let mut over = start == held;
        if place.is_some() {
            #[cfg(feature = "placed-reads")]
            self.stream_socket().let_go_input(start);
            over = true;
        } else if reading.buf.is_pooled() {
            if over {
                reading.buf.idle();
            }
        } else {
            over = false;
        }
        if over {
            start = 0;
            held = 0;
        }
        self.rx.spent.set(start);
        self.rx.held.set(held);
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        self.keep_pool(&mut reading.buf);
        drop(reading);
        self.input_held()
    }

    /// The session read the unit it was handed to its end.
    fn unit_passed(&self) {
        self.framing().passed();
        #[cfg(feature = "handshake-sieve")]
        if let Some(through) = self.through() {
            through.end();
        }
    }

    /// The session is done with `unit` and reads on (`SessionDatagramLink::unit_after`): the next one
    /// where the link holds input, and else whether it holds any. A place of the stream's own stays the
    /// link's while it holds more past the unit, the front there read once, as the next unit's.
    // The one body of a build that reads no place; of one that does, a batch that ends its place, as
    // most do, is let go of in the walk that read it, where a call and its answer through memory
    // would be paid per message, and `Self::unit_after_within` is the rest.
    #[cfg(feature = "placed-reads")]
    #[inline(always)]
    pub(crate) fn unit_after(&self, unit: HeldUnit, by: WalkedBy) -> Result<HeldUnit, bool> {
        let held = self.rx.held.get();
        if self.rx.place.get().is_none() || self.rx.spent.get().wrapping_add(unit.used()) != held {
            return self.unit_after_within(unit, by);
        }
        self.rx.out.set(false);
        self.unit_passed();
        self.rx.place.set(None);
        self.rx.spent.set(0);
        self.rx.held.set(0);
        self.rx.behind.set(Behind::Part);
        // The stream's answer to the let go stands for the walk's end too: what comes in behind it
        // is marked for the next one.
        if !self.reads_unread(self.stream_socket().let_go_input(held)) {
            return Err(false);
        }
        self.receive_placed().ok_or_else(|| self.none_after())
    }

    /// [`Self::unit_after`] of a unit that ends no place of the stream's: one with more of its place
    /// behind it, or one that lies in the link's buffer.
    #[cfg(feature = "placed-reads")]
    #[inline(never)]
    fn unit_after_within(&self, unit: HeldUnit, by: WalkedBy) -> Result<HeldUnit, bool> {
        if self.rx.place.get().is_some() && !self.gone() {
            self.rx.out.set(false);
            self.unit_passed();
            self.rx
                .spent
                .set(self.rx.spent.get().wrapping_add(unit.used()));
            return self.receive_placed().ok_or_else(|| self.none_after());
        }
        self.unit_after_read(unit, by)
    }

    /// [`Self::unit_after`] of a build whose streams hold no input in a place of their own.
    #[cfg(not(feature = "placed-reads"))]
    pub(crate) fn unit_after(&self, unit: HeldUnit, by: WalkedBy) -> Result<HeldUnit, bool> {
        self.unit_after_read(unit, by)
    }

    /// [`Self::unit_after`] of a unit read into the link's buffer, or lent by a socket of datagrams.
    /// What a datagram's socket holds behind it is left to the wait of a reader that waits on it next
    /// where the last looks found none (`Self::looks_behind`): the link then holds no input, as after
    /// a read that found none, and what is there ends that wait at once.
    #[inline(always)]
    fn unit_after_read(&self, unit: HeldUnit, by: WalkedBy) -> Result<HeldUnit, bool> {
        #[cfg(not(any(test, wz_readers_wait, feature = "session-unicast-accept")))]
        let _ = by;
        if !self.unit_over(unit, AfterUnit::Passed) {
            return Err(false);
        }
        // Another link of the pool waits for a buffer, and this one just gave its own back: what it
        // holds yet is its next turn's.
        #[cfg(feature = "session-unicast-accept")]
        if by.leaves_buffer() && self.gave_back() {
            cold_path();
            return Err(true);
        }
        #[cfg(any(test, wz_readers_wait))]
        if let Some(looks) = self.looks_behind(by) {
            let mut gate = looks.get();
            let next = if gate.due() {
                let next = self.next_unit();
                gate.looked(next.is_some());
                next
            } else {
                self.rx.behind.set(Behind::Part);
                None
            };
            looks.set(gate);
            return next.ok_or_else(|| self.none_after());
        }
        self.next_unit().ok_or_else(|| self.none_after())
    }

    /// Whether the link reads into a pool's buffers and holds none now.
    #[cfg(feature = "session-unicast-accept")]
    fn gave_back(&self) -> bool {
        !self.reads_in_place()
            && self
                .rx
                .reading
                .try_borrow()
                .is_ok_and(|reading| reading.buf.is_idle())
    }

    /// What a receive behind a unit that handed none says of the link: it holds input, or it ended
    /// in that receive, which its session is told of at the next one (`Self::next_unit` handing
    /// none, and `SessionDatagramLink::lost` why), so that one waits for nothing either.
    fn none_after(&self) -> bool {
        self.input_held() || self.gone()
    }

    /// What a read of the socket takes, where no receive holds it and the session no unit: a posted
    /// read made meanwhile would write over that unit.
    fn free_reading(&self) -> Option<core::cell::RefMut<'_, Reading<C>>> {
        if self.rx.out.get() {
            return None;
        }
        self.rx.reading.try_borrow_mut().ok()
    }

    /// Take the receive pool the session told the link to keep (`Self::shape_rx_pool`) where the
    /// buffer can be let go now: it is the link's own of its pipeline's (`RxRegion::kept`), no
    /// handshake message is read through it, no read is posted into it, and what it holds unread
    /// fits a buffer of the pool. The unread bytes go to the front of the pool's first buffer, and
    /// the buffer the handshake was read into is let go. Otherwise the pool waits for the end of a
    /// later receive, which reads the unread bytes down.
    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    fn keep_pool(&self, buf: &mut RxRegion<C>) {
        let Some((buffers, len)) = self.rx.pool.get() else {
            return;
        };
        let start = self.rx.spent.get();
        let held = self.rx.held.get();
        let unread = held.saturating_sub(start);
        let posted = self.stream_socket().completes_into_buffer()
            && self.stream_socket().posted_read() != PostedRead::None;
        #[cfg(feature = "handshake-sieve")]
        let sifting = self.reading_through();
        #[cfg(not(feature = "handshake-sieve"))]
        let sifting = false;
        if !buf.is_kept() || sifting || posted || unread > len {
            return;
        }
        let Some(mut kept) = RxRegion::kept(buffers, len) else {
            return;
        };
        let carried = buf.bytes().and_then(|bytes| bytes.get(start..held));
        if let (Some(part), Some(front)) = (
            carried,
            kept.bytes().and_then(|bytes| bytes.get_mut(..unread)),
        ) {
            front.copy_from_slice(part);
        }
        *buf = kept;
        self.rx.pool.set(None);
        self.rx.spent.set(0);
        self.rx.held.set(unread);
        self.rx.len.set(rx_len_word(len));
    }

    /// Read the answer to the opening request the framing awaits into `bytes`, the receive buffer,
    /// behind the `held` bytes read before, without waiting: `true` once it upgraded the
    /// connection, what followed its head moved to the front and counted in `held`, and what the
    /// link owes written behind it. A stream that ended or failed ends the link as the peer's end, and
    /// an answer that is not the upgrade asked for as an answer refused, where the build names one
    /// (`LinkCauseKind::AnswerRefused`), and as the peer's end else; one that does not fit the
    /// buffer, as this end's refusal (`LostCause::Unreadable`). Nothing was spent before the answer,
    /// so it lies at the front, and a read posted into the room behind it is handed the same room
    /// again;
    /// a buffer of a pool (`pooled`) is read in the call, as the rest of a batch is
    /// (`Self::read_room`).
    #[cfg(feature = "ws")]
    #[inline(never)]
    fn open(
        &self,
        mut right: ReadRight<'_>,
        bytes: &mut [u8],
        held: &mut usize,
        pooled: bool,
    ) -> bool {
        loop {
            match self.framing().open(bytes.get(..*held).unwrap_or_default()) {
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
                    wz_session_core::diag_debug!(
                        target: wz_session_core::diag::LINK_TARGET,
                        "the opening's end: its answer refused"
                    );
                    self.end(LostCause::found(
                        LinkCauseKind::AnswerRefused,
                        LostCause::PeerClosed,
                    ));
                    return false;
                }
                None => {}
            }
            // An answer longer than the buffer is one this end cannot read, not the peer's end.
            let room = bytes.get_mut(*held..).unwrap_or_default();
            if room.is_empty() {
                self.end(LostCause::Unreadable);
                return false;
            }
            let asked = room.len();
            match self.read_room(right.lend(), room, pooled) {
                Ok(Some(0)) => {
                    wz_session_core::diag_debug!(
                        target: wz_session_core::diag::LINK_TARGET,
                        "closed-by-peer decided at the opening's read: 0 bytes into a room of {asked}"
                    );
                    self.end_with(LostCause::PeerClosed, UnitPart::held(*held));
                    return false;
                }
                Ok(Some(n)) => *held = held.saturating_add(n),
                Ok(None) => return false,
                Err(e) => {
                    self.error.set(e);
                    self.end_with(e.cause(), UnitPart::held(*held));
                    return false;
                }
            }
        }
    }

    /// Start reading through the unit at `bytes[start..held]`, whose length passes the buffer, as
    /// a handshake message whose extensions the session does not run are passed over
    /// ([`Through`]): where what the buffer holds of it ends then. `Err` with what the receive
    /// answers a unit it cannot read through: one the framing says is no batch, one the sieve
    /// refuses, and any unit of a link that frames as the lean transport does. The buffer stays
    /// as long as it is: a peer's handshake is read in the memory the link holds.
    #[cfg(feature = "handshake-sieve")]
    fn through_from(&self, bytes: &mut [u8], start: usize, held: usize) -> Result<usize, Front> {
        let refused = self.framing().unreadable(held.saturating_sub(start));
        #[cfg(feature = "transport-lowlatency")]
        if self.is_lean() {
            return Err(refused);
        }
        let unit = bytes.get(start..held).ok_or(refused)?;
        let through = self.framing().through(unit, self.rx.len()).ok_or(refused)?;
        self.through_step(through, bytes, start, held)
    }

    /// Read on through the unit `through` reads, at `start`, the buffer holding it to `held`:
    /// the framing takes what it reads into the unit's bytes, the sieve what stays of them, and
    /// the bytes the framing has not read yet move up behind what stays. Where what the buffer
    /// holds of the unit ends then. `Err` with what the receive answers a unit the framing or
    /// the sieve refuses, and one whose rest the buffer has no room for.
    #[cfg(feature = "handshake-sieve")]
    fn through_step(
        &self,
        mut through: Through,
        bytes: &mut [u8],
        start: usize,
        held: usize,
    ) -> Result<usize, Front> {
        if let Some(sieve) = self.through() {
            sieve.end();
        }
        let len = held.saturating_sub(start);
        let room = bytes.len();
        let region = bytes
            .get_mut(start..)
            .ok_or_else(|| self.framing().unreadable(len))?;
        let at = through.at();
        let kept = usize::from(through.kept);
        let (out, tail) =
            self.framing()
                .unwrap(&mut through, region, len, at.saturating_add(kept))?;
        // The bytes behind those the framing read are the next unit's, which a refusal leaves.
        let refused = self.framing().unreadable(tail);
        let stays = through
            .sieve
            .take(region.get_mut(at..out).ok_or(refused)?, kept)
            .map_err(|_| refused)?;
        let to = at.saturating_add(stays);
        // The three places `copy_within` checks, decided here: a refusal and no panic.
        let part = region.get_mut(..len).ok_or(refused)?;
        if tail > part.len() || to > tail {
            return Err(refused);
        }
        part.copy_within(tail.., to);
        through.kept = u16::try_from(stays).map_err(|_| refused)?;
        let now = start
            .saturating_add(to)
            .saturating_add(len.saturating_sub(tail));
        let whole = through.ended();
        if (whole && !through.sieve.done()) || (!whole && now >= room) {
            return Err(refused);
        }
        if let Some(sieve) = self.through() {
            sieve.keep(through);
        }
        Ok(now)
    }

    /// Where the room a read fills ends while a unit is read through: at the unit's end, as the
    /// bytes behind it are the next unit's, which the sieve would take for its own. The receive
    /// moved the unit to the front of the buffer before it reads for the rest.
    // The arms of a unit read through are out of line and cold: the receive they were inlined into
    // is every message's, and only a handshake is read through.
    #[cfg(feature = "handshake-sieve")]
    #[cold]
    #[inline(never)]
    fn room_through(&self, bytes: &[u8], held: usize) -> usize {
        let owed = self
            .through()
            .and_then(ReadingThrough::unit)
            .map_or(1, |through| {
                let taken = through.at().saturating_add(usize::from(through.kept));
                through
                    .owed(bytes.get(taken..held).unwrap_or_default())
                    .max(1)
            });
        held.saturating_add(owed).min(bytes.len())
    }

    /// What was read of the unit read through, to `held`, taken into what stays of it, and the
    /// front it leaves, `held` moved to where what the buffer holds of it ends then.
    #[cfg(feature = "handshake-sieve")]
    #[cold]
    #[inline(never)]
    fn read_through(
        &self,
        bytes: &mut [u8],
        start: usize,
        held: &mut usize,
        consume: bool,
    ) -> Front {
        if let Some(through) = self.through().and_then(ReadingThrough::unit) {
            match self.through_step(through, bytes, start, *held) {
                Ok(now) => *held = now,
                Err(answer) => return answer,
            }
        }
        self.front_of(bytes, start, *held, consume)
    }

    /// The front of `held`, the bytes the buffer holds of the unit read through: the batch of what
    /// stays of it once the framing read it whole, and until then the part of one.
    #[cfg(feature = "handshake-sieve")]
    #[cold]
    #[inline(never)]
    fn front_through(&self, held: &[u8]) -> Front {
        let Some(through) = self.through().and_then(ReadingThrough::unit) else {
            return Front::Partial {
                need: held.len().saturating_add(1),
            };
        };
        let at = through.at();
        let kept = usize::from(through.kept);
        if through.ended() {
            Front::Batch {
                at,
                len: kept,
                used: at.saturating_add(kept),
            }
        } else {
            let tail = held.get(at.saturating_add(kept)..).unwrap_or_default();
            Front::Partial {
                need: held.len().saturating_add(through.owed(tail).max(1)),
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
        #[cfg(feature = "handshake-sieve")]
        if self.reading_through() {
            cold_path();
            return self.front_through(held);
        }
        #[cfg(feature = "transport-lowlatency")]
        if self.is_lean() {
            return front_lean(held, self.rx.len());
        }
        self.framing().front(held, self.rx.len(), consume)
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
        self.framing().headroom()
    }

    /// [`StreamFraming::sealed_room`], at the lean transport's, which seals a batch where it
    /// lies, once the link frames as it does.
    #[inline(always)]
    fn sealed_room(&self, batch: usize) -> usize {
        #[cfg(feature = "transport-lowlatency")]
        if self.is_lean() {
            return batch;
        }
        self.framing().sealed_room(batch)
    }

    /// [`StreamFraming::seal`], at the lean transport's length once the link frames as it does.
    #[inline(always)]
    fn seal(&self, slot: &mut [u8], start: usize, end: usize) -> Option<(usize, usize)> {
        #[cfg(feature = "transport-lowlatency")]
        if self.is_lean() {
            return seal_lean(slot.get_mut(..end)?, start).map(|from| (from, end));
        }
        self.framing().seal(slot, start, end)
    }

    /// Drop what was published unwritten, the link having ended, once a write the stream left
    /// standing on a record of it has ended ([`StreamSocket::end_posted_write`]): one that did not
    /// end keeps the records where they lie, for the stream's drop to end it first. What was
    /// dropped, which is none of those it keeps.
    fn discard(&self, tx: &TxHold<'_, C>) -> Unwritten {
        #[cfg(feature = "posted-writes")]
        if !self.stream_socket().end_posted_write() {
            return Unwritten::default();
        }
        tx.ring_moves().discard()
    }

    /// The stream failed a write with `error`: the link writes nothing more and what was published
    /// is dropped unwritten. The failure is kept and REPORTED, not swallowed, as the link's cause
    /// once its receive has read what the stream still holds (`Self::receive`).
    fn fail(&self, tx: &TxHold<'_, C>, error: SocketFault) {
        self.error.set(error);
        self.discard(tx);
    }

    /// Whether the link's socket failed a write and the link stands: its receive has yet to hand
    /// over what the stream holds and end it (`Self::receive`), or its session has yet to read a
    /// datagram link lost (`Self::lost`), whose socket tells its end to the send that meets it and
    /// to no wait. A failed read ends the link where it fails, so this is a write's failure.
    #[cfg(feature = "keeps-rest")]
    fn owes_its_end(&self) -> bool {
        self.error.held() && !self.gone()
    }

    // A sender that asks for room is answered past the frames the link promised
    // (`Self::try_reserve_rooms_for`): the ring has room for one frame more than those, once it wrote
    // what the stream takes now. The frames the session holds lent count as they lie, since a
    // promise is room on the ring and not a turn of the session's. Where nothing is promised, and
    // on a link that has ended, the question is the ring's alone.
    #[cfg(wz_room_promises)]
    fn room_past_promises(&self, tx: &TxHold<'_, C>, lane: TxLane) -> bool {
        let promised = tx.promised();
        if promised == 0 {
            return true;
        }
        self.write_owed(tx);
        self.unwritable()
            || tx
                .region()
                .has_room_for_frames(promised.saturating_add(1), lane)
    }
}

// The entries of the link this flow is a variant of (`crate::link_body::LinkBody`), which answers
// each call through them and is the one link type. An entry that is a branch and a call is inlined,
// through the body's entry, in the session's ask, so a lend, a wait for room and a hand-over are each
// one layer under that ask: the flow's own body. A body with one caller is inlined in it, and one
// with more is out of line, called by each.
impl<P: PlacedSockets, C: CellFlag> StreamFlow<P, C> {
    // The bytes are copied into a slot the link lends and sent as one, so a frame handed over as
    // bytes takes the steps of a lent one, and the stream's answer to it is a lent frame's. The
    // heap profile's link sends through its own type's slot entries instead
    // (`LinkBody::send_prioritized`).
    #[cfg(not(all(feature = "alloc", not(feature = "session-slot"))))]
    pub(crate) fn send_prioritized(
        &self,
        bytes: &[u8],
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        crate::link_storage::send_copied(self, bytes, reliability, priority)
    }

    #[cfg(test)]
    pub(crate) fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        crate::link_storage::send_copied(self, bytes, reliability, Priority::DEFAULT)
    }

    // The room is the link's own answer (`Self::room_for`), waited for within `wait`. Out of line: the
    // slot that answer may lend, which none of its callers asks for, lies in this frame and under
    // no send.
    #[inline(never)]
    pub(crate) fn wait_for_room(&self, priority: Priority, wait: RoomWait) -> RoomAnswer {
        if let Some(peer) = self.datagram() {
            return self.datagram_room(peer, wait);
        }
        self.room_for(false, TxLane::of(priority), wait).0
    }

    // The room and the slot are one take of the link's region, under its one hold: a slot of a
    // pool is not left free between the answer and the frame's acquire for another link to take.
    // A branch and a call, inlined in the body's entry, its one caller.
    #[inline(always)]
    pub(crate) fn wait_for_room_lent(
        &self,
        class: Reliability,
        priority: Priority,
        wait: RoomWait,
    ) -> (RoomAnswer, Option<TxLent>) {
        if let Some(peer) = self.datagram() {
            return self.datagram_room_lent(peer, priority, wait);
        }
        #[cfg(feature = "quic")]
        if self.carries_apart(class) {
            return self.room_apart(true);
        }
        #[cfg(not(feature = "quic"))]
        let _ = class;
        self.room_for(true, TxLane::of(priority), wait)
    }

    // A frame carried apart asks for the room of its own carriage, not the streams'. Branches and a
    // call, inlined in the body's entry, its one caller.
    #[cfg(feature = "quic")]
    #[inline(always)]
    pub(crate) fn wait_for_room_for(
        &self,
        class: Reliability,
        priority: Priority,
        wait: RoomWait,
    ) -> RoomAnswer {
        if self.datagram().is_some() {
            self.wait_for_room(priority, wait)
        } else if self.carries_apart(class) {
            self.room_apart(false).0
        } else {
            self.room_for(false, TxLane::of(priority), wait).0
        }
    }

    // Where the sends of the link read what is left of the session's close. A link of one thread is
    // lent none that a close beside a send of it could write.
    #[cfg(wz_close_time)]
    pub(crate) fn lend_close_time(&self, word: wz_session_core::close_time::CloseTimeLend) {
        if StreamState::<C>::TOLD_BESIDE {
            self.tx.close_time.lend(word);
        }
    }

    /// The next turn of a wait for the link's room that may go on for `left_us`: all of it, or as long
    /// as it may be before what is left of the session's close is read
    /// (`CloseTimeSeat::turn_us`).
    #[inline(always)]
    fn turn_us(&self, left_us: u64) -> u64 {
        #[cfg(wz_close_time)]
        if StreamState::<C>::TOLD_BESIDE {
            return self.tx.close_time.turn_us(left_us);
        }
        left_us
    }

    /// Take a turn of `waited_us` off what is left of the session's close, and say whether nothing is
    /// (`CloseTimeSeat::spent`): never of a link of one thread.
    #[inline(always)]
    fn close_over(&self, waited_us: u64) -> bool {
        #[cfg(wz_close_time)]
        if StreamState::<C>::TOLD_BESIDE {
            return self.tx.close_time.spent(waited_us);
        }
        let _ = waited_us;
        false
    }

    // The word of the row that holds the link, which counts the room the link promises: a permit may
    // outlive the link, and gives its room back to the row (`wz_session_core::promise_word`). A
    // link no row lent a word promises room it does not hold.
    #[cfg(wz_room_promises)]
    pub(crate) fn lend_promises(&self, word: wz_session_core::promise_word::PromiseLend) {
        // A datagram link counts promises only where it may keep frames in its ring.
        if cfg!(feature = "fragment-pacing") || self.datagram().is_none() {
            self.tx.lend_promises(word);
        }
    }

    // Room for `frames` frames promised on the ring past every frame promised already in the link's
    // row (`Self::lend_promises`), once the link wrote what the stream takes now: held back from
    // every sender that asks for room and from every frame lent with no promise
    // (`Self::room_past_promises`) until the permit drops. The promise's own frames are lent
    // without asking (`Self::tx_lend_promised`) and take the room held for them, the permit held
    // until the last is handed over. A link that has ended promises room it holds none of,
    // so the send that follows, which the link refuses, reports the end; a frame carried apart is promised its carriage's room
    // as it stands, its datagrams written as they are sent.
    #[cfg(wz_room_promises)]
    #[inline(never)]
    pub(crate) fn try_reserve_rooms_for(
        &self,
        class: Reliability,
        priority: Priority,
        frames: usize,
    ) -> Option<RoomPermit> {
        if let Some(peer) = self.datagram() {
            return self.promise_datagrams(peer, priority, frames);
        }
        #[cfg(feature = "quic")]
        if self.carries_apart(class) {
            return (self.room_apart(false).0.room != LinkRoom::Congested)
                .then(RoomPermit::trivial);
        }
        #[cfg(not(feature = "quic"))]
        let _ = class;
        let frames = frames.max(1);
        let tx = self.tx.hold();
        self.write_owed(&tx);
        if self.unwritable() {
            return Some(RoomPermit::trivial());
        }
        let past = tx.promised().saturating_add(frames);
        tx.region()
            .has_room_for_frames(past, TxLane::of(priority))
            .then(|| tx.promise(frames))
    }

    // The session encodes a batch straight into the link's ring behind the room its length takes,
    // and the length is written there as the frame is handed back: length and batch are one
    // record, written from the ring, and no buffer is allocated for either. A link whose ring has
    // no room writes what it has published first, as far as the stream takes it without waiting,
    // and lends the room that frees; one the stream frees none for is refused, before the session
    // numbers or writes anything of the frame. The room reserved is what the batch is sealed in,
    // so a framing whose unit grows over the batch (a serial line's) has it to grow into.
    // Where the link promises room, a frame lent here is answered past the promises
    // (`Self::room_past_promises`): what the session lends with no promise of its own, its KeepAlive
    // among them, does not take the room another sender holds.
    #[inline(always)]
    pub(crate) fn tx_lend(&self, want: usize, priority: Priority) -> Option<TxLent> {
        if self.datagram().is_some() {
            return self.lend_datagram_unpromised(want, priority);
        }
        #[cfg(wz_room_promises)]
        {
            self.lend_past_promises(want, TxLane::of(priority))
        }
        #[cfg(not(wz_room_promises))]
        {
            self.lend_in(want, TxLane::of(priority))
        }
    }

    // A frame whose room its sender holds a promise of (`Self::try_reserve_rooms_for`) is lent the
    // room the promise holds, asking it of no one. A datagram's socket may refuse it still: its
    // sender offers it again, as the message it is of cannot be taken back once its other links were
    // sent it.
    #[cfg(wz_room_promises)]
    #[inline(never)]
    pub(crate) fn tx_lend_promised(&self, want: usize, priority: Priority) -> Option<TxLent> {
        if self.datagram().is_some() {
            return self.lend_datagram(want, priority);
        }
        self.lend_in(want, TxLane::of(priority))
    }

    // [`Self::tx_lend`] of a frame with no promise of room, under the hold that asks whether the
    // room past the promises is there.
    #[cfg(wz_room_promises)]
    #[inline(never)]
    fn lend_past_promises(&self, want: usize, lane: TxLane) -> Option<TxLent> {
        let tx = self.tx.hold();
        if !self.room_past_promises(&tx, lane) {
            return None;
        }
        self.lend_held(&tx, want, lane)
    }

    /// A frame that goes in `lane` lent as the ring has room for it, promised or not: a promise's
    /// own frame, and the Close, which goes behind every other and ends every promise with the link.
    // Out of line: those three lends call it, each through entries inlined in the session's ask.
    #[inline(never)]
    fn lend_in(&self, want: usize, lane: TxLane) -> Option<TxLent> {
        let tx = self.tx.hold();
        self.lend_held(&tx, want, lane)
    }

    /// [`Self::lend_in`] under the hold `tx` of the send half.
    #[inline(always)]
    fn lend_held(&self, tx: &TxHold<'_, C>, want: usize, lane: TxLane) -> Option<TxLent> {
        let headroom = self.headroom();
        let want = self.sealed_room(want);
        if let Some(lent) = tx.region().lend_for(want, headroom, lane) {
            return Some(lent);
        }
        // A ring full of what was parked is written now, to lend its bytes again.
        if !self.owes_held(tx) && !tx.region().parked() {
            return None;
        }
        self.write_owed(tx);
        tx.region().lend_for(want, headroom, lane)
    }

    // A frame handed back is published in the ring, never refused: it leaves once every frame lent
    // before it has, whichever conduit each is of, so frames leave whole, one after another, in the
    // order the session opened them. A branch and a call, inlined in each entry that offers a frame
    // (the body's, and the copying send's), so the offer is one layer under the link's entry.
    #[inline(always)]
    pub(crate) fn tx_offer(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
        carried: Carried,
    ) -> Option<LinkSendOutcome> {
        self.hand_frame(slot, start, len, (reliability, priority), carried, true)
    }

    /// [`Self::tx_offer`] where its sender `keeps` a frame the link has no room for, and
    /// [`Self::tx_slot_send_carrying`] otherwise, which answers every frame.
    // A datagram socket takes each datagram whole at its send, or none of it: only a stream has a
    // frame to finish before it begins another. A frame its sender keeps goes to a stream that takes
    // some of it now, and its rest stands in the record it lies in.
    #[inline(always)]
    pub(crate) fn hand_frame(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        (reliability, priority): (Reliability, Priority),
        carried: Carried,
        keeps: bool,
    ) -> Option<LinkSendOutcome> {
        if let Some(peer) = self.datagram() {
            return self.hand_datagram_frame(
                peer,
                slot,
                start..start.wrapping_add(len),
                carried,
                keeps,
            );
        }
        if keeps && !self.takes_now() {
            return None;
        }
        let (at, left) = (
            start..start.wrapping_add(len),
            is_close(priority, len) || keeps,
        );
        Some(self.hand_over(slot, at, reliability, priority, left, carried))
    }

    /// Let the datagrams handed over next wait `wait_us` at most between them for the socket's room
    /// (`BoxedLinkDriver::let_wait`): what the last ones left of what they were let. A stream's wait
    /// is its frame's ask of the ring's room, and its hand-over makes none.
    #[cfg(wz_batches_wait)]
    pub(crate) fn let_wait(&self, wait_us: u64) -> Option<u64> {
        #[cfg(wz_sends_wait)]
        {
            let peer = self.datagram()?;
            let left_us = peer.may_wait_us();
            peer.let_wait(wait_us);
            Some(u64::from(left_us))
        }
        #[cfg(not(wz_sends_wait))]
        {
            let _ = wait_us;
            None
        }
    }

    /// Whether the link ended as a send waited in it ([`BoxedLinkDriver::ended_a_wait`]).
    #[cfg(wz_waits_in_call)]
    pub(crate) fn ended_a_wait(&self) -> bool {
        #[cfg(feature = "keeps-rest")]
        let half = &self.tx;
        #[cfg(not(feature = "keeps-rest"))]
        let half = self.found();
        half.ended_a_wait()
    }

    /// Whether a frame handed over waits in the ring behind one the session still writes. A
    /// datagram leaves as it is handed over, whatever is lent before it.
    #[cfg(wz_bands_share_ring)]
    pub(crate) fn tx_held_back(&self) -> bool {
        self.datagram().is_none() && self.tx.hold().region().holds_back()
    }

    // As an offer: a frame no send place keeps (a KeepAlive, a handshake's message, a frame handed
    // over as bytes) is published as any frame is. Upstream's tx task writes a KeepAlive between
    // the batches it writes, at the control priority, outside the transmit pipeline
    // (`io/zenoh-transport/src/unicast/universal/link.rs` @
    // `let message: TransportMessage = KeepAlive.into();`). A branch and a call, inlined in each entry
    // that hands a frame over (the body's, and the copying send's `SlotLink`), so the hand-over is one
    // layer under the link's entry.
    #[inline(always)]
    pub(crate) fn tx_slot_send(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
    ) -> LinkSendOutcome {
        self.tx_slot_send_carrying(slot, start, len, reliability, priority, Carried::NONE)
    }

    // As `Self::tx_slot_send`.
    #[inline(always)]
    pub(crate) fn tx_slot_send_carrying(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
        carried: Carried,
    ) -> LinkSendOutcome {
        // Only a frame its sender keeps is answered nothing.
        self.hand_frame(slot, start, len, (reliability, priority), carried, false)
            .unwrap_or(LinkSendOutcome::Dropped(LinkDropCause::NoRoom))
    }

    /// The frames answered sent that the link dropped unwritten since this was last asked
    /// ([`BoxedLinkDriver::take_unwritten`]). A link that writes still may write what it holds, so
    /// it is asked for nothing and its send half is not reached for: one that writes nothing more
    /// drops what it holds first, as its next step would.
    #[cfg(feature = "link-loss-count")]
    pub(crate) fn take_unwritten(&self) -> wz_session_core::link::LostFrames {
        let ended = self.unwritable();
        #[cfg(feature = "fragment-pacing")]
        let ended = ended || self.datagram().is_some_and(|peer| peer.paced.gone());
        if !ended {
            return wz_session_core::link::LostFrames::NONE;
        }
        #[cfg(feature = "keeps-rest")]
        {
            let tx = self.tx.hold();
            self.discard(&tx);
            tx.region().take_unwritten()
        }
        // Where a send is made in its caller's own time the hold is that caller's word alone, and
        // this may be another thread's ask: the ring keeps the two apart itself.
        #[cfg(not(feature = "keeps-rest"))]
        self.tx.take_unwritten()
    }

    /// What the peer's host had not acknowledged as the link's close came to its limit with that peer
    /// living, since this was last asked ([`BoxedLinkDriver::take_unacknowledged`]).
    #[cfg(feature = "link-loss-count")]
    pub(crate) fn take_unacknowledged(&self) -> Unacknowledged {
        (self.stream()).map_or(Unacknowledged::NONE, |state| state.take_unacknowledged())
    }

    // A batch a window filled is left in the ring unwritten while the ring has room behind it for
    // another (`TxRegion::park`), so the batches of a window leave in one write of the stream
    // (`StreamSocket::write_gather`): once the ring has no such room, once a frame that may not
    // wait is handed over behind them, or once the link's KeepAlive or Close would follow them.
    // A frame the link could not write in that one write is handed over as any frame is: one of a
    // stream whose writes stand or that carries lanes, one before the link's opening is answered,
    // and one behind a unit of the framing's own.
    #[cfg(any(
        wz_link_parks,
        all(
            test,
            wz_many_records,
            not(any(feature = "quic", feature = "posted-writes"))
        )
    ))]
    // Inlined in the body's entry (`LinkBody::ring_offer`), its one caller, which asks it of a stream:
    // the body moves there.
    #[inline(always)]
    pub(crate) fn tx_slot_park(
        &self,
        slot: TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        priority: Priority,
        carried: Carried,
    ) -> LinkSendOutcome {
        let (at, last) = (start..start.wrapping_add(len), is_close(priority, len));
        if cfg!(any(feature = "quic", feature = "posted-writes")) {
            return self.hand_over(slot, at, reliability, priority, last, carried);
        }
        let tx = self.tx.hold();
        if self.unwritable() || self.holds_frames_back() {
            drop(tx);
            return self.hand_over(slot, at, reliability, priority, last, carried);
        }
        let ring = tx.ring_moves();
        let (slot, _) = Self::record_of(slot);
        let parked = ring.park(
            slot,
            start,
            len,
            Marked::of(lane_mark(priority), carried),
            |bytes, at, end, _| self.seal(bytes, at, end),
        );
        if parked == Some(true) {
            return LinkSendOutcome::Sent;
        }
        // The frame is its sender's to count until it is answered sent.
        #[cfg(feature = "link-loss-count")]
        ring.carries(slot, Carried::ANSWERED);
        self.write_owed(&tx);
        if parked.is_none() {
            LinkSendOutcome::Dropped(LinkDropCause::Oversize)
        } else if self.unwritable() {
            LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
        } else {
            #[cfg(feature = "link-loss-count")]
            ring.carries(slot, carried);
            LinkSendOutcome::Sent
        }
    }

    // The Close is the link's last write: published behind every frame lent before it, the
    // session's open batches too, which leave before it. A ring with no room for its bytes,
    // once what is published was written as far as the stream takes it, is a stream that takes
    // nothing: the Close is not written, as upstream writes none on a link it takes down as
    // unresponsive (`io/zenoh-transport/src/unicast/universal/tx.rs` @
    // `// Do not enqueue a Close frame on an unresponsive pipeline:`), and the peer reads the
    // stream's end. A ring whose every record holds a frame the stream has yet to take has no room
    // behind them, however well the stream is read, and one of one record has none behind the first:
    // where the build's sessions tell their end (`close-tells-peers`) the link keeps the Close, and
    // its close writes it once those frames are written (`Self::write_kept_close`). A link that
    // ended writes nothing more and keeps none, but where it ended by what it read
    // (`Self::refuses`).
    //
    // What the session asks the peer goes ahead of the Close by the same way (`is_question`), kept
    // as the Close is, which then waits behind it. A link whose close waits for nothing of its peer
    // answers it sent and does not write it, as a KeepAlive behind a frame is.
    pub(crate) fn tx_last(&self, close: &[u8]) -> LinkSendOutcome {
        let len = close.len();
        let asks = is_question(len);
        if !is_close_len(len) && !asks {
            return LinkSendOutcome::Dropped(LinkDropCause::Oversize);
        }
        if asks && !self.close_waits_for_peer() {
            return LinkSendOutcome::Sent;
        }
        // Ahead of the question itself, so no turn of the reader's finds an answer unmarked.
        #[cfg(feature = "close-tells-peers")]
        if let (true, Some(state)) = (asks, self.stream()) {
            state.mark_close(&self.tx.hold(), CloseMark::Asked);
        }
        #[cfg(feature = "close-tells-peers")]
        let behind_question = self
            .stream()
            .is_some_and(|state| !asks && state.close_marked(CloseMark::Question));
        #[cfg(not(feature = "close-tells-peers"))]
        let behind_question = false;
        let lent = if behind_question {
            None
        } else {
            self.lend_in(len, TxLane::LAST)
        };
        let Some(lent) = lent else {
            #[cfg(feature = "close-tells-peers")]
            if let (false, Some(state)) = (self.refuses(Priority::Control, len), self.stream()) {
                let tx = self.tx.hold();
                if asks {
                    state.mark_close(&tx, CloseMark::Question);
                } else {
                    state.keep_close(&tx, close);
                }
                return LinkSendOutcome::Sent;
            }
            return LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot);
        };
        let start = lent.grant.headroom;
        // SAFETY: the reservation was lent just now for these bytes behind its headroom
        // (`Self::tx_lend` of `len`), `lent.len` bytes from `lent.base`, and is this call's alone
        // until it hands it back below.
        unsafe { core::ptr::copy_nonoverlapping(close.as_ptr(), lent.base.add(start), len) };
        self.hand_over(
            lent.grant.slot,
            start..start.wrapping_add(len),
            Reliability::Reliable,
            Priority::Control,
            true,
            Carried::NONE,
        )
    }

    /// Whether the link's close waits for its peer once the peer's stack has every byte
    /// (`Self::done_by_us`): over a stream that throws away what the peer has not read as it is let
    /// go of with input unread.
    fn close_waits_for_peer(&self) -> bool {
        let resets = self.stream().is_some() && self.stream_socket().close_with_unread_resets();
        #[cfg(feature = "unixsock-stream")]
        let resets = resets && !self.stream_socket().end_spares_unread();
        resets
    }

    /// Publish the frame `at` of the reservation lent as `slot`, sealed where it lies by the framing,
    /// and write what the ring has published as far as the stream takes it. One `left` to the ring, the
    /// link's last or one its sender keeps, and one that may be dropped, waits for no room
    /// (`Self::write_frame`).
    /// A KeepAlive behind a frame lent or published before it is answered sent and not written:
    /// that frame speaks the line once written, as upstream's tracker is reset by every batch its
    /// tx task writes (`keep_alive_tracker.reset();`) and zenoh-pico sends none in a period it
    /// transmitted in (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
    /// `if (!ztu->_common._transmitted) {`). What the frame carries (`carried`) is the link's to
    /// count where it is answered sent and dropped unwritten (`Self::take_unwritten`), and its
    /// sender's where it is answered dropped.
    fn hand_over(
        &self,
        slot: TxSlot,
        at: core::ops::Range<usize>,
        reliability: Reliability,
        priority: Priority,
        left: bool,
        carried: Carried,
    ) -> LinkSendOutcome {
        let (start, len) = (at.start, at.end.wrapping_sub(at.start));
        let (slot, droppable) = Self::record_of(slot);
        #[cfg(feature = "quic")]
        if self.carries_apart(reliability) {
            return self.send_apart(slot, start, len);
        }
        #[cfg(not(feature = "quic"))]
        let _ = reliability;
        let tx = self.tx.hold();
        let ring = tx.ring_moves();
        if self.refuses(priority, len) {
            ring.abort(slot);
            return LinkSendOutcome::Dropped(LinkDropCause::WriterGone);
        }
        // A frame that leads is written from where it was sealed.
        let mut failed = None;
        let mut spoken = false;
        let through = ring.publish(
            slot,
            start,
            len,
            Marked::of(lane_mark(priority), carried),
            |bytes, at, end, leads| {
                spoken = !leads
                    && len == 1
                    && bytes.get(at) == Some(&wz_session_core::wire_const::T_MID_KEEP_ALIVE);
                if spoken {
                    return None;
                }
                self.seal(bytes, at, end)
            },
            |frame| {
                self.write_frame(&tx, frame, lane_mark(priority), left || droppable)
                    .unwrap_or_else(|e| {
                        failed = Some(e);
                        0
                    })
            },
        );
        if let (None, Some(through)) = (failed, &through) {
            if !WRITES_IN_CALL || through.taken != Some(0) || self.rest_leads() {
                // A frame the stream took whole was sent, whatever fails behind it or beside it: its
                // sender is told of its own frame alone, and the link's failure is met by the next.
                let whole = through.taken == Some(through.published);
                #[cfg(feature = "link-loss-count")]
                if !whole {
                    ring.carries(slot, Carried::ANSWERED);
                }
                self.settle(&tx, through, !(left || droppable));
                if !whole {
                    if self.refuses(priority, len) {
                        return LinkSendOutcome::Dropped(LinkDropCause::WriterGone);
                    }
                    #[cfg(feature = "link-loss-count")]
                    ring.carries(slot, carried);
                }
                return LinkSendOutcome::Sent;
            }
        }
        #[cfg(feature = "link-loss-count")]
        if through.is_some() {
            ring.carries(slot, Carried::ANSWERED);
        }
        self.not_handed(&tx, failed, through.is_some(), spoken)
    }

    /// What a hand-over is answered whose frame did not go to the ring's end (`Self::hand_over`):
    /// the stream `failed`, or took no byte of a frame it `published` in a link that writes in its
    /// call, or the ring took none, for a KeepAlive behind a frame that speaks for it (`spoken`) or
    /// a reservation it refused.
    // Out of line and cold: the ring takes what it reserved, and the stream some of it.
    #[cold]
    #[inline(never)]
    fn not_handed(
        &self,
        tx: &TxHold<'_, C>,
        failed: Option<SocketFault>,
        published: bool,
        spoken: bool,
    ) -> LinkSendOutcome {
        if let Some(e) = failed {
            self.fail(tx, e);
            return LinkSendOutcome::Dropped(LinkDropCause::WriterGone);
        }
        if published {
            // It alone goes: what was published behind it was answered sent.
            if wz_session_core::tx_ring::RING_RECORDS > 1 {
                let _ = tx.ring_moves().write_first(<[u8]>::len);
                self.write_owed(tx);
            } else {
                self.discard(tx);
            }
            return self.took_nothing();
        }
        // What was parked speaks the line in the KeepAlive's place, so it may not wait longer. A
        // reservation refused is let go, and may have led the ring: what was published behind it
        // leads now, and is written with the rest. A frame's rest is written on by the KeepAlive it
        // speaks for, which is owed still while the stream leaves some of it.
        if !spoken || self.rest_leads() || tx.ring_moves().parked() {
            self.write_owed(tx);
        }
        if spoken && self.rest_leads() {
            self.took_nothing()
        } else if spoken {
            LinkSendOutcome::Sent
        } else {
            LinkSendOutcome::Dropped(LinkDropCause::Oversize)
        }
    }

    /// What a send is answered whose frame the stream took no byte of within the link's wait: no
    /// room, or the writer gone where the link was told its peer is, before the send waited or as it
    /// did, since nothing makes room then.
    fn took_nothing(&self) -> LinkSendOutcome {
        let gone = self.stream().is_some_and(StreamState::waits_no_more);
        LinkSendOutcome::Dropped(if gone {
            LinkDropCause::WriterGone
        } else {
            LinkDropCause::NoRoom
        })
    }

    // Out of line: the body's entry and the copying send's (`SlotLink`) call it.
    #[inline(never)]
    pub(crate) fn tx_slot_abort(&self, slot: TxSlot) {
        let tx = self.tx.hold();
        tx.ring_moves().abort(Self::record_of(slot).0);
        // A datagram link's ring holds no write of its socket's to lead.
        if self.datagram().is_some() {
            return;
        }
        // What was published behind the reservation leads once it goes, and leaves now rather than
        // at the link's next step.
        self.write_owed(&tx);
    }

    pub(crate) fn open_blocking(&self) {}

    // The session's Close frame has been handed over behind everything the ring holds. The link
    // writes it all, waiting for the stream's room between its turns (`Self::close_turn`) on a
    // clock of the time its stack says its waits took (`CloseClock`), a wait that took none counted
    // a tick, so a stream whose answer of room its writes do not bear out still runs the clock on. A
    // close another closer began and left owing is given its whole time again on this clock, and one
    // it left to the link's reader keeps the time it has. The
    // close waits for room alone: once all is written the peer is the link's reader's to read to
    // its end (`Self::read_out_turn`), by the socket's one right, or its drop's, in what is left of
    // the close's time. A close that does not linger is made on the thread that reads the session's
    // other links, unread for as long as it takes, so it waits for a stream that takes nothing for
    // its wait alone, and gives up on its peer's end at once, unless a close before it left that end
    // to a reader already. A link whose peer is gone has a wait of naught
    // (`Self::peer_gone`), so its first turn writes what the stream takes and ends the stream.
    // Out of line: the loop of the close, whose entry the session's two callers inline.
    #[inline(never)]
    pub(crate) fn close(&self, wait: CloseWait) {
        // A datagram link has no connection to close: the session's Close frame is its close, and what
        // the link keeps for its socket's room goes before it.
        let Some(state) = self.stream() else {
            #[cfg(wz_datagram_close_waits)]
            if let Some(peer) = self.datagram() {
                self.close_datagrams(peer, wait);
            }
            return;
        };
        let waits_room_alone = wait != CloseWait::PeerEnd;
        // Whether a turn before this close left the link to its reader already.
        let mut left = false;
        if DRAINS_BESIDE {
            let tx = self.tx.hold();
            let due_us = state.close_due_us(&tx);
            if !close_ended(due_us) {
                left = due_us != CLOSE_UNTIMED;
                if left && !waits_room_alone && state.is_shut(&tx) {
                    return;
                }
                state.set_close_due_us(&tx, CLOSE_UNTIMED);
            }
        }
        // No turn of this loop says what the session asked: a question still kept is not to be written,
        // while the answer to one that left is the reader's to hear.
        #[cfg(feature = "close-tells-peers")]
        if CloseQuestion::MAY_ASK && state.close_marked(CloseMark::Question) {
            state.unask(&self.tx.hold());
        }
        // A turn answers a wait only before its due, and the clock starts at naught and goes on
        // alone (`CloseClock`), so neither step of it below wraps.
        let mut clock = CloseClock::default();
        let mut stack_us = 0u64;
        // When the stream last took bytes, as a close that waits for room alone counts its wait.
        let mut took_at_us = 0;
        let last = loop {
            let now_us = clock.at(stack_us);
            let mut took = false;
            let due_us = match self.close_turn_by(None, None, None, now_us, &mut took) {
                CloseTurn::Owes { due_us } => due_us,
                turn => break turn,
            };
            if took {
                took_at_us = now_us;
            }
            let mut bound_us = due_us.wrapping_sub(now_us);
            if waits_room_alone {
                let given_us = now_us.wrapping_sub(took_at_us);
                let left_us = state.close_wait_us().saturating_sub(given_us);
                if left_us == 0 {
                    break self.close_turn(CLOSE_ENDED - 1);
                }
                bound_us = bound_us.min(left_us);
            }
            let waited_us = self.stream_socket().wait_writable(self.turn_us(bound_us)).1;
            stack_us = stack_us.saturating_add(waited_us);
            clock.waited(CloseClock::TICK_US);
            // The sends that waited as the session's close stood had their part of its time.
            if self.close_over(waited_us) {
                break self.close_turn(CLOSE_ENDED - 1);
            }
        };
        // Ended, or the peer's to end, which the link's reader reads (`Self::read_out_turn`) by a
        // clock of its own, so it is left the rest of the close's time. Told to
        // wait for nothing, the link's last turn gives up on nothing either; made past the loop,
        // which a flag read inside it has the compiler write twice.
        if let CloseTurn::Reads { .. } = last {
            if waits_room_alone && !left {
                state.wait_no_more();
                self.close_turn(CLOSE_ENDED);
            } else {
                let tx = self.tx.hold();
                let due_us = state.close_due_us(&tx);
                state.set_close_due_us(&tx, due_us.saturating_sub(clock.now_us()).max(1));
            }
        }
    }

    // The link's peer left it or went quiet past its lease: its close waits for no room, and neither
    // does a send that waits for it now.
    pub(crate) fn peer_gone(&self) {
        if let Some(state) = self.stream() {
            state.wait_no_more();
            #[cfg(not(feature = "keeps-rest"))]
            self.end_wait();
        }
    }

    // One turn of the close, once the session's Close frame has been handed over behind
    // everything the ring holds: the link writes as far as the stream takes it now, and waits for
    // nothing. Once all is written, or the close gives up on the rest, the
    // stream's sending half ends behind the last byte it took and the peer reads the end; what it
    // did not take is not written, and the peer reads a frame cut short by the end of the stream,
    // which it takes as the end. One rule lets go of the peer, whatever is left to write or to
    // deliver (`Self::done_by_us`): the peer's end, its silence for the lease it said, or the
    // close's linger (`CLOSE_LINGER_US`), which runs once, from the first turn. A close that gave up
    // on a rest sooner would leave no turn to read its peer in, so what the peer says as it wakes is
    // answered with a reset, which throws away all its stack held for its program too. A stream
    // written whole ends its sending half at once: the close owes until the
    // stream says its peer has it all (`StreamSocket::delivered`), so a stream whose protocol the
    // link runs itself is not let go of, and closed, with its last bytes unsent. Delivered, it
    // is left to its reader, which reads what its peer still sends until the peer's end or until
    // the peer, every byte in its stack, was quiet for longer than it is while it lives
    // (`CloseTurn::Reads`, `Self::read_out_turn`), and this turn reads nothing: the bytes its stack
    // still holds for a peer that reads slowly are the peer's only while the connection stands, and
    // so are those its peer's stack holds unread where that is Windows's, since one let go of is
    // reset by the peer's next send, which throws them away. A stream whose close resets nothing
    // (`StreamSocket::CLOSE_WITH_UNREAD_RESETS`) is let go of once delivered. A close that gives
    // up on its peer tells it as the link's loss (`LostCause::CloseExpired`), which a face's
    // departure carries, and in the library's log.
    // Out of line: the close's loop and the driver's turn of a closing link call it.
    #[inline(never)]
    pub(crate) fn close_turn(&self, now_us: u64) -> CloseTurn {
        self.close_turn_by(None, None, None, now_us, &mut false)
    }

    // `Self::close_turn`, or, where it hears, `Self::read_out_turn`, of a link whose session asks
    // its peer ahead of the Close (`Self::tx_last`): the writer's turn writes the question where the
    // link kept it for want of room, and the reader's hears its answer, which says that the peer read
    // all the link was handed, as its end of the stream does.
    pub(crate) fn asking_turn(&self, asks: CloseAsks<'_>, now_us: u64) -> CloseTurn {
        let CloseAsks::Hears(answer) = asks else {
            return self.close_turn_by(None, None, Some(asks), now_us, &mut false);
        };
        if self.free_reading().is_none() {
            return CloseTurn::Held;
        }
        #[cfg(feature = "close-tells-peers")]
        let read = self.read_answer(answer);
        #[cfg(not(feature = "close-tells-peers"))]
        let (_, read) = (answer, None);
        let Some(mut reading) = self.free_reading() else {
            return CloseTurn::Held;
        };
        let right = Some(reading.right.lend());
        self.close_turn_by(right, read, Some(asks), now_us, &mut false)
    }

    // One turn of the close by the link's reader, which alone may read the peer to its end: the
    // caller holds what a receive of the link is made under, as `Self::receive` asks, and what a
    // send on it is, since the turn writes on the send half and ends it. A link no close began on
    // has nothing to read out.
    pub(crate) fn read_out_turn(&self, now_us: u64) -> CloseTurn {
        // Held by the walk whose callback closed the link: the walk's caller reads it out.
        let Some(mut reading) = self.free_reading() else {
            return CloseTurn::Held;
        };
        let right = Some(reading.right.lend());
        self.close_turn_by(right, None, None, now_us, &mut false)
    }

    // A tick's wait for the peer's input between two turns of `Self::read_out_turn`, which the
    // caller times by the session's clock. It reaches nothing of the send half.
    pub(crate) fn wait_to_read_out(&self) {
        if let Some(mut reading) = self.free_reading() {
            self.stream_socket()
                .wait_readable_by(reading.right.lend(), SERVICE_WAIT_MS);
        }
    }

    // `Self::close_turn`, or, with the `right` to read the socket, `Self::read_out_turn`; `took` is
    // told where the stream took bytes in the turn. With `asks`, `Self::asking_turn`, whose reads of
    // the peer came to `read` where it scanned them.
    // Out of line: one body for all.
    #[inline(never)]
    fn close_turn_by(
        &self,
        right: Option<ReadRight<'_>>,
        read: Option<PeerRead>,
        asks: Option<CloseAsks<'_>>,
        now_us: u64,
        took: &mut bool,
    ) -> CloseTurn {
        // A datagram link has no stream to end, and no peer to read out.
        let Some(state) = self.stream() else {
            #[cfg(wz_datagram_close_waits)]
            if let Some(peer) = self.datagram() {
                return self.close_datagram_turn(peer, now_us);
            }
            return CloseTurn::Ended;
        };
        let tx = self.tx.hold();
        let due_us = state.close_due_us(&tx);
        let ended = close_ended(due_us);
        if ended || (right.is_some() && due_us == CLOSE_UNTIMED) {
            // A close that waited for nothing of its peer left what had arrived: it is read once, as
            // a stream let go of with input unread is reset at once.
            if let (true, Some(right)) = (ended, right) {
                if self.stream_socket().close_with_unread_resets() {
                    self.read_peer(right);
                }
            }
            return CloseTurn::Ended;
        }
        // Read under the hold, behind the due a close's first turn sets once the question was handed
        // over: a reader that took the mark before would pass over the answer.
        #[cfg(feature = "close-tells-peers")]
        if right.is_some() && state.was_asked() && asks.is_none() {
            return CloseTurn::Asks;
        }
        // The unit of the framing's own that ends the stream goes behind the Close.
        if state.keeps_close(&tx) {
            #[cfg(feature = "close-tells-peers")]
            if state.close_marked(CloseMark::Question) && asks.is_none() {
                return CloseTurn::Asks;
            }
        } else if state.begin_close(&tx) {
            state.framing.closing();
        }
        let wrote = self.write_owed(&tx);
        #[cfg(feature = "close-tells-peers")]
        let (tx, wrote) = self.write_kept_close(state, tx, wrote, asks);
        #[cfg(not(feature = "close-tells-peers"))]
        let _ = asks;
        *took = wrote.took;
        // A link shaped by no session waits for nothing, and gives up on nothing. A stream
        // that failed a write delivers nothing more to its peer, so there is nothing to linger for.
        let wait_us = state.close_wait_us();
        let shaped = wait_us != 0;
        let due_us = if due_us == CLOSE_UNTIMED {
            now_us.saturating_add(if shaped && CLOSE_LINGER_US != 0 && !self.error.held() {
                CLOSE_LINGER_US
            } else {
                wait_us
            })
        } else {
            due_us
        };
        if wrote.done && state.begin_shutdown(&tx) {
            self.stream_socket().shutdown();
        }
        let undelivered = wrote.done && !self.stream_socket().delivered();
        // When its peer needs no more waiting for, as far as this turn tells.
        let done_by_us = if undelivered {
            u64::MAX
        } else if wrote.done && !self.stream_socket().close_with_unread_resets() {
            0
        } else {
            let read = read.or_else(|| right.map(|right| self.read_peer(right)));
            self.done_by_us(state, &tx, read, now_us, wrote)
        };
        let waits = now_us < done_by_us;
        if now_us < due_us && waits {
            // Never one of the two marks: a due at the end of the clock waits as long.
            state.set_close_due_us(&tx, due_us.min(CLOSE_OVER_US));
            let due_us = due_us.min(done_by_us);
            return if undelivered || !wrote.done {
                CloseTurn::Owes { due_us }
            } else {
                CloseTurn::Reads { due_us }
            };
        }
        // Behind what the stream took of a rest the close gives up on.
        if state.begin_shutdown(&tx) {
            self.stream_socket().shutdown();
        }
        // An earlier turn found the peer living, and this one, by a clock's end, whether it is there.
        let over = now_us == CLOSE_OVER_US;
        let lives = if over { done_by_us != 0 } else { waits };
        let gave_up = shaped && (lives || !wrote.done);
        self.end(if gave_up {
            LostCause::CloseExpired
        } else {
            LostCause::ClosedHere
        });
        let unwritten = self.discard(&tx);
        // A wait for room alone, which is shorter than the limit, ends past it.
        let limit = now_us <= CLOSE_OVER_US;
        // Asked of the stream only where it is told: to the log, or to who counts what links lose.
        let told = cfg!(feature = "link-loss-count") || wz_session_core::diag::WRITES;
        let left = if told && shaped && lives && limit && !self.error.held() {
            self.unacknowledged(undelivered)
        } else {
            Unacknowledged::NONE
        };
        #[cfg(not(feature = "link-loss-count"))]
        {
            if gave_up {
                let limit_us = if CLOSE_LINGER_US != 0 {
                    CLOSE_LINGER_US
                } else {
                    wait_us
                };
                tell_close_left(unwritten, left, limit_us);
            }
            state.set_close_due_us(&tx, CLOSE_ENDED);
        }
        #[cfg(feature = "link-loss-count")]
        {
            let _ = unwritten;
            state.end_unacknowledged(&tx, left);
        }
        CloseTurn::Ended
    }

    // What the stream took of the link and the peer's host has not acknowledged, by the count a send that
    // waits for its peer reads (`StreamSocket::peer_counts`), once the stream's sending half ended;
    // `undelivered` where the stream said that it holds some (`StreamSocket::delivered`). The count is
    // read ahead of the ask whether any is held: what is acknowledged between the two is not told as
    // held.
    fn unacknowledged(&self, undelivered: bool) -> Unacknowledged {
        let socket = self.stream_socket();
        let bytes = socket.peer_counts().map_or(0, |counts| counts.held);
        if !undelivered && !socket.holds_sent() {
            return Unacknowledged::NONE;
        }
        Unacknowledged {
            bytes,
            untold: bytes == 0,
        }
    }

    /// The close's turn once `wrote` says what the link owed was written: the Close the link kept
    /// that found its ring full (`Self::tx_last`), where it kept one, published in the record a
    /// frame left and written as far as the stream takes it. One the ring has no room for then,
    /// since the session still writes in it, is let go of, and the stream ends without it. A question
    /// kept ahead of it (`asks`) is written by the same rule, and the Close behind it once the
    /// ring has room again, both by the link's writer: a reader's turn, which holds nothing the question's
    /// number may be read under, leaves the two and answers the link owing.
    #[cfg(feature = "close-tells-peers")]
    fn write_kept_close<'a>(
        &'a self,
        state: &StreamState<C>,
        tx: TxHold<'a, C>,
        wrote: Wrote,
        asks: Option<CloseAsks<'_>>,
    ) -> (TxHold<'a, C>, Wrote) {
        if !wrote.done || !state.keeps_close(&tx) {
            return (tx, wrote);
        }
        let hears = matches!(asks, Some(CloseAsks::Hears(_)));
        if hears && state.close_marked(CloseMark::Question) {
            return (
                tx,
                Wrote {
                    done: false,
                    took: wrote.took,
                },
            );
        }
        let Some((close, from, unasked)) = state.take_close(&tx) else {
            return (tx, wrote);
        };
        // The send takes a hold of its own.
        drop(tx);
        if let (true, Some(CloseAsks::Writes(question))) = (unasked, asks) {
            let mut room = [0u8; CloseQuestion::MAX_BYTES];
            if let Some(bytes) = question.write(&mut room) {
                let _ = self.tx_last(bytes);
            }
        }
        let asked = unasked && !state.close_marked(CloseMark::Question);
        let close = close.get(from..).unwrap_or_default();
        if !close.is_empty() {
            let _ = self.tx_last(close);
        }
        let tx = self.tx.hold();
        if asked && state.keeps_close(&tx) {
            let _ = self.write_owed(&tx);
            return (
                tx,
                Wrote {
                    done: false,
                    took: true,
                },
            );
        }
        let _ = state.take_close(&tx);
        if state.begin_close(&tx) {
            state.framing.closing();
        }
        let done = self.write_owed(&tx).done;
        (tx, Wrote { done, took: true })
    }

    // When a turn of the close at `now_us`, which `wrote` so much of what the link owes, may let go
    // of its peer: naught once the turn `read` the peer's end of the stream or its answer, or the
    // stream failed, and otherwise once the peer was quiet for as long as a live one is not
    // (`StreamState::keep_quiet`). It is heard by what it sends, read here or counted by its stack
    // (`StreamSocket::peer_counts`), and by what it takes, of the link or of what the link's stack
    // holds for it. Never, as far as this turn tells, where something is held for the peer and
    // nothing tells whether it takes it, nor for a turn that reads nothing once all is written,
    // whose peer is the reader's. At once where nothing is held and the close was told to listen no
    // more (`StreamState::listen_no_more`). A peer that says nothing more is no peer whose send a reset answers.
    #[inline(always)]
    fn done_by_us(
        &self,
        state: &StreamState<C>,
        tx: &TxHold<'_, C>,
        read: Option<PeerRead>,
        now_us: u64,
        wrote: Wrote,
    ) -> u64 {
        if read == Some(PeerRead::Ended) {
            return 0;
        }
        if wrote.done && read.is_none() {
            // Its reader counts the peer's silence from the bytes it took here.
            if wrote.took {
                state.quiet_from_us(tx, now_us, true);
            }
            return u64::MAX;
        }
        let owes = !wrote.done || self.stream_socket().holds_sent();
        #[cfg(feature = "alloc")]
        if !owes && state.listens_no_more() {
            return 0;
        }
        let held = owes || read == Some(PeerRead::More);
        #[cfg(feature = "unixsock-stream")]
        if !held && self.stream_socket().end_spares_unread() {
            return 0;
        }
        let counts = self.stream_socket().peer_counts();
        let untold = held && counts.is_none();
        let counted = counts.is_some_and(|counts| state.counted(tx, counts));
        let spoke = matches!(read, Some(PeerRead::Spoke | PeerRead::More));
        let quiet_from_us =
            state.quiet_from_us(tx, now_us, wrote.took || counted || spoke || untold);
        if untold {
            u64::MAX
        } else {
            quiet_from_us
        }
    }

    // Read and let go of what the peer still sends once the link's sending half has ended, as far
    // as the stream holds it now. What is read lands in a scratch of the stack and is never handed
    // over, so the receive's buffer, what it holds and a read posted into it are left as they are. A
    // stream whose reads complete into the buffer reads in the call as well (`Self::read_room` of a
    // pooled buffer), and its peer's end is read by either. A turn reads at most
    // `CLOSE_READS_PER_TURN` times, so a peer that sends without pause still leaves the close its
    // clock.
    // Out of line where a reader's turns read a peer out beside the link's drop: one body for both.
    #[cfg_attr(any(feature = "listen", feature = "group"), inline(never))]
    fn read_peer(&self, mut right: ReadRight<'_>) -> PeerRead {
        let mut scratch = [0u8; CLOSE_SCRATCH_BYTES];
        let mut read = PeerRead::Quiet;
        for _ in 0..CLOSE_READS_PER_TURN {
            match self.stream_socket().try_read_by(right.lend(), &mut scratch) {
                Ok(Some(0)) | Err(_) => return PeerRead::Ended,
                Ok(Some(_)) => read = PeerRead::Spoke,
                Ok(None) => return read,
            }
        }
        PeerRead::More
    }

    // Read what the peer still sends for its `answer`, and let go of the rest: `None` where no close is
    // under way. The answer is looked for byte by byte (`AnswerScan`), behind what the last receive
    // left, and where the scan stands is kept in `spent`, which no receive reads any more. So the close
    // keeps no buffer of the session's pool between two turns, and needs none: with every other one
    // held, by values the program keeps or by parts of other peers' batches, it reads into a scratch. A
    // turn's reads are bounded as `Self::read_peer`'s are.
    #[cfg(feature = "close-tells-peers")]
    fn read_answer(&self, answer: &CloseAnswer) -> Option<PeerRead> {
        let state = self.stream()?;
        let mut reading = self.free_reading()?;
        let Reading { buf, right } = &mut *reading;
        let tx = self.tx.hold();
        let due_us = state.close_due_us(&tx);
        if due_us == CLOSE_UNTIMED || close_ended(due_us) || self.unwritable() {
            return None;
        }
        let begun = state.close_marked(CloseMark::Scans);
        state.mark_close(&tx, CloseMark::Scans);
        drop(tx);
        let mut scan = AnswerScan::at(self.rx.spent.get());
        let mut heard = false;
        if !begun {
            scan = AnswerScan::START;
            heard = self.scan_held(buf, &mut scan, answer);
        }
        let pooled = buf.is_pooled();
        let mut scratch = [0u8; CLOSE_SCRATCH_BYTES];
        let room = match buf.bytes() {
            Some(bytes) => bytes.get_mut(self.rx.held.get()..).unwrap_or_default(),
            None => scratch.as_mut_slice(),
        };
        let mut reads = 0_usize;
        let read = loop {
            if heard {
                break PeerRead::Ended;
            }
            if reads == CLOSE_READS_PER_TURN {
                break PeerRead::More;
            }
            match self.read_stream(right.lend(), room, pooled) {
                Ok(Some(0)) | Err(_) => break PeerRead::Ended,
                Ok(Some(n)) => heard = scan.reads(answer, room.get(..n).unwrap_or_default()),
                Ok(None) if reads == 0 => break PeerRead::Quiet,
                Ok(None) => break PeerRead::Spoke,
            }
            reads = reads.wrapping_add(1);
        };
        buf.idle();
        self.rx.spent.set(scan.word());
        Some(read)
    }

    // The first of what `Self::read_answer` scans: what the last receive left unread, in `buf` or in a
    // place of the stream's own, which the link then lets go of. `held` is from there on where the
    // close's reads of a buffer of the link's own begin: behind the part a read is posted behind, and
    // else at its front.
    #[cfg(feature = "close-tells-peers")]
    #[inline(always)]
    fn scan_held(
        &self,
        buf: &mut RxRegion<C>,
        scan: &mut AnswerScan,
        answer: &CloseAnswer,
    ) -> bool {
        let (from, held) = (self.rx.spent.get(), self.rx.held.get());
        #[cfg(feature = "placed-reads")]
        let place = self.rx.place.take();
        #[cfg(feature = "placed-reads")]
        // SAFETY: the link holds the place still, its first `held` bytes as the stream wrote them, and
        // the session is done with what it was handed of it; it is let go of below.
        let placed =
            place.map(|place| unsafe { &*NonNull::slice_from_raw_parts(place.0, held).as_ptr() });
        #[cfg(not(feature = "placed-reads"))]
        let placed = None::<&[u8]>;
        // Asked for only where it holds some: a link of a pool would claim a buffer else.
        let bytes = match placed {
            None if from < held => buf.bytes().map(|bytes| &*bytes),
            placed => placed,
        };
        let part = bytes.and_then(|bytes| bytes.get(from..held));
        let heard = part.is_some_and(|part| scan.reads(answer, part));
        #[cfg(feature = "placed-reads")]
        if place.is_some() {
            self.stream_socket().let_go_input(held);
        }
        let posted = self.stream_socket().posted_read() != PostedRead::None;
        self.rx.held.set(if posted { held } else { 0 });
        self.rx.behind.set(Behind::Part);
        // The buffer may be shared with a payload the program keeps.
        buf.idle();
        heard
    }

    // The end of a link that is dropped: the turns of its reader (`Self::read_out_turn`) made here,
    // where a close left its peer to one. The link is borrowed alone, so nothing reads it beside.
    // A session reads its links' peers out by its own clock before it lets go of them, so what waits
    // here is a link whose holder has no session. A drop is handed no clock, and what ends a wait for
    // input, a byte or its bound, does not say how long it took: each is counted whole, the most it
    // took, so a peer that never stops sending holds the drop for its linger at most, and one that
    // ends each wait early for less.
    // Out of line: every link's drop calls it.
    #[inline(never)]
    fn read_out(&mut self) {
        #[cfg(all(
            debug_assertions,
            feature = "std",
            feature = "runtime",
            not(feature = "keeps-rest")
        ))]
        self.tx.borrowed_alone();
        let Some(state) = self.stream() else {
            return;
        };
        // A stream whose sending half no close ended is let go of unread.
        if state.begin_shutdown(&self.tx.hold()) || !self.stream_socket().close_with_unread_resets()
        {
            return;
        }
        // SAFETY: the link is borrowed alone, so no other right reads its socket meanwhile.
        let mut right = unsafe { ReadRight::of_one_socket() };
        let mut clock = CloseClock::default();
        #[cfg(feature = "close-tells-peers")]
        if state.was_asked() {
            state.unask(&self.tx.hold());
        }
        while self.close_turn_by(Some(right.lend()), None, None, clock.at(0), &mut false)
            != CloseTurn::Ended
        {
            self.stream_socket()
                .wait_readable_by(right.lend(), SERVICE_WAIT_MS);
            clock.waited(SERVICE_WAIT_US);
        }
    }

    // Inlined in the body's entry, its one caller.
    #[inline(always)]
    pub(crate) fn link_ends(&self) -> Option<LinkEnds<'_>> {
        if let Some(peer) = self.datagram() {
            return self.datagram_ends(peer);
        }
        self.stream()?
            .framing
            .link_ends(self.stream_socket().ends())
    }

    #[cfg(all(feature = "alloc", not(feature = "link-interfaces")))]
    pub(crate) fn link_subject(&self) -> Option<&wz_session_core::link::LinkSubject> {
        if self.datagram().is_some() {
            #[cfg(feature = "dtls")]
            if self.datagram_kind() == wz_session_core::link::LinkKind::Dtls {
                static DTLS: wz_session_core::link::LinkSubject =
                    wz_session_core::link::LinkSubject {
                        kind: Some(wz_session_core::link::LinkKind::Dtls),
                        ..wz_session_core::link::LinkSubject::UNKNOWN
                    };
                return Some(&DTLS);
            }
            return Some(LinkProto::Udp.subject());
        }
        self.stream()?.framing.subject(self.stream_socket().ends())
    }

    #[cfg(feature = "link-interfaces")]
    pub(crate) fn link_subject(&self) -> Option<&wz_session_core::link::LinkSubject> {
        self.subject.as_ref()
    }

    #[cfg(all(feature = "alloc", not(feature = "link-interfaces")))]
    pub(crate) fn link_kind(&self) -> Option<wz_session_core::link::LinkKind> {
        if self.datagram().is_some() {
            return Some(self.datagram_kind());
        }
        self.stream()?.framing.kind(self.stream_socket().ends())
    }

    #[cfg(feature = "link-interfaces")]
    pub(crate) fn link_kind(&self) -> Option<wz_session_core::link::LinkKind> {
        self.subject.as_ref().and_then(|subject| subject.kind)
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
    pub(crate) fn hold_interfaces_to(&mut self, bounds: InterfaceBounds) {
        if let Some(subject) = &mut self.subject {
            subject.hold_interfaces_to(bounds);
        }
    }

    // A datagram link runs over no secure channel, so its peer proved no key.
    pub(crate) fn peer_credential_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        if self.datagram().is_some() {
            return None;
        }
        self.stream_socket().peer_credential_zid()
    }

    // A link that frames its batches as zenoh frames a TCP stream's answers the connection its
    // stream is; a link of a framing of its own (a WebSocket's) is sized by that framing and not
    // by the connection under it, as upstream's WebSocket link answers its own MTU
    // (`io/zenoh-links/zenoh-link-ws/src/unicast.rs` @ `*WS_DEFAULT_MTU`).
    pub(crate) fn tcp_connection(&self) -> Option<TcpConnection> {
        if matches!(self.framing(), Framing::Stream(StreamFraming::LengthPrefix)) {
            self.stream_socket().tcp_connection()
        } else {
            None
        }
    }

    pub(crate) fn batch_length_prefixed(&self) -> bool {
        self.framing().length_prefixed()
    }

    // A driver whose frame storage is declared is bounded by it: the batch it sends is at most a
    // slot. A batch is counted with its length, as the session's budget counts it (it takes the
    // length's room out of the batch itself, `batch_envelope_bytes`), so the bound is the whole
    // slot. One that lends nothing builds no frame in its storage and takes any batch the session
    // hands it.
    // Out of line: the body's entry and `Self::link_mtu_for` call it.
    #[inline(never)]
    pub(crate) fn link_mtu(&self) -> usize {
        if self.datagram().is_some() {
            return self.datagram_mtu();
        }
        if self.tx.lends() {
            self.framing().mtu(self.tx.slot_len())
        } else {
            DEFAULT_LINK_MTU
        }
    }

    // The receive buffer bounds the batch whatever the send side lends: a batch is counted with
    // its length, and the buffer holds both.
    pub(crate) fn link_rx_capacity(&self) -> usize {
        // A datagram link's buffer bounds the batch it advertises whether or not it lends frame
        // storage: a buffer sized below the largest datagram (`IpLinks::with_rx_capacity`) must
        // not invite a peer's batch it would cut short.
        if self.datagram().is_some() {
            return self.rx.len();
        }
        self.framing()
            .rx_capacity(self.rx.len())
            .min(DEFAULT_LINK_MTU)
    }

    // The lease the peer said, which paces what it sends: how long its close listens to it
    // (`StreamState::keep_quiet`).
    pub(crate) fn set_lease(&self, lease_ms: u64) {
        if let Some(state) = self.stream() {
            state.keep_quiet(lease_ms);
        }
    }

    // The close listens for nothing of its peer once that peer's stack has every byte: its session has
    // nothing the peer is to read (`StreamState::listen_no_more`).
    #[cfg(feature = "alloc")]
    pub(crate) fn listen_no_more(&self) {
        if let Some(state) = self.stream() {
            state.listen_no_more(&self.tx.hold());
        }
    }

    // The batch is settled once the session is established: the stream is told the most one frame
    // of it takes, so a stream that holds what its peer has not taken answers room for a frame of
    // that batch rather than for the largest a stream carries.
    // A link whose records are lanes takes the queue's shape there, each block a frame of the batch.
    pub(crate) fn shape_tx_queue(&self, shape: wz_session_core::link::TxQueueShape) {
        // A datagram is the batch whole, with no head of the link's own, and its socket keeps no
        // mark: a link whose records are lanes takes the queue's shape there alone.
        if self.datagram().is_some() {
            #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
            self.tx
                .hold()
                .ring_moves()
                .shape(&shape, Some(shape.batch_bytes));
            return;
        }
        let frame = self.framing().frame_bound(shape.batch_bytes);
        if let Some(frame) = frame {
            self.stream_socket().set_send_low_water(frame);
        }
        if let Some(state) = self.stream() {
            state.keep_waits(&shape.pipeline);
        }
        #[cfg(feature = "quic")]
        self.stream_socket().session_established();
        #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
        {
            // A frame carried apart counts no length in its batch (`Self::batch_length_prefixed_for`)
            // and is still lent behind the headroom a stream frame's length takes
            // (`Self::room_apart`), so its block holds that headroom past the batch. Best-effort
            // frames go apart wherever any do.
            #[cfg(feature = "quic")]
            let frame = if self.carries_apart(Reliability::BestEffort) {
                frame.map(|frame| frame.saturating_add(self.framing().headroom()))
            } else {
                frame
            };
            self.tx.hold().ring_moves().shape(&shape, frame);
        }
    }

    // The lanes alone leave in another order than they were handed over: a datagram link's frames are
    // written as they are handed over, and a ring's in the order lent.
    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    pub(crate) fn tx_fence(&self) {
        self.tx.hold().ring_moves().fence();
    }

    // A link whose receive buffer is its pipeline's keeps the session's pool, each buffer a frame
    // of the batch; a framing whose frame grows with what it stuffs keeps its one buffer. The end
    // of the unit that runs the session's Established takes it, where this finds the unit held.
    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    pub(crate) fn shape_rx_pool(&self, shape: wz_session_core::link::RxPoolShape) {
        // A datagram link keeps the one buffer it reads each datagram into whole.
        if self.datagram().is_some() {
            return;
        }
        let Some(len) = self.framing().frame_bound(shape.batch_bytes) else {
            return;
        };
        self.rx.pool.set(Some((shape.buffers, len)));
        if let Some(mut reading) = self.free_reading() {
            self.keep_pool(&mut reading.buf);
        }
    }
}

// The frames of a class the connection carries apart (`StreamSocket::apart_mtu`): the session's
// best-effort frames on a QUIC connection that agreed on the datagram companion, as upstream pairs
// its QUIC link with a datagram link over the same connection
// (`io/zenoh-links/zenoh-link-quic/src/unicast.rs` @ `Ok(LinkUnicast(NewLink::MixedReliability {`).
// Each leaves whole, at once and with no length before it, ahead of whatever the streams owe.
#[cfg(feature = "quic")]
impl<P: PlacedSockets, C: CellFlag> StreamFlow<P, C> {
    /// The longest frame of `class` the connection carries apart, `None` for a class its
    /// streams carry: the reliable class too on a connection with no stream
    /// (`StreamSocket::apart_only`).
    fn apart_mtu(&self, class: Reliability) -> Option<usize> {
        // A datagram link carries both classes alike.
        if self.datagram().is_some() {
            return None;
        }
        match class {
            Reliability::BestEffort => self.stream_socket().apart_mtu(),
            Reliability::Reliable if self.stream_socket().apart_only() => {
                self.stream_socket().apart_mtu()
            }
            Reliability::Reliable => None,
        }
    }

    pub(crate) fn carries_apart(&self, class: Reliability) -> bool {
        self.apart_mtu(class).is_some()
    }

    // A frame carried apart has no length, so the slot's room for one is its own bound too.
    pub(crate) fn link_mtu_for(&self, class: Reliability) -> usize {
        match self.apart_mtu(class) {
            Some(mtu) => mtu.min(self.link_mtu().saturating_sub(self.framing().headroom())),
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
            self.stream_socket().ms_since_apart()
        } else {
            None
        }
    }

    /// The room of a frame carried apart: room in the ring to encode it in, whatever the streams
    /// have published ahead of it, since the connection takes the frame whole and at once. A ring
    /// the streams owe nothing is held only by the frames the session holds lent, which its own
    /// sends settle, so it has room for a message that may join one, and with `lend` only where it
    /// lends (`Self::room_now`). The send half is waited for whatever the
    /// message, as the streams' question waits for it. A link that writes nothing more answers so, as
    /// there; with `lend` the room is taken as it is found.
    fn room_apart(&self, lend: bool) -> (RoomAnswer, Option<TxLent>) {
        let free = RoomAnswer::at_once(LinkRoom::Free);
        let tx = self.tx.hold();
        if self.unwritable() {
            return (RoomAnswer::at_once(LinkRoom::Gone), None);
        }
        let (room, lent) = if lend {
            let lent = tx.region().lend(usize::MAX, self.framing().headroom());
            (lent.is_some(), lent)
        } else {
            (tx.region().has_room() || !self.owes_held(&tx), None)
        };
        if room {
            (free, lent)
        } else {
            (RoomAnswer::at_once(LinkRoom::Congested), None)
        }
    }

    /// Send the frame `start .. start + len` of the reservation lent as `slot` apart, out of the
    /// ring's turn: the connection takes it whole and at once.
    fn send_apart(&self, slot: TxSlot, start: usize, len: usize) -> LinkSendOutcome {
        let tx = self.tx.hold();
        if self.unwritable() {
            tx.ring_moves().abort(slot);
            return LinkSendOutcome::Dropped(LinkDropCause::WriterGone);
        }
        match tx.ring_moves().send_now(slot, start, len, |frame| {
            self.stream_socket().send_apart(frame)
        }) {
            Some(Ok(true)) => LinkSendOutcome::Sent,
            Some(Ok(false)) | None => LinkSendOutcome::Dropped(LinkDropCause::Oversize),
            Some(Err(error)) => {
                self.fail(&tx, error);
                LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
            }
        }
    }
}

// The slot entries the copying send writes a frame through (`crate::link_storage::send_copied`),
// answered as the flow answers them for its link.
impl<P: PlacedSockets, C: CellFlag> crate::link_storage::SlotLink for StreamFlow<P, C> {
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

impl<P: PlacedSockets, C: CellFlag> Drop for StreamFlow<P, C> {
    fn drop(&mut self) {
        // A stream whose place is never let go of keeps its row past its link.
        #[cfg(feature = "placed-reads")]
        if self.rx.place.take().is_some() {
            self.stream_socket().let_go_input(self.rx.spent.take());
        }
        self.read_out();
    }
}

impl<P: PlacedSockets, C: CellFlag> StreamFlow<P, C> {
    pub(crate) fn service(&self) {
        if let Some(peer) = self.datagram() {
            #[cfg(feature = "keeps-rest")]
            self.room_came();
            return self.serve_datagram(peer);
        }
        self.write_rest();
        // A whole batch already held (the last read brought two), or the rest behind a buffer the
        // last read filled, is read without waiting, and a link its owner waits on does not wait
        // here. A link that still owes the stream waits its
        // tick for room instead of for input, and writes on when it has some.
        if !self.gone()
            && !self.input_held()
            && !self.owner_waits_input()
            && !self.waited_to_write()
        {
            self.wait_for_input(self.stream_socket());
        }
    }

    /// [`crate::session_drive::SessionDatagramLink::serve_for_room`]. A datagram's peer is told of no
    /// room, and leaves its link by nothing a read ahead finds.
    #[cfg(all(wz_requests_stay, feature = "keeps-rest"))]
    pub(crate) fn serve_for_room(&self) -> bool {
        if self.datagram().is_some() {
            self.service();
            return false;
        }
        self.write_rest();
        // A read ahead moves what the link holds and takes none of it.
        let unread = || self.rx.held.get().saturating_sub(self.rx.spent.get());
        let before = unread();
        // A link whose peer left writes nothing more, which the room asked of it next says.
        self.read_ahead(crate::session_drive::ReadBy::Sender);
        let came = unread() > before;
        if !self.gone() && !self.owner_waits_input() {
            self.waited_to_write();
        }
        self.took_owed() || came
    }

    /// A tick's wait for the socket's input, by the right its reads go by where no receive holds it
    /// (`StreamSocket::wait_readable_by`).
    fn wait_for_input<W: Side>(&self, socket: &ErasedSocket<P, C, W>) {
        #[cfg(feature = "posted-reads")]
        if let Some(mut reading) = self.free_reading() {
            socket.wait_readable_by(reading.right.lend(), SERVICE_WAIT_MS);
            return;
        }
        socket.wait_readable(SERVICE_WAIT_MS);
    }

    // A stream's wait is its service's whatever its session has due.
    pub(crate) fn service_within(&self, max_wait_us: u64) {
        match self.datagram() {
            Some(peer) => {
                #[cfg(feature = "keeps-rest")]
                self.room_came();
                self.serve_datagram_within(peer, max_wait_us)
            }
            None => self.service(),
        }
    }

    pub(crate) fn uses_wake_budget(&self) -> bool {
        self.datagram()
            .is_some_and(|peer| self.datagram_uses_wake_budget(peer))
    }

    pub(crate) fn holds_input(&self) -> bool {
        self.input_held()
    }

    /// [`crate::session_drive::SessionDatagramLink::part_came`]. A serial line's part tells nothing:
    /// it may be noise, which the check at the end of its frame alone finds.
    pub(crate) fn part_came(&self) -> bool {
        #[cfg(feature = "serial")]
        if matches!(self.framing(), Framing::Stream(StreamFraming::Serial(_))) {
            return false;
        }
        let came = self.rx.behind.get() == Behind::PartCame;
        if came {
            self.rx.behind.set(Behind::Part);
        }
        came
    }

    /// [`crate::session_drive::SessionDatagramLink::held_part`]. A WebSocket's message may be masked, in
    /// frames of its own, until its front reads it whole.
    #[cfg(feature = "hears-parts")]
    pub(crate) fn held_part(&self) -> Option<HeldUnit> {
        if !self.framing().length_prefixed() {
            return None;
        }
        let mut reading = self.rx.reading.try_borrow_mut().ok()?;
        let (bytes, _) = reading.buf.bytes_watched()?;
        let body = self.rx.spent.get().saturating_add(self.headroom());
        let part = bytes.get(body..self.rx.held.get())?;
        // SAFETY: the part lies in the link's own receive buffer, which a receive alone writes, and
        // the session reads it before its next (`SessionDatagramLink::held_part`).
        Some(unsafe { HeldUnit::at(part, 0) })
    }

    #[cfg(feature = "session-unicast-accept")]
    pub(crate) fn may_hold_unread(&self) -> bool {
        let starved = self.starved();
        #[cfg(feature = "udp-listen")]
        if self.datagram().is_some() {
            return self.datagram_socket().may_hold_unread(starved);
        }
        starved
    }

    #[cfg(feature = "session-unicast-accept")]
    pub(crate) fn behind_another(&self) -> bool {
        #[cfg(feature = "udp-listen")]
        let behind = self.datagram().is_some() && self.datagram_socket().behind_another();
        #[cfg(not(feature = "udp-listen"))]
        let behind = false;
        behind
    }

    #[cfg(feature = "session-unicast-accept")]
    pub(crate) fn waits_for_buffer(&self) -> bool {
        let starved = self.starved();
        // A source the read took off a socket the link shares with its port waits for the port,
        // which no wait on the socket finds (`SessionDatagramLink::waits_for_buffer`).
        #[cfg(feature = "udp-listen")]
        let starved =
            starved || (self.datagram().is_some() && self.datagram_socket().holds_port_source());
        starved
    }

    // A stream that failed a write, at this one or before, answers its failure: what the link
    // owes leaves no more, though the link stands until its receive ends it
    // (`Self::owes_its_end`).
    #[cfg(feature = "keeps-rest")]
    pub(crate) fn write_owed_now(&self) -> Result<(), LostCause> {
        self.write_rest();
        self.room_came();
        match self.error.get() {
            Some(first) if self.owes_its_end() => Err(first.cause()),
            _ => Ok(()),
        }
    }

    // Only zenoh's own framing carries the lean transport's length: a framing that frames its
    // messages itself (a WebSocket's, a serial line's) carries a lean unit as any batch, as
    // upstream's lean transport writes a length on a streamed link alone
    // (`io/zenoh-transport/src/unicast/lowlatency/link.rs` @ `if is_streamed {`).
    #[cfg(feature = "transport-lowlatency")]
    pub(crate) fn lean_framing(&self) {
        if self.framing().length_prefixed() {
            self.lean.store(true, Ordering::Release);
        }
    }

    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn input_wait(&self) -> Option<WaitOn> {
        if !self.owner_waits_input() {
            return None;
        }
        match self.datagram() {
            Some(_) => self.datagram_socket().input_wait(),
            None => self.stream_socket().input_wait(),
        }
    }

    // A datagram link's socket has a timer of its own only where its layer keeps one (`dtls`).
    #[cfg(wz_link_steps)]
    pub(crate) fn step_due_ms(&self) -> Option<u64> {
        if self.datagram().is_some() {
            #[cfg(feature = "dtls")]
            return self.datagram_socket().step_due_ms();
            #[cfg(not(feature = "dtls"))]
            return None;
        }
        self.stream_socket().step_due_ms()
    }

    #[cfg(wz_link_steps)]
    pub(crate) fn keeps_timer(&self) -> bool {
        if self.datagram().is_some() {
            #[cfg(feature = "dtls")]
            return self.datagram_socket().keeps_timer();
            #[cfg(not(feature = "dtls"))]
            return false;
        }
        self.stream_socket().keeps_timer()
    }

    // A datagram link's socket is no secure channel's.
    #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
    pub(crate) fn expiry_left_ms(&self) -> Option<u64> {
        if self.datagram().is_some() {
            return None;
        }
        self.stream_socket().expiry_left_ms()
    }

    /// The socket's answer of a step of the program's (`StreamSocket::left_to_step`).
    #[cfg(feature = "app-link")]
    fn steps_elsewhere(&self, stepped: bool) -> Option<bool> {
        match self.datagram() {
            Some(_) => self.datagram_socket().left_to_step(stepped),
            None => self.stream_socket().left_to_step(stepped),
        }
    }

    #[cfg(feature = "app-link")]
    pub(crate) fn is_stepped(&self) -> bool {
        self.steps_elsewhere(false).is_some()
    }

    // Asked of a link that is stepped alone (`BoxedLinkDriver::left_to_step`).
    // Noted before the message is written: its sender holds the place its step sends under, so the
    // note stands beside the message before any step reads either.
    #[cfg(feature = "app-link")]
    pub(crate) fn left_to_step(&self) -> bool {
        let left = self.steps_elsewhere(true) == Some(true);
        if left {
            self.tx.hold().note_for_step(true);
        }
        left
    }

    // What the ring parked is written too, whatever the let-go before found it to owe.
    #[cfg(feature = "app-link")]
    pub(crate) fn step_writes(&self) {
        let tx = self.tx.hold();
        tx.note_for_step(false);
        let Some(peer) = self.datagram() else {
            self.write_owed(&tx);
            return;
        };
        drop(tx);
        self.write_due(peer);
    }

    // Whoever waits for input, room is the socket's alone: the driver queues nothing of its own
    // ahead of it (`wait_for_room` asks the socket too, unless the last write already said the
    // stream had room), so a wait on the socket from outside answers what the session's own wait
    // would.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    //
    // A datagram link owes its socket a write only where it keeps a frame the socket refused
    // (`fragment-pacing`), or its session or a sender does: it waits for room on no other.
    pub(crate) fn room_wait(&self) -> Option<WaitOn> {
        if let Some(_peer) = self.datagram() {
            #[cfg(feature = "fragment-pacing")]
            if _peer.paced.refused() {
                return self.datagram_socket().room_wait();
            }
            #[cfg(feature = "keeps-rest")]
            if self.tx.keeps_for_room() {
                return self.datagram_socket().room_wait();
            }
            #[cfg(wz_datagram_close_waits)]
            if _peer.close.waits() {
                return self.datagram_socket().room_wait();
            }
            #[cfg(feature = "app-link")]
            if self.tx.keeps_for_step() {
                return self.datagram_socket().room_wait();
            }
            return None;
        }
        self.stream_socket().room_wait()
    }

    /// The next unit handed to `f`, as the tests read a link.
    #[cfg(test)]
    pub(crate) fn recv_with(&self, f: &mut dyn FnMut(&[u8])) -> bool {
        self.recv_after(|unit| {
            f(unit);
            AfterUnit::Passed
        })
    }

    /// [`Self::recv_with`], `f` saying what the link does with the unit.
    #[cfg(test)]
    pub(crate) fn recv_after(&self, f: impl FnOnce(&[u8]) -> AfterUnit) -> bool {
        let Some(unit) = self.next_unit() else {
            return false;
        };
        // SAFETY: the unit is the link's until it is told it is over, below.
        let after = f(unsafe { unit.bytes() });
        self.unit_over(unit, after);
        true
    }

    /// Whether the link carries the session's messages yet (`SessionDatagramLink::sealed`): a
    /// datagram link once its socket says so, the cause of its failure the socket's or, where the
    /// socket names none, one the stack gave no number for. A stream was made before its link was.
    #[cfg(feature = "dtls")]
    pub(crate) fn sealed(&self) -> Result<bool, LostCause> {
        if self.datagram().is_none() {
            return Ok(true);
        }
        self.datagram_socket()
            .sealed()
            .map_err(|fault| fault.lost.unwrap_or(LostCause::OsError(0)))
    }

    /// Why the link writes nothing more ([`BoxedLinkDriver::failed_for`]): what ended it, or the first
    /// failure its socket reported, which ends it at its next receive.
    #[cfg(feature = "call-cause")]
    pub(crate) fn failed_for(&self) -> wz_session_core::link::LinkCause {
        let lost = self
            .lost()
            .or_else(|| self.error.get().map(|first| first.cause()));
        lost.map_or(
            wz_session_core::link::LinkCause::UNSTATED,
            LostCause::link_cause,
        )
    }

    pub(crate) fn lost(&self) -> Option<LostCause> {
        match self.stream() {
            // A write told how the connection failed once the receive had read the bare end says
            // more of it.
            #[cfg(feature = "call-cause")]
            Some(state) => state.lost.get().map(|end| {
                self.error
                    .get()
                    .map(|first| first.cause())
                    .filter(|met| {
                        let ended = end.link_cause();
                        ended.met_by_a_send(met.link_cause()) != ended
                    })
                    .unwrap_or(end)
            }),
            #[cfg(not(feature = "call-cause"))]
            Some(state) => state.lost.get(),
            // A datagram link is lost where its socket's failure ends it
            // (`DatagramSocket::lost_cause_of`): asked once a step finds nothing to receive, so
            // what was queued before the failure is read first.
            None => self.error.get().and_then(|fault| fault.lost),
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::erased_socket::{OneOf, OneStream};
    use std::collections::VecDeque;
    use std::vec::Vec;
    use wz_session_core::link::LinkEndpoints;

    /// An accept's answer sorts a refusal of a link's making as the port reads it: no room for
    /// the memory's and the tables' refusals, gone for good for any other; a link written in its
    /// place is answered as one; and a caller that reads the accept as one value is answered the
    /// refusal each answer stands for, none for a link or nothing. Turned red by a refusal sorted
    /// into the other class (a port let go of for a full table, or one asked for ever after it
    /// broke), and by a written link not answered as one.
    #[test]
    fn an_accepts_answer_sorts_a_refusal_and_writes_a_link_made() {
        for refused in [LinkOpenError::Exhausted, LinkOpenError::NoMemory] {
            assert_eq!(Taken::of(refused), Taken::NoRoom, "{refused:?}");
        }
        for refused in [
            LinkOpenError::Unsupported,
            LinkOpenError::Refused,
            LinkOpenError::AddressInUse,
            LinkOpenError::GroupPortShared,
        ] {
            assert_eq!(Taken::of(refused), Taken::Gone, "{refused:?}");
        }
        assert_eq!(Taken::written(Ok(())), Taken::Link);
        assert_eq!(Taken::written(Err(LinkOpenError::NoMemory)), Taken::NoRoom);
        assert_eq!(Taken::Link.refused(), None);
        assert_eq!(Taken::Nothing.refused(), None);
        assert_eq!(Taken::NoRoom.refused(), Some(LinkOpenError::Exhausted));
        assert_eq!(Taken::Gone.refused(), Some(LinkOpenError::Unsupported));
    }

    /// A stream's state holds one framing, and the framing the state of one kind: of a WebSocket or
    /// of a serial line, never of both. Turned red by a field of the state no part accounts for, a
    /// second framing among them, and by a framing that keeps two kinds' state.
    #[test]
    fn a_streams_state_holds_one_framing() {
        use core::mem::{align_of, size_of};
        type Word = <Cell<bool> as CellFlag>::Word;
        type State = StreamState<Cell<bool>>;

        let parts: &[usize] = &[
            size_of::<StreamFraming>(),
            size_of::<Lost>(),
            // How long the close waits, when it gives up and how long it listens to a silent peer,
            // whether it began and ended the stream.
            3 * size_of::<Word>(),
            2 * size_of::<Cell<bool>>(),
            // What the stack last counted of the peer.
            size_of::<core::sync::atomic::AtomicU32>(),
            #[cfg(feature = "handshake-sieve")]
            size_of::<ReadingThrough>(),
            #[cfg(feature = "handshake-sieve")]
            size_of::<bool>(),
            #[cfg(feature = "close-tells-peers")]
            size_of::<u16>(),
        ];
        let held = parts.iter().sum::<usize>();
        assert_eq!(
            size_of::<State>(),
            held.next_multiple_of(align_of::<State>())
        );

        let kinds: &[usize] = &[
            0,
            #[cfg(feature = "ws")]
            size_of::<crate::ws_link::WsFraming>(),
            #[cfg(feature = "serial")]
            size_of::<crate::serial_link::SerialFraming>(),
        ];
        let largest = kinds.iter().copied().max().unwrap_or(0);
        let framing = size_of::<StreamFraming>();
        assert!(
            framing <= largest + align_of::<StreamFraming>(),
            "{framing} of {largest}"
        );
    }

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
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        assert!(matches!(
            plain.listen_for(to, "tcp/127.0.0.1:7447#so_sndbuf=1", None),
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

    /// A dial and a listener that place no socket refuse an endpoint that states where it is bound
    /// or how it is marked before they connect or bind. Turned red by a provided form that drops the
    /// keys and dials anyway (`refuse_stated_options`).
    #[cfg(feature = "link-socket-place")]
    #[test]
    fn a_dial_that_places_nothing_refuses_an_endpoint_that_states_a_place() {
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
        for endpoint in [
            "tcp/127.0.0.1:7447#iface=lo",
            "tcp/127.0.0.1:7447#bind=127.0.0.1:0",
            "tls/127.0.0.1:7447#dscp=8",
        ] {
            assert!(matches!(
                plain.dial_for(to, DialPeer::of(endpoint)),
                Err(LinkOpenError::Unsupported)
            ));
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            assert!(matches!(
                plain.listen_for(to, endpoint, None),
                Err(LinkOpenError::Unsupported)
            ));
        }
        assert_eq!(plain.0.get(), 0, "nothing dialled");
        assert!(matches!(
            plain.dial_for(to, DialPeer::of("tcp/127.0.0.1:7447")),
            Err(LinkOpenError::Refused)
        ));
        assert_eq!(plain.0.get(), 1, "CONTROL: a plain endpoint is dialled");
    }

    /// The pipes the tests hold, each kind its own type: those that wait for room and those that
    /// try their writes, each resetting its peer on a close or not.
    type Pipes = OneOf<
        OneOf<OneStream<Pipe>, OneStream<Pipe<true>>>,
        OneOf<OneStream<Pipe<true, false>>, OneStream<Pipe<false, false>>>,
    >;
    /// The place of the tests' links: each stream they hold one in, as a composer states it, the
    /// pipes and, where the build posts its reads or its writes, the stream that posts them.
    #[cfg(all(feature = "posted-reads", feature = "posted-writes"))]
    type Tested = OneOf<Pipes, OneOf<OneStream<Posting>, OneStream<Sending>>>;
    /// See the form that posts both.
    #[cfg(all(feature = "posted-reads", not(feature = "posted-writes")))]
    type Tested = OneOf<Pipes, OneStream<Posting>>;
    /// See the form that posts both.
    #[cfg(all(not(feature = "posted-reads"), feature = "posted-writes"))]
    type Tested = OneOf<Pipes, OneStream<Sending>>;
    /// See the form that posts both.
    #[cfg(not(any(feature = "posted-reads", feature = "posted-writes")))]
    type Tested = Pipes;

    /// The link the tests make, over the streams of [`Tested`].
    type StreamFlow = super::StreamFlow<Tested>;

    /// The locator pair a reader of the link writes its ends as, `None` while it names none.
    fn endpoints<P: PlacedSockets, C: CellFlag>(
        link: &super::StreamFlow<P, C>,
    ) -> Option<LinkEndpoints> {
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
        #[cfg(feature = "alloc")]
        assert_eq!(tls.kind(), wz_session_core::link::LinkKind::Tls);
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
            assert_eq!(ends.kind(), kind);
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
        #[cfg(feature = "alloc")]
        assert_eq!(ends.kind(), wz_session_core::link::LinkKind::Unixpipe);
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
        #[cfg(feature = "alloc")]
        assert_eq!(ends.kind(), wz_session_core::link::LinkKind::UnixsockStream);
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
    /// A pipe that `RESETS` is closed as a TCP is, read to its peer's end
    /// ([`StreamSocket::CLOSE_WITH_UNREAD_RESETS`]). The state lies apart, so the link holds a
    /// socket of a few words.
    #[derive(Default)]
    pub(super) struct Pipe<const TRIES: bool = false, const RESETS: bool = true>(
        std::boxed::Box<PipeState>,
    );

    impl<const TRIES: bool, const RESETS: bool> core::ops::Deref for Pipe<TRIES, RESETS> {
        type Target = PipeState;

        fn deref(&self) -> &PipeState {
            &self.0
        }
    }

    /// The right to read the socket a test holds alone.
    fn own() -> crate::read_right::ReadRight<'static> {
        // SAFETY: made for one read of the test's own socket, over before the next is made.
        unsafe { crate::read_right::ReadRight::of_one_socket() }
    }

    /// What a [`Pipe`] hands the driver and what the driver did with it.
    #[derive(Default)]
    pub(super) struct PipeState {
        pieces: RefCell<VecDeque<Vec<u8>>>,
        /// After the pieces: the peer closed the stream.
        ends: Cell<bool>,
        /// The next read fails.
        fails: Cell<bool>,
        writes: RefCell<Vec<Vec<u8>>>,
        /// The reads and the waits for input made of the stream, counted past its drop.
        reads: std::rc::Rc<Cell<u32>>,
        waits: std::rc::Rc<Cell<u32>>,
        shut: Cell<bool>,
        /// The connection's two ends, local then peer; `None` is an IPv4 pair.
        ends_at: Option<(SocketAddr, SocketAddr)>,
        /// The peer reads nothing: the stream takes no more bytes, however long it is waited on.
        full: Cell<bool>,
        /// What runs beside the next wait for the stream to take bytes, inside it.
        beside_wait: RefCell<Option<std::boxed::Box<dyn FnOnce()>>>,
        /// Each wait for the stream to take bytes, in microseconds.
        room_waits: RefCell<Vec<u64>>,
        /// How many bytes the writes that do not wait take before the stream would block; `None`
        /// takes them all.
        takes: Cell<Option<usize>>,
        /// The writes made by waiting, by a pipe that does not try.
        waited_writes: Cell<u32>,
        /// The next write that does not wait fails.
        write_fails: Cell<bool>,
        /// The next write that takes bytes is the last: every one behind it fails.
        fails_behind: Cell<bool>,
        /// What the next wait for room leaves the writes that do not wait taking, the peer having
        /// read meanwhile; `None` leaves them as they were.
        room_after_wait: Cell<Option<usize>>,
        /// What every wait for room leaves the writes that do not wait taking, the peer reading
        /// that much by the end of the whole wait; `None` leaves them as they were.
        trickle: Cell<Option<usize>>,
        /// How long such a wait takes; `None` is all of it.
        trickle_us: Cell<Option<u64>>,
        /// How long a wait that finds room says it took, in microseconds.
        room_took_us: Cell<u64>,
        /// The most one frame of its link takes, as the link last told it; `None` before.
        low_water: Cell<Option<usize>>,
        /// How many shutdowns the stream was asked.
        shutdowns: Cell<u32>,
        /// The stream takes the parts of a gathered write in one write, as a socket's `sendmsg`
        /// does; otherwise it writes them as the provided form does, a write each.
        gathers: Cell<bool>,
        /// How many asks of whether the peer has every byte answer that it has not yet.
        undelivered: Cell<u32>,
        /// Each ask of whether the peer has every byte, and the answer.
        delivery_asks: RefCell<Vec<bool>>,
        /// The peer's stack acknowledged every byte written ([`StreamSocket::holds_sent`]).
        acknowledged: Cell<bool>,
        /// What the stack counts of the peer ([`StreamSocket::peer_counts`]).
        counts: Cell<Option<crate::session_drive::PeerCounts>>,
        /// The stream holds input unread where no wait finds it, as a secure channel or the
        /// program's queue may.
        #[cfg(all(
            any(feature = "secure-stream", feature = "app-link"),
            feature = "alloc",
            not(feature = "session-slot")
        ))]
        unread: Cell<bool>,
        /// The connection carries every frame apart, each at most this long, as a QUIC connection
        /// of datagrams alone does; `None` carries them on the stream.
        #[cfg(feature = "quic")]
        apart_only: Cell<Option<usize>>,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) struct Broken;

    /// The host's number a failure of the test's stream carries.
    const BROKEN_NUMBER: i32 = 104;

    impl<const TRIES: bool, const RESETS: bool> StreamSocket for Pipe<TRIES, RESETS> {
        type Error = Broken;
        type Carried = crate::erased_socket::Present;

        fn lost_cause_of(_error: &Broken) -> LostCause {
            LostCause::OsError(BROKEN_NUMBER)
        }

        const WRITES_NOW: bool = TRIES;

        const CLOSE_WITH_UNREAD_RESETS: bool = RESETS;

        // The stream whose write waits is a secure channel's to these tests.
        const TAKES_UNCOUNTED: bool = !TRIES;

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

        #[cfg(feature = "quic")]
        fn apart_mtu(&self) -> Option<usize> {
            self.apart_only.get()
        }

        #[cfg(feature = "quic")]
        fn apart_only(&self) -> bool {
            self.apart_only.get().is_some()
        }

        #[cfg(feature = "quic")]
        fn send_apart(&self, frame: &[u8]) -> Result<bool, Broken> {
            self.writes.borrow_mut().push(frame.to_vec());
            Ok(true)
        }

        fn write(&self, bytes: &[u8]) -> Result<usize, Broken> {
            // A stream whose sending half ended takes nothing more, as a socket's write fails
            // once it was shut for writing.
            if self.shut.get() {
                return Err(Broken);
            }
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
                if self.fails_behind.take() {
                    self.write_fails.set(true);
                }
            }
            Ok(taken)
        }

        fn write_gather(&self, parts: &[&[u8]]) -> Result<usize, Broken> {
            if self.gathers.get() {
                return self.write(&parts.concat());
            }
            let mut taken = 0;
            for part in parts {
                let took = self.write(part)?;
                taken += took;
                if took < part.len() {
                    break;
                }
            }
            Ok(taken)
        }

        fn wait_readable(&self, _timeout_ms: c_int) {
            self.waits.set(self.waits.get() + 1);
        }

        fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
            self.room_waits.borrow_mut().push(timeout_us);
            let beside = self.beside_wait.borrow_mut().take();
            if let Some(beside) = beside {
                let was_shut = self.shut.get();
                beside();
                // The end of the sending half ends the wait, as a socket's poll answers it.
                if self.shut.get() && !was_shut {
                    return (true, 0);
                }
            }
            if let Some(takes) = self.trickle.get() {
                let took_us = self.trickle_us.get().unwrap_or(timeout_us);
                if took_us > timeout_us {
                    return (false, timeout_us);
                }
                self.takes.set(Some(takes));
                return (true, took_us);
            }
            if let Some(takes) = self.room_after_wait.take() {
                self.takes.set(Some(takes));
            }
            let room = !self.full.get() && self.takes.get() != Some(0);
            let took_us = if room {
                self.room_took_us.get()
            } else {
                timeout_us
            };
            (room, took_us)
        }

        fn wait_to_write(&self, timeout_us: u64, input: bool) -> (WriteWake, u64) {
            let (room, took_us) = self.wait_writable(timeout_us);
            if room {
                (WriteWake::Room, took_us)
            } else if self.ends.get() {
                (WriteWake::PeerLeft, 0)
            } else if input && !self.pieces.borrow().is_empty() {
                (WriteWake::Input, 0)
            } else {
                (WriteWake::Spent, took_us)
            }
        }

        fn set_send_low_water(&self, bytes: usize) {
            self.low_water.set(Some(bytes));
        }

        fn try_read_by(
            &self,
            _right: crate::read_right::ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<usize>, Broken> {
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
            self.shutdowns.set(self.shutdowns.get() + 1);
        }

        fn delivered(&self) -> bool {
            assert!(self.shut.get(), "asked only once the sending half ended");
            let left = self.undelivered.get();
            self.undelivered.set(left.saturating_sub(1));
            self.delivery_asks.borrow_mut().push(left == 0);
            left == 0
        }

        fn holds_sent(&self) -> bool {
            assert!(self.shut.get(), "asked only once the sending half ended");
            !self.acknowledged.get()
        }

        fn peer_counts(&self) -> Option<crate::session_drive::PeerCounts> {
            self.counts.get()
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
        /// The link over it: the test's own stream, held in a place that names it beside the pipes.
        type StreamFlow = super::StreamFlow<OneOf<Tested, OneStream<Named>>>;

        impl StreamSocket for Named {
            type Error = Broken;
            type Carried = crate::erased_socket::Present;

            fn lost_cause_of(_: &Broken) -> wz_session_core::link::LostCause {
                wz_session_core::link::LostCause::OsError(0)
            }

            fn ends(&self) -> StreamEnds<'_> {
                self.0.ends()
            }

            fn write(&self, bytes: &[u8]) -> Result<usize, Broken> {
                self.0.write(bytes)
            }

            fn wait_readable(&self, timeout_ms: c_int) {
                self.0.wait_readable(timeout_ms);
            }

            fn try_read_by(
                &self,
                right: crate::read_right::ReadRight<'_>,
                buf: &mut [u8],
            ) -> Result<Option<usize>, Broken> {
                self.0.try_read_by(right, buf)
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
                .expect("the place holds the socket's type")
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
    /// (`None`), which a rule narrowed by `interfaces` reads as matching, and a link held to bounds
    /// that do not hold its set tells none. Turned red by a link that reports its kind's static
    /// subject (`StreamFlow::link_subject` lending `StreamFraming::subject`), by
    /// `StreamEnds::interfaces` asking of the peer's address, by `InterfaceNames::collect` keeping
    /// a NIC the stack named twice twice, or by `StreamFlow::hold_interfaces_to` leaving the set.
    #[cfg(all(
        feature = "link-interfaces",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_stream_link_keeps_the_nics_its_stack_names_for_its_own_end() {
        use wz_session_core::link::LinkKind;

        /// The test's pipe, on a stack that names `lo` the NIC of 10.0.0.2 and no NIC of any
        /// other address, counting what it was asked. Boxed, so it fits the place of the pipe.
        struct OnNic(std::boxed::Box<(Pipe, Cell<u32>)>);
        /// The link over it: the test's own stream, held in a place that names it beside the pipes.
        type StreamFlow = super::StreamFlow<OneOf<Tested, OneStream<OnNic>>>;

        impl StreamSocket for OnNic {
            type Error = Broken;
            type Carried = crate::erased_socket::Present;

            fn lost_cause_of(_: &Broken) -> wz_session_core::link::LostCause {
                wz_session_core::link::LostCause::OsError(0)
            }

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

            fn try_read_by(
                &self,
                right: crate::read_right::ReadRight<'_>,
                buf: &mut [u8],
            ) -> Result<Option<usize>, Broken> {
                self.0 .0.try_read_by(right, buf)
            }

            fn shutdown(&self) {
                self.0 .0.shutdown();
            }
        }

        let link: StreamFlow = link_over(
            OnNic(std::boxed::Box::new((Pipe::default(), Cell::new(0)))),
            buffer(),
            slots(),
        )
        .expect("the place holds the socket's type");
        let subject = link.link_subject().expect("a stream link reports itself");
        assert_eq!(subject.kind, Some(LinkKind::Tcp));
        assert!(
            subject
                .interfaces
                .as_ref()
                .is_some_and(|names| names.iter().eq(["lo"])),
            "the NIC of the stream's own end: {subject:?}"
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
        )
        .expect("the place holds the socket's type");
        assert_eq!(
            link.link_subject()
                .and_then(|subject| subject.interfaces.clone()),
            Some(InterfaceNames::NONE),
            "a stack that names no NIC of the end, the peer's NIC aside"
        );

        let mut held: StreamFlow = link_over(
            OnNic(std::boxed::Box::new((Pipe::default(), Cell::new(0)))),
            buffer(),
            slots(),
        )
        .expect("the place holds the socket's type");
        held.hold_interfaces_to(InterfaceBounds {
            count: 0,
            ..InterfaceBounds::BUILD
        });
        assert_eq!(
            held.link_subject()
                .and_then(|subject| subject.interfaces.clone()),
            None,
            "a NIC past the bounds the link's stack was lent is not told"
        );

        let control: StreamFlow = link_over(Pipe::<false>::default(), buffer(), slots())
            .expect("the place holds the socket's type");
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
        fn stated(ends: StreamEnds<'_>) -> Option<InterfaceNames> {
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
            Some(InterfaceNames::NONE)
        );
        #[cfg(feature = "unixsock-stream")]
        assert_eq!(
            stated(StreamEnds::Socket {
                family: SockFamily::UnixsockStream,
                local: "node.sock",
                peer: "node.sock",
            }),
            Some(InterfaceNames::NONE)
        );
        #[cfg(feature = "vsock")]
        assert_eq!(
            stated(StreamEnds::Socket {
                family: SockFamily::Vsock,
                local: "2:7447",
                peer: "3:7447",
            }),
            InterfaceNames::one(InterfaceBounds::BUILD, "vsock")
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

    /// A stream link over a secure channel keeps the common name its stream names for the peer, in
    /// the subject it reports, asked once where the link was made; a stream that names none leaves
    /// none, as a plain connection's does. Turned red by a link that does not ask its stream
    /// (`StreamSocket::peer_common_name` unread in `StreamFlow::erased_in`), or an erased socket
    /// that does not pass the question on (`erased_socket::no_common_name` in a stream's table).
    #[cfg(all(
        feature = "peer-cert-names",
        feature = "secure-stream",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_stream_link_keeps_the_common_name_its_peer_presented() {
        /// The test's pipe, whose peer presented a certificate naming `.1`, counting what it was
        /// asked. Boxed, so it fits the place of the pipe.
        struct Certified(std::boxed::Box<(Pipe, Option<&'static str>, Cell<u32>)>);
        /// The link over it: the test's own stream, held in a place that names it beside the pipes.
        type StreamFlow = super::StreamFlow<OneOf<Tested, OneStream<Certified>>>;

        impl StreamSocket for Certified {
            type Error = Broken;
            type Carried = crate::erased_socket::Present;

            fn lost_cause_of(_: &Broken) -> wz_session_core::link::LostCause {
                wz_session_core::link::LostCause::OsError(0)
            }

            fn ends(&self) -> StreamEnds<'_> {
                self.0 .0.ends()
            }

            fn peer_common_name(&self, read: &mut dyn FnMut(&str)) {
                self.0 .2.set(self.0 .2.get() + 1);
                if let Some(name) = self.0 .1 {
                    read(name);
                }
            }

            fn write(&self, bytes: &[u8]) -> Result<usize, Broken> {
                self.0 .0.write(bytes)
            }

            fn wait_readable(&self, timeout_ms: c_int) {
                self.0 .0.wait_readable(timeout_ms);
            }

            fn try_read_by(
                &self,
                right: crate::read_right::ReadRight<'_>,
                buf: &mut [u8],
            ) -> Result<Option<usize>, Broken> {
                self.0 .0.try_read_by(right, buf)
            }

            fn shutdown(&self) {
                self.0 .0.shutdown();
            }
        }

        let named: StreamFlow = link_over(
            Certified(std::boxed::Box::new((
                Pipe::default(),
                Some("router.example"),
                Cell::new(0),
            ))),
            buffer(),
            slots(),
        )
        .expect("the place holds the socket's type");
        let subject = named.link_subject().expect("a stream link reports itself");
        assert_eq!(subject.cert_common_name.as_deref(), Some("router.example"));
        assert!(named.link_subject().is_some());
        assert_eq!(
            named.held::<Certified>().0 .2.get(),
            1,
            "asked once, where the link was made"
        );

        let unnamed: StreamFlow = link_over(
            Certified(std::boxed::Box::new((Pipe::default(), None, Cell::new(0)))),
            buffer(),
            slots(),
        )
        .expect("the place holds the socket's type");
        let subject = unnamed
            .link_subject()
            .expect("a stream link reports itself");
        assert_eq!(subject.cert_common_name, None, "a peer that named none");
        assert_eq!(unnamed.held::<Certified>().0 .2.get(), 1);
    }

    /// A link over a stream that holds input of its own unread (a secure channel's records, the
    /// program's queue) holds input, whether its owner waits for it or its own loop does, so its
    /// reader reads it without a wait and a step's report is due at once; once the stream holds
    /// none, it holds none either. Turned red by a link that does not ask the stream
    /// (`StreamSocket::holds_unread` unread in `StreamFlow::input_held`), one that asks it only
    /// where its owner waits, or an erased socket that does not pass the question on.
    #[cfg(all(
        any(feature = "secure-stream", feature = "app-link"),
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_link_holds_what_its_stream_holds_unread_whoever_waits_for_it() {
        /// The test's pipe, naming its wait and holding unread what its state says.
        struct Sealed(Pipe);
        /// The link over it: the test's own stream, held in a place that names it beside the pipes.
        type StreamFlow = super::StreamFlow<OneOf<Tested, OneStream<Sealed>>>;

        impl StreamSocket for Sealed {
            type Error = Broken;
            type Carried = crate::erased_socket::Present;

            fn lost_cause_of(_: &Broken) -> wz_session_core::link::LostCause {
                wz_session_core::link::LostCause::OsError(0)
            }

            fn ends(&self) -> StreamEnds<'_> {
                self.0.ends()
            }

            fn write(&self, bytes: &[u8]) -> Result<usize, Broken> {
                self.0.write(bytes)
            }

            fn wait_readable(&self, timeout_ms: c_int) {
                self.0.wait_readable(timeout_ms);
            }

            fn try_read_by(
                &self,
                right: crate::read_right::ReadRight<'_>,
                buf: &mut [u8],
            ) -> Result<Option<usize>, Broken> {
                self.0.try_read_by(right, buf)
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
            link_over(Sealed(pipe), buffer(), slots()).expect("the place holds the socket's type")
        }

        for owner_waits in [true, false] {
            let mut link = made(true);
            if owner_waits {
                link.wait_by_owner();
            }
            assert!(
                link.holds_input(),
                "owner waits {owner_waits}: what the stream holds unread is input"
            );
            link.held::<Sealed>().0.unread.set(false);
            assert!(
                !link.holds_input(),
                "owner waits {owner_waits}: and none once it holds none"
            );
        }
    }

    /// A stream that names only its input's handle names its room by the same handle, so a link
    /// over it names its room whoever waits for its input. Turned red by a provided
    /// `StreamSocket::room_wait` that names nothing.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_stream_that_names_its_input_names_its_room_by_the_same_handle() {
        /// The test's pipe, naming its input's handle and nothing more.
        struct Named(Pipe);
        /// The link over it: the test's own stream, held in a place that names it beside the pipes.
        type StreamFlow = super::StreamFlow<OneOf<Tested, OneStream<Named>>>;

        impl StreamSocket for Named {
            type Error = Broken;
            type Carried = crate::erased_socket::Present;

            fn lost_cause_of(_: &Broken) -> wz_session_core::link::LostCause {
                wz_session_core::link::LostCause::OsError(0)
            }

            fn ends(&self) -> StreamEnds<'_> {
                self.0.ends()
            }

            fn write(&self, bytes: &[u8]) -> Result<usize, Broken> {
                self.0.write(bytes)
            }

            fn wait_readable(&self, timeout_ms: c_int) {
                self.0.wait_readable(timeout_ms);
            }

            fn try_read_by(
                &self,
                right: crate::read_right::ReadRight<'_>,
                buf: &mut [u8],
            ) -> Result<Option<usize>, Broken> {
                self.0.try_read_by(right, buf)
            }

            fn shutdown(&self) {
                self.0.shutdown();
            }

            fn input_wait(&self) -> Option<WaitOn> {
                Some(WaitOn::Socket(PIPE_HANDLE))
            }
        }

        let link: StreamFlow = link_over(Named(Pipe::default()), buffer(), slots())
            .expect("the place holds the socket's type");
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

    impl<P: crate::erased_socket::PlacedSockets> super::StreamFlow<P> {
        /// The test's socket the link holds, read as the type it was placed as: every test's
        /// link, a datagram socket's too (`crate::udp_link`'s tests).
        pub(crate) fn held<S: 'static>(&self) -> &S {
            match self.datagram() {
                Some(_) => self.datagram_socket().peek::<S>(),
                None => self.stream_socket().peek::<S>(),
            }
        }

        /// What the test's [`Pipe`] the link holds recorded, whether it tries its writes or not
        /// and whether its close resets or not.
        fn pipe(&self) -> &PipeState {
            match (
                self.stream_socket().writes_now(),
                self.stream_socket().close_with_unread_resets(),
            ) {
                (true, true) => &self.held::<Pipe<true>>().0,
                (false, true) => &self.held::<Pipe<false>>().0,
                (true, false) => &self.held::<Pipe<true, false>>().0,
                (false, false) => &self.held::<Pipe<false, false>>().0,
            }
        }
    }

    type Link = StreamFlow;

    /// A link whose buffer takes a batch of 32 bytes behind its length.
    fn link() -> Link {
        StreamFlow::over(Pipe::<false>::default(), buffer(), slots())
            .expect("the place holds the socket's type")
    }

    /// A link whose buffers are its pipeline's, as `PipelineBuffers` opens one: a receive buffer of
    /// `len` bytes of its own and loose records of up to `len`.
    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    fn piped(len: usize) -> Link {
        StreamFlow::over(
            Pipe::<false>::default(),
            RxRegion::kept(1, len).expect("the heap has room"),
            TxRegion::lanes(len).expect("the heap has room"),
        )
        .expect("the place holds the socket's type")
    }

    /// The queue an established session shapes a link's records into: `qos`, every lane two
    /// batches of 64 bytes, made at the shape.
    #[cfg(any(
        feature = "handshake-sieve",
        all(feature = "link-pipeline", not(feature = "session-slot"))
    ))]
    fn shaped_queue(qos: bool) -> wz_session_core::link::TxQueueShape {
        use wz_session_core::link::{QueueAllocation, TxPipeline, TxQueueShape};
        TxQueueShape {
            sizes: [2; Priority::NUM],
            qos,
            batch_bytes: 64,
            queue_unit_bytes: 64,
            pipeline: TxPipeline {
                allocation: QueueAllocation::Init,
                ..TxPipeline::DEFAULT
            },
        }
    }

    /// A link whose records are lanes takes the established queue's shape there: every block made
    /// at the shape under `init`, and a frame held to a block, the frame of the negotiated batch,
    /// where a loose record held the session's batch. Turned red by a shape that does not reach the
    /// link's records (`StreamFlow::shape_tx_queue`).
    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    #[test]
    fn a_piped_link_takes_its_queues_shape_in_its_records() {
        let link = piped(256);
        assert_eq!(
            link.tx.slot_len(),
            256,
            "a loose record holds the session's batch"
        );
        link.shape_tx_queue(shaped_queue(false));
        assert_eq!(link.tx.slot_len(), 64, "a block is the batch's frame");
        assert_eq!(link.tx.hold().region().slots(), 2, "one lane of two blocks");
        assert_eq!(
            link.send_blocking(b"abc", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert_eq!(*link.pipe().writes.borrow(), [batch(b"abc")]);
    }

    /// A link whose records are lanes, over a connection that carries every frame apart with no
    /// length before it, lends a frame of the whole batch it was shaped to behind the headroom it
    /// lends every frame with, as that batch counts no length for such a frame. Turned red by a
    /// block of the batch alone (`StreamFlow::shape_tx_queue`), which lends the headroom less: a
    /// frame of the batch then finds no slot in a build that sends only from lent slots.
    #[cfg(all(
        feature = "quic",
        feature = "link-pipeline",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_piped_link_that_carries_its_frames_apart_lends_a_whole_batch_behind_its_headroom() {
        let link = piped(256);
        link.pipe().apart_only.set(Some(64));
        link.shape_tx_queue(shaped_queue(false));
        let wait = RoomWait::Drop { wait_us: 0 };
        for class in [Reliability::Reliable, Reliability::BestEffort] {
            let (room, lent) = link.wait_for_room_lent(class, Priority::Data, wait);
            assert!(matches!(room.room, LinkRoom::Free), "{class:?}");
            let lent = lent.expect("a block for the frame carried apart");
            assert_eq!(
                lent.len - lent.grant.headroom,
                64,
                "{class:?}: the whole batch behind the headroom"
            );
            link.tx_slot_abort(lent.grant.slot);
        }
    }

    /// The Close a link writes last leaves behind a frame its session holds lent, whichever lane
    /// that frame is in. Turned red by a Close lent in the control lane, ahead of the data lane
    /// (`StreamFlow::tx_last` lending as `tx_lend` does).
    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    #[test]
    fn a_piped_links_close_leaves_behind_a_frame_held_lent() {
        let link = piped(256);
        link.shape_tx_queue(shaped_queue(true));
        let open = link.tx_lend(4, Priority::Data).expect("a data record");
        assert_eq!(link.tx_last(&[0x03, 0x00]), LinkSendOutcome::Sent);
        assert!(
            link.pipe().writes.borrow().is_empty(),
            "the Close waits for the frame held lent"
        );
        // SAFETY: the record was lent above for four bytes behind its headroom.
        unsafe {
            core::ptr::copy_nonoverlapping(b"data".as_ptr(), open.base.add(open.grant.headroom), 4)
        };
        assert_eq!(
            link.tx_slot_send(
                open.grant.slot,
                open.grant.headroom,
                4,
                Reliability::Reliable,
                Priority::Data
            ),
            LinkSendOutcome::Sent
        );
        assert_eq!(
            *link.pipe().writes.borrow(),
            [batch(b"data"), batch(&[0x03, 0x00])]
        );
    }

    /// A Control message a stream had no room for leaves behind the data its session handed over
    /// before the fence, whatever the lanes' order, and ahead of what was handed over after it: a
    /// retraction does not reach the peer before the puts sent on what it retracts, nor a put
    /// before the declaration it is sent on. Turned red by a link that does not pass the fence on
    /// to its lanes (`LinkBody::tx_fence`), or by a reader that takes the control lane first all
    /// the same (`TxLanes::fence`).
    #[cfg(all(
        feature = "keeps-rest",
        feature = "link-pipeline",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_piped_links_control_frame_waits_for_the_data_handed_over_before_its_fence() {
        use crate::link_body::LinkBody;
        use wz_session_core::link::BoxedLinkDriver;

        let link: LinkBody<Tested> = LinkBody::Flow(
            StreamFlow::over(
                Pipe::<true>::default(),
                RxRegion::kept(1, 256).expect("the heap has room"),
                TxRegion::lanes(256).expect("the heap has room"),
            )
            .expect("the place holds the socket's type"),
        );
        let LinkBody::Flow(flow) = &link else {
            panic!("the test's link is made over a stream");
        };
        link.shape_tx_queue(shaped_queue(true));
        flow.pipe().takes.set(Some(0));
        let send = |bytes: &[u8], priority: Priority| {
            assert_eq!(
                link.send_prioritized(bytes, Reliability::Reliable, priority),
                LinkSendOutcome::Sent,
                "the link keeps what its stream does not take"
            );
        };
        send(b"put", Priority::Data);
        link.tx_fence();
        send(b"undeclare", Priority::Control);
        send(b"after", Priority::RealTime);
        assert!(flow.pipe().writes.borrow().concat().is_empty());

        flow.pipe().takes.set(None);
        flow.service();
        assert_eq!(
            flow.pipe().writes.borrow().concat(),
            [batch(b"put"), batch(b"undeclare"), batch(b"after")].concat()
        );
    }

    /// A link whose receive buffer is its pipeline's keeps the pool its session tells it of: as
    /// many buffers as it was told, each the frame of the negotiated batch, what it held unread
    /// carried to the front of the first, and its batch bounded by a buffer from then on. Turned
    /// red by a link that keeps the buffer it read the handshake into
    /// (`StreamFlow::shape_rx_pool` not reaching `keep_pool`), or by a pool that loses the bytes
    /// read behind the last batch.
    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    #[test]
    fn a_piped_link_keeps_the_receive_pool_its_session_tells_it_of() {
        let link = piped(256);
        let mut both = batch(b"first");
        both.extend(batch(b"second"));
        queue(&link, &both);
        assert_eq!(received(&link), Some(b"first".to_vec()));
        link.shape_rx_pool(wz_session_core::link::RxPoolShape {
            buffers: 3,
            batch_bytes: 64,
        });
        assert_eq!(link.rx.reading.borrow().buf.buffers(), 3);
        assert_eq!(link.rx.len(), 64, "a batch bounded by a buffer of the pool");
        assert_eq!(
            received(&link),
            Some(b"second".to_vec()),
            "carried to the pool"
        );
    }

    /// A pool waits while the link holds more unread than one of its buffers takes, and is taken at
    /// the end of the receive that reads it down. Turned red by a pool taken over bytes it cannot
    /// hold (`keep_pool` without its bound on the unread bytes).
    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    #[test]
    fn a_piped_link_takes_its_pool_once_what_it_holds_unread_fits() {
        let link = piped(256);
        let mut three = batch(&[1; 20]);
        three.extend(batch(&[2; 20]));
        three.extend(batch(&[3; 20]));
        queue(&link, &three);
        assert_eq!(received(&link), Some(std::vec![1; 20]));
        link.shape_rx_pool(wz_session_core::link::RxPoolShape {
            buffers: 2,
            batch_bytes: 32,
        });
        assert_eq!(
            link.rx.reading.borrow().buf.buffers(),
            1,
            "44 bytes unread wait"
        );
        assert_eq!(received(&link), Some(std::vec![2; 20]));
        assert_eq!(
            link.rx.reading.borrow().buf.buffers(),
            2,
            "22 bytes unread fit"
        );
        assert_eq!(received(&link), Some(std::vec![3; 20]));
    }

    /// A pool waits while the session holds a unit, which lies in the buffer the link would let go
    /// of, and is taken as the unit is over, a batch kept moved with it. Turned red by a pool taken
    /// under a held unit (`shape_rx_pool` past `free_reading`), and by one that loses the batch.
    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    #[test]
    fn a_piped_link_takes_its_pool_once_its_session_holds_no_unit() {
        let link = piped(256);
        queue(&link, &batch(b"kept"));
        assert!(link.recv_after(|unit| {
            link.shape_rx_pool(wz_session_core::link::RxPoolShape {
                buffers: 3,
                batch_bytes: 64,
            });
            assert_eq!(link.rx.reading.borrow().buf.buffers(), 1, "held");
            assert_eq!(unit, b"kept");
            AfterUnit::Keep
        }));
        assert_eq!(link.rx.reading.borrow().buf.buffers(), 3, "over: the pool");
        assert!(link.holds_input());
        assert_eq!(received(&link), Some(b"kept".to_vec()), "handed again");
    }
    /// A link whose receive buffer is not its pipeline's keeps it whatever pool it is told of.
    /// Turned red by a pool taken in place of a table's buffer (`keep_pool` without `is_kept`).
    #[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
    #[test]
    fn a_link_over_a_tables_buffer_keeps_it_whatever_pool_it_is_told_of() {
        let link = link();
        link.shape_rx_pool(wz_session_core::link::RxPoolShape {
            buffers: 3,
            batch_bytes: 16,
        });
        assert_eq!(link.rx.reading.borrow().buf.buffers(), 1);
        assert_eq!(link.rx.len(), 34);
    }

    /// A link written where it lies, as a stack opens one in a cell, is the link a value is: it
    /// lies where it was handed, its receive holds nothing over the buffer it was given, and its
    /// loop waits on its stream as a link made by value does. Turned red by a field
    /// `framed_in` leaves unwritten or writes other than `framed` did.
    #[test]
    fn a_stream_link_written_where_it_lies_is_the_link_a_value_is() {
        let mut place = core::mem::MaybeUninit::<Link>::uninit();
        let at = place.as_ptr();
        let link = Link::over_in(&mut place, Pipe::<false>::default(), buffer(), slots())
            .expect("the place holds the socket's type");
        assert!(core::ptr::eq(link, at), "the link lies where it was handed");
        let value = self::link();
        assert_eq!(link.rx.len(), value.rx.len(), "the buffer it was given");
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

    /// A link over a stream of a type its place does not hold is refused at its open as one the
    /// build cannot open, with no panic. The CONTROL is the same stream in a place that names it.
    /// Turned red by an open that panics on a socket its place gives no rank, or that holds one.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_link_over_a_stream_its_place_does_not_hold_is_refused_as_unsupported() {
        /// The test's pipe, as a stream no place of [`Tested`] names.
        struct Unnamed(Pipe);

        impl StreamSocket for Unnamed {
            type Error = Broken;
            type Carried = crate::erased_socket::Present;

            fn lost_cause_of(_: &Broken) -> wz_session_core::link::LostCause {
                wz_session_core::link::LostCause::OsError(0)
            }

            fn ends(&self) -> StreamEnds<'_> {
                self.0.ends()
            }

            fn write(&self, bytes: &[u8]) -> Result<usize, Broken> {
                self.0.write(bytes)
            }

            fn wait_readable(&self, timeout_ms: c_int) {
                self.0.wait_readable(timeout_ms);
            }

            fn try_read_by(
                &self,
                right: crate::read_right::ReadRight<'_>,
                buf: &mut [u8],
            ) -> Result<Option<usize>, Broken> {
                self.0.try_read_by(right, buf)
            }

            fn shutdown(&self) {
                self.0.shutdown();
            }
        }

        let refused: Result<StreamFlow, LinkOpenError> =
            link_over(Unnamed(Pipe::default()), buffer(), slots());
        assert!(matches!(refused, Err(LinkOpenError::Unsupported)));
        let named: Result<super::StreamFlow<OneOf<Tested, OneStream<Unnamed>>>, LinkOpenError> =
            link_over(Unnamed(Pipe::default()), buffer(), slots());
        assert!(
            named.is_ok(),
            "CONTROL: a place that names the stream holds it"
        );
    }

    /// A link of [`Link`]'s buffers over a stream that writes without waiting.
    type Trying = StreamFlow;

    /// A link as [`link`] makes one, over a stream that writes without waiting.
    fn trying() -> Trying {
        StreamFlow::over(Pipe::<true>::default(), buffer(), slots())
            .expect("the place holds the socket's type")
    }

    pub(super) fn batch(bytes: &[u8]) -> Vec<u8> {
        let mut out = (bytes.len() as u16).to_le_bytes().to_vec();
        out.extend_from_slice(bytes);
        out
    }

    fn queue(link: &StreamFlow, piece: &[u8]) {
        link.pipe().pieces.borrow_mut().push_back(piece.to_vec());
    }

    fn received<P: crate::erased_socket::PlacedSockets>(
        link: &super::StreamFlow<P>,
    ) -> Option<Vec<u8>> {
        let mut got = None;
        link.recv_with(&mut |bytes| got = Some(bytes.to_vec()));
        got
    }

    /// The units a session that reads on is handed for as long as `link` holds more.
    fn read_on<P: crate::erased_socket::PlacedSockets>(
        link: &super::StreamFlow<P>,
    ) -> Vec<Vec<u8>> {
        let mut read = Vec::new();
        let mut next = link.next_unit();
        while let Some(unit) = next {
            // SAFETY: the link stands, and the unit is over below.
            read.push(unsafe { unit.bytes() }.to_vec());
            next = link.unit_after(unit, WalkedBy::READER).ok();
        }
        read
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
            &[batch(b"abc")],
            "the lean frame waits behind the slot lent before it"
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
        assert_eq!(
            link.pipe().writes.borrow().as_slice(),
            &[batch(b"abc"), lean_batch(b"abc")],
            "and leaves as that slot is let go"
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
        assert_eq!(link.lost(), Some(LostCause::Unreadable));
    }

    /// The fields of an InitSyn of a client whose zid is four bytes, with its resolution and batch
    /// and an extension chain, then an authentication extension of 100 bytes, as a peer whose
    /// credentials this session does not hold sends it, then the patch extension, which ends the
    /// chain; and the same InitSyn without the authentication extension.
    fn init_syn_with_auth() -> (Vec<u8>, Vec<u8>) {
        let head = [0xc1, 0x09, 0x32, 1, 2, 3, 4, 0x2a, 0x40, 0x00];
        let patch = [0x27, 1];
        let mut auth = std::vec![0xc3, 100];
        auth.resize(102, 0x5a);
        (
            [&head[..], &auth, &patch].concat(),
            [&head[..], &patch].concat(),
        )
    }

    /// A handshake message longer than the buffer is read through: the session is handed it
    /// without the extension it does not run, the link stands, and the batch behind it on the
    /// stream is read after it, whole, whether the stream hands both over at once or a byte at a
    /// time. A unit as long that is no handshake message still ends the link. Turned red by a link
    /// that ends on every unit past its buffer, or reads past the unit it reads through into the
    /// next.
    #[cfg(feature = "handshake-sieve")]
    #[test]
    fn a_handshake_longer_than_the_buffer_is_read_through_and_the_next_batch_after_it() {
        let (wire, without) = init_syn_with_auth();
        assert!(
            wire.len() > 32,
            "CONTROL: the message passes the link's batch of 32 bytes"
        );
        let stream = [batch(&wire), batch(b"next")].concat();
        for piece in [stream.len(), 1] {
            let link = link();
            for part in stream.chunks(piece) {
                queue(&link, part);
            }
            assert_eq!(received(&link), Some(without.clone()), "pieces of {piece}");
            assert_eq!(received(&link), Some(b"next".to_vec()), "pieces of {piece}");
            assert_eq!(link.lost(), None, "pieces of {piece}");
        }
        let link = link();
        let mut frame = std::vec![0x05; 40];
        frame[1] = 0;
        queue(&link, &batch(&frame));
        assert_eq!(received(&link), None);
        assert_eq!(link.lost(), Some(LostCause::Unreadable));
    }

    /// A link its session shaped, whose handshake is over, ends on a length past its buffer as that
    /// length comes, with no byte behind it. CONTROL: one still in its handshake waits for the
    /// message's header, which says whether the unit is read through. Turned red by an
    /// established link that waits for it too.
    #[cfg(feature = "handshake-sieve")]
    #[test]
    fn a_length_past_the_buffer_alone_ends_a_link_past_its_handshake() {
        for (established, lost) in [(false, None), (true, Some(LostCause::Unreadable))] {
            let link = link();
            if established {
                link.shape_tx_queue(shaped_queue(false));
            }
            queue(&link, &[0xff, 0xff]);
            assert_eq!(received(&link), None);
            assert_eq!(link.lost(), lost, "established {established}");
        }
    }

    /// A receive of a batch that fits the buffer, whole or in parts, reads nothing of the state of
    /// a unit read through, before the link read one and after. The CONTROL is the handshake
    /// longer than the buffer, whose receives read it. Turned red by a receive that asks the state
    /// itself whether there is such a unit (`ReadingThrough::is_on`).
    #[cfg(feature = "handshake-sieve")]
    #[test]
    fn a_batch_that_fits_is_received_with_no_look_at_the_state_of_a_unit_read_through() {
        let looks = |link: &StreamFlow, stream: &[u8], piece: usize| {
            for part in stream.chunks(piece) {
                queue(link, part);
            }
            let looked = || link.through().expect("a stream link").looked.get();
            let before = looked();
            let got = received(link);
            (got, looked() - before)
        };
        let (wire, without) = init_syn_with_auth();
        for piece in [64, 1] {
            let link = link();
            let fits = (Some(b"fits".to_vec()), 0);
            assert_eq!(
                looks(&link, &batch(b"fits"), piece),
                fits,
                "pieces of {piece}"
            );
            let (got, read) = looks(&link, &batch(&wire), piece);
            assert_eq!(got, Some(without.clone()), "pieces of {piece}");
            assert!(read > 0, "CONTROL: pieces of {piece}");
            assert_eq!(
                looks(&link, &batch(b"fits"), piece),
                fits,
                "pieces of {piece}"
            );
        }
    }

    /// A handshake message longer than the buffer ends the link as any unit past it does, and
    /// nothing of it or of the batch behind it is handed over, on a link its session keeps from
    /// reading it through and in a build without the sieve, as zenoh-pico refuses a length its
    /// buffer cannot take. Turned red by such a link that reads the message through
    /// (`read_handshakes_through` not read by the receive), or stands after it.
    #[test]
    fn a_link_kept_from_reading_through_ends_on_a_handshake_longer_than_the_buffer() {
        let (wire, _) = init_syn_with_auth();
        assert!(
            wire.len() > 32,
            "CONTROL: the message passes the link's batch of 32 bytes"
        );
        #[cfg(feature = "handshake-sieve")]
        let link = {
            let mut link = link();
            link.read_handshakes_through(false);
            link
        };
        #[cfg(not(feature = "handshake-sieve"))]
        let link = link();
        queue(&link, &[batch(&wire), batch(b"next")].concat());
        assert_eq!(received(&link), None);
        assert_eq!(link.lost(), Some(LostCause::Unreadable));
        assert_eq!(
            received(&link),
            None,
            "nothing is read after the link ended"
        );
    }

    /// A unit read through leaves the buffer as it was where nothing of its batch is held yet, and a
    /// start with fewer than its head behind it, however far past the buffer, is refused with the
    /// buffer as it was. Turned red by a step that writes outside the unit, or by a refusal that
    /// is a panic.
    #[cfg(feature = "handshake-sieve")]
    #[test]
    fn a_unit_read_through_from_past_the_buffer_is_refused_with_no_panic() {
        const UNIT: u16 = 40;
        let link = link();
        let held = 8;
        let through = link
            .framing()
            .through(&UNIT.to_le_bytes(), link.rx.len())
            .expect("a length starts a unit of this framing");
        let mut bytes = [0xee_u8; 16];
        assert_eq!(
            link.through_step(through, &mut bytes, held - 2, held),
            Ok(held)
        );
        assert_eq!(bytes, [0xee; 16]);
        for (start, held) in [
            (held - 1, held),
            (held, held),
            (held - 2, bytes.len() + 1),
            (usize::MAX - 1, held),
            (usize::MAX, held),
        ] {
            assert_eq!(
                link.through_step(through, &mut bytes, start, held),
                Err(Front::Refused),
                "start {start}, held {held}"
            );
            assert_eq!(bytes, [0xee; 16], "start {start}, held {held}");
        }
    }

    /// A closing link reads what its peer still sends to the peer's end into a scratch of its own,
    /// in as many reads as that takes, and leaves its receive's buffer as it stands: the part of a
    /// batch it holds stays held. A peer that has not ended leaves it reading. Turned red by a
    /// read that takes its peer's quiet for its end, or one that reads into the receive's buffer
    /// (`StreamFlow::read_peer`).
    #[test]
    fn a_closing_link_reads_its_peer_to_its_end_apart_from_its_buffer() {
        let link = link();
        queue(&link, &batch(b"part")[..3]);
        assert_eq!(
            received(&link),
            None,
            "CONTROL: the part of a batch is held"
        );
        let held = link.rx.held.get();
        queue(&link, &[1; 150]);
        link.pipe().shut.set(true);
        assert_eq!(
            link.read_peer(own()),
            PeerRead::Spoke,
            "the peer has not ended"
        );
        assert_eq!(link.read_peer(own()), PeerRead::Quiet, "nor has it since");
        assert!(
            link.pipe().pieces.borrow().is_empty(),
            "all the peer sent was read"
        );
        queue(&link, &[2; 10]);
        link.pipe().ends.set(true);
        assert_eq!(
            link.read_peer(own()),
            PeerRead::Ended,
            "read to the peer's end"
        );
        assert!(link.pipe().pieces.borrow().is_empty());
        assert_eq!(link.rx.held.get(), held, "the part held stays as it was");
    }

    /// One turn reads its peer at most `CLOSE_READS_PER_TURN` times, so a peer that sends without
    /// pause leaves the close its clock; the next turn reads on to the peer's end. Turned red by a
    /// turn that reads until its peer pauses.
    #[test]
    fn a_closing_link_reads_its_peer_a_bounded_number_of_times_a_turn() {
        let link = link();
        for _ in 0..=CLOSE_READS_PER_TURN {
            queue(&link, &[4]);
        }
        link.pipe().ends.set(true);
        assert_eq!(
            link.read_peer(own()),
            PeerRead::More,
            "the turn's reads ran out"
        );
        assert_eq!(link.pipe().pieces.borrow().len(), 1, "one piece left");
        assert_eq!(
            link.read_peer(own()),
            PeerRead::Ended,
            "the next turn reads to the end"
        );
    }

    /// A closing link whose reads are posted into its buffer reads its peer in the call, as it
    /// reads such a stream into a pool's buffer, and the read posted into its buffer stands as it
    /// was. Turned red by a close that takes or posts a read into the buffer
    /// (`StreamFlow::read_peer`).
    #[cfg(feature = "posted-reads")]
    #[test]
    fn a_closing_link_whose_reads_are_posted_reads_its_peer_in_the_call() {
        let link = posting();
        assert_eq!(posting_received(&link), None, "CONTROL: nothing arrived");
        assert_eq!(link.held::<Posting>().posted_read(), PostedRead::Pending);
        link.held::<Posting>()
            .arriving
            .borrow_mut()
            .extend([batch(b"one"), batch(b"two")].concat());
        assert_eq!(
            link.read_peer(own()),
            PeerRead::Spoke,
            "the peer has not ended"
        );
        assert!(
            link.held::<Posting>().arriving.borrow().is_empty(),
            "all the peer sent was read"
        );
        assert!(link.held::<Posting>().in_call.get() > 0, "read in the call");
        assert_eq!(
            link.held::<Posting>().posts.get(),
            1,
            "no read posted beside the one that stands"
        );
        assert_eq!(link.held::<Posting>().posted_read(), PostedRead::Pending);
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
            .expect("the place holds the socket's type")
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

    /// A pooled link whose read filled its buffer with whole batches gives the buffer back once
    /// they are handed over, and still holds input: the read filled the room it was given, so the
    /// stack may hold more, and the next receive reads it with no wait, as a socket's readiness is
    /// read off its last read. A read short of its room says the stack held no more. CONTROL: a
    /// stack that held exactly the buffer's room is found empty by that next read, which leaves
    /// nothing held, so the link waits. Turned red by a pooled buffer spent to its end answered as
    /// no input (the link waits, and the wait finds the stack ready at once), or by a short read
    /// answered as input.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_pooled_buffer_spent_to_its_end_behind_a_filled_read_holds_input() {
        let full = batch(&[1; POOL_BUFFER_BYTES - 2]);
        assert_eq!(full.len(), POOL_BUFFER_BYTES, "one batch fills the buffer");

        let buffers = pool(2);
        let link = pooled(buffers);
        queue(&link, &full);
        queue(&link, &batch(b"two"));
        assert_eq!(received(&link), Some(full[2..].to_vec()));
        assert_eq!(buffers.in_use(), 0, "the buffer spent to its end went back");
        assert!(
            link.holds_input(),
            "the read filled its room: more may follow"
        );
        let reads = link.pipe().reads.get();
        assert_eq!(received(&link).as_deref(), Some(&b"two"[..]));
        assert_eq!(link.pipe().reads.get(), reads + 1, "read with no wait");
        assert!(!link.holds_input(), "a read short of its room: no more");

        let control = pooled(pool(2));
        queue(&control, &full);
        assert_eq!(received(&control), Some(full[2..].to_vec()));
        assert!(control.holds_input());
        assert_eq!(
            received(&control),
            None,
            "CONTROL: the stack held nothing more"
        );
        assert!(!control.holds_input(), "CONTROL: so the link waits");
    }

    /// A link that gave its buffer back while another of the pool waits for one ends its walk there,
    /// holding input, and the other takes the buffer; it reads on at its next turn. CONTROL: with none
    /// waiting, and where the buffer holds a batch more, the walk goes on. Turned red by a walk that
    /// takes the buffer it gave back again (`Self::unit_after_read`), or by one that ends with part of
    /// its buffer unread, which would keep the buffer from the other.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_link_leaves_the_buffer_it_gave_back_to_one_that_waits() {
        let full = batch(&[1; POOL_BUFFER_BYTES - 2]);
        for awaited in [true, false] {
            let by = WalkedBy::READER.awaited(awaited);
            let buffers = pool(1);
            let (link, other) = (pooled(buffers), pooled(buffers));
            queue(&link, &full);
            queue(&link, &full);
            queue(&other, &batch(b"other"));
            let unit = link.next_unit().expect("the first batch");
            assert!(other.next_unit().is_none(), "the one buffer is held");
            assert!(other.waits_for_buffer(), "the other waits for it");
            match link.unit_after(unit, by) {
                Ok(next) => {
                    assert!(!awaited, "took the buffer it gave back again");
                    assert!(other.waits_for_buffer(), "CONTROL: the other waits on");
                    let _ = link.unit_over(next, AfterUnit::Passed);
                }
                Err(more) => {
                    assert!(awaited, "CONTROL: a walk nobody waits behind goes on");
                    assert!(more, "the next batch is its next turn's");
                    assert_eq!(buffers.in_use(), 0, "the buffer is free");
                }
            }
            assert_eq!(received(&other).as_deref(), Some(&b"other"[..]));
            assert_eq!(
                received(&link),
                awaited.then(|| full[2..].to_vec()),
                "read on at its next turn"
            );
        }
        let buffers = pool(1);
        let link = pooled(buffers);
        queue(&link, &[batch(b"one"), batch(b"two")].concat());
        let unit = link.next_unit().expect("the first batch");
        assert!(
            link.unit_after(unit, WalkedBy::READER.awaited(true))
                .is_ok(),
            "CONTROL: a buffer that holds a batch more is read on"
        );
    }

    /// Over a pool of one buffer, a link whose only buffer a payload keeps cannot leave it: it
    /// reads nothing, leaves the kept bytes as they lie and holds no input, so it waits for a
    /// buffer even where its part fills the buffer to its end; once the share goes it reads the
    /// batch where the buffer lies. Turned red by a receive that, finding no buffer free, moves the
    /// part over the kept bytes anyway, or one that leaves its part held (`Behind::Part`), which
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
        assert!(a.recv_after(|_| AfterUnit::Keep));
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
            StreamFlow::framed(Pipe::<false>::default(), buffer(), 0, slots(), framing())
                .expect("the place holds the socket's type");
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
            .expect("the place holds the socket's type")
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

    /// How many bytes `part` lacks as a receive over a pool reads for them: to where
    /// [`StreamFraming::unit_end`] says the part its front answered ends, `None` for what the
    /// front reads as no part.
    #[cfg(feature = "session-unicast-accept")]
    fn lacks(framing: &StreamFraming, part: &[u8]) -> Option<usize> {
        match framing.front(&mut part.to_vec(), usize::MAX, false) {
            Front::Partial { need } => framing.unit_end(part, need)?.checked_sub(part.len()),
            _ => None,
        }
    }

    /// Read `wire`, one unit of `framing`'s, from each place it may be cut, by what
    /// [`lacks`] says the part lacks: every read is of one byte or more and ends inside the unit,
    /// the reads reach its end, and the whole unit lacks nothing.
    #[cfg(feature = "session-unicast-accept")]
    fn rest_reads_to_the_end_of_the_unit(framing: &StreamFraming, wire: &[u8]) {
        for cut in 1..wire.len() {
            let mut held = cut;
            while held < wire.len() {
                let lacking = lacks(framing, &wire[..held])
                    .unwrap_or_else(|| panic!("a part of {held} bytes of {wire:?} lacks some"));
                assert!(
                    lacking > 0 && held + lacking <= wire.len(),
                    "a read of {lacking} after {held} bytes of {wire:?} stays inside the unit"
                );
                held += lacking;
            }
        }
        assert_eq!(lacks(framing, wire), None, "the unit is whole");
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

    /// A pooled buffer that holds several batches (`LINK_RX_BATCHES` past one, here the test pool's
    /// `POOL_BUFFER_BYTES`) takes every batch that has arrived in one read and hands them over
    /// without reading again; the part of a batch at its end is read on only to that
    /// batch's end, the batch behind it left in the stream, so the buffer goes back to the pool
    /// once its batches are handed over and the other link of the pool reads. Turned red by a
    /// receive that reads again for a batch its buffer holds whole, or by one that reads a pooled
    /// buffer to its end for the rest of a batch (`room_end` not bounding it), which keeps the
    /// buffer held while the other link waits.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_pooled_buffer_of_several_batches_takes_them_in_one_read() {
        let pool = pool(1);
        let (a, b) = (pooled(pool), pooled(pool));
        let fourth = batch(b"four");
        let fifth = batch(b"fifth");
        queue(
            &a,
            &[
                batch(b"one").as_slice(),
                &batch(b"two"),
                &batch(b"three"),
                &fourth[..3],
            ]
            .concat(),
        );
        assert_eq!(received(&a).as_deref(), Some(&b"one"[..]));
        let reads = a.pipe().reads.get();
        assert_eq!(received(&a).as_deref(), Some(&b"two"[..]));
        assert_eq!(received(&a).as_deref(), Some(&b"three"[..]));
        assert_eq!(a.pipe().reads.get(), reads, "three batches of one read");
        assert_eq!(received(&a), None, "part of the fourth");
        assert_eq!(pool.in_use(), 1, "the part holds the buffer");
        queue(&b, &batch(b"other"));
        assert_eq!(received(&b), None, "no buffer to read into");
        assert!(b.waits_for_buffer());
        queue(&a, &[&fourth[3..], fifth.as_slice()].concat());
        assert_eq!(received(&a).as_deref(), Some(&b"four"[..]));
        assert_eq!(
            *a.pipe().pieces.borrow(),
            [fifth],
            "the batch behind waits in the stream, whole"
        );
        assert_eq!(pool.in_use(), 0, "the buffer is back in the pool");
        assert_eq!(received(&b).as_deref(), Some(&b"other"[..]));
        assert_eq!(received(&a).as_deref(), Some(&b"fifth"[..]));
    }

    /// Over a pool of one buffer, a link reads a handshake message longer than the buffer through,
    /// reading no byte past it: the batch behind it waits in the stream, whole, and the buffer goes
    /// back to the pool once the message is handed over. Turned red by a receive that reads a unit
    /// it reads through to the end of its buffer (`room_end` not bounding it by the sieve).
    #[cfg(all(feature = "session-unicast-accept", feature = "handshake-sieve"))]
    #[test]
    fn a_link_over_a_pool_reads_a_long_handshake_through_and_no_further() {
        reads_a_long_handshake_through(
            || StreamFraming::LengthPrefix,
            &StreamFraming::LengthPrefix,
        );
    }

    /// A link of `framing`'s reads the handshake message [`init_syn_with_auth`] writes, longer than
    /// its buffer, as `peer` frames it, with a unit behind it: the session is handed the message
    /// without the extension it does not run, then the unit's batch, whether the stream hands both
    /// over at once or a byte at a time, and the link stands. Over a pool of one buffer, the link
    /// reads no byte past the message: the unit behind it waits in the stream, whole, and the
    /// buffer goes back to the pool once the message is handed over.
    #[cfg(all(feature = "session-unicast-accept", feature = "handshake-sieve"))]
    fn reads_a_long_handshake_through(framing: impl Fn() -> StreamFraming, peer: &StreamFraming) {
        let (wire, without) = init_syn_with_auth();
        let (message, next) = (sealed(peer, &wire), sealed(peer, b"next"));
        assert!(
            message.len() > 34,
            "CONTROL: the message passes the link's buffer"
        );
        let stream = [message.as_slice(), next.as_slice()].concat();
        for piece in [stream.len(), 1] {
            let link: Link =
                StreamFlow::framed(Pipe::<false>::default(), buffer(), 0, slots(), framing())
                    .expect("the place holds the socket's type");
            for part in stream.chunks(piece) {
                queue(&link, part);
            }
            assert_eq!(received(&link), Some(without.clone()), "pieces of {piece}");
            assert_eq!(
                received(&link).as_deref(),
                Some(&b"next"[..]),
                "pieces of {piece}"
            );
            assert_eq!(link.lost(), None, "pieces of {piece}");
        }
        let pool = pool(1);
        let link: Pooled = StreamFlow::framed(
            Pipe::<false>::default(),
            RxRegion::pooled(pool),
            0,
            slots(),
            framing(),
        )
        .expect("the place holds the socket's type");
        queue(&link, &stream);
        assert_eq!(received(&link), Some(without));
        assert_eq!(
            *link.pipe().pieces.borrow(),
            [next],
            "the next unit waits, whole"
        );
        assert_eq!(pool.in_use(), 0, "the link holds nothing of its own");
        assert_eq!(received(&link).as_deref(), Some(&b"next"[..]));
        assert_eq!(link.lost(), None);
    }

    /// A WebSocket server reads a client's handshake message longer than its buffer through, its
    /// frame's head and mask taken out as they arrive (`reads_a_long_handshake_through`). Turned
    /// red by `WsFraming::through` answering `None` (the link then ends), or a mask taken off
    /// from the wrong byte of its key after a read cut the frame.
    #[cfg(all(
        feature = "session-unicast-accept",
        feature = "ws",
        feature = "handshake-sieve"
    ))]
    #[test]
    fn a_ws_link_reads_a_long_handshake_through() {
        reads_a_long_handshake_through(
            || StreamFraming::Ws(crate::ws_link::WsFraming::server()),
            &ws_client(),
        );
    }

    /// A serial link reads a handshake message whose frame is longer than its buffer through, the
    /// frame destuffed and its CRC counted as its bytes arrive (`reads_a_long_handshake_through`).
    /// Turned red by a serial front that passes a buffer full of no end marker over
    /// (`Front::Skip` in place of `Front::TooLong`), which drops the message.
    #[cfg(all(
        feature = "session-unicast-accept",
        feature = "serial",
        feature = "handshake-sieve"
    ))]
    #[test]
    fn a_serial_link_reads_a_long_handshake_through() {
        reads_a_long_handshake_through(serial, &serial());
    }

    /// A serial link kept from reading a long handshake through passes its frame over, as it does
    /// one the line damaged, and reads the frame behind it: the link stands. Turned red by such a
    /// link that hands the message on, or ends on it.
    #[cfg(all(feature = "session-unicast-accept", feature = "serial"))]
    #[test]
    fn a_serial_link_kept_from_reading_through_passes_a_long_handshake_over() {
        let (wire, _) = init_syn_with_auth();
        #[cfg_attr(not(feature = "handshake-sieve"), allow(unused_mut))]
        let mut link: Link =
            StreamFlow::framed(Pipe::<false>::default(), buffer(), 0, slots(), serial())
                .expect("the place holds the socket's type");
        #[cfg(feature = "handshake-sieve")]
        link.read_handshakes_through(false);
        queue(
            &link,
            &[sealed(&serial(), &wire), sealed(&serial(), b"next")].concat(),
        );
        assert_eq!(received(&link).as_deref(), Some(&b"next"[..]));
        assert_eq!(link.lost(), None);
    }

    /// A serial frame longer than the buffer that the line damaged, and one that carries no
    /// handshake message, are passed over as a frame that fits is, and the frame behind each is
    /// read: the line, not the peer, decides what a frame holds, so the link stands. The CONTROL
    /// is the decoder's verdict on the damaged frame. Turned red by a refusal that ends the link
    /// (`StreamFraming::unreadable` answering `Front::Refused` for a serial line), or a reading
    /// that hands on a frame whose CRC is not its payload's.
    #[cfg(all(feature = "session-unicast-accept", feature = "serial"))]
    #[test]
    fn a_serial_frame_past_the_buffer_that_reads_as_no_handshake_is_passed_over() {
        use wz_session_core::serial_link::{decode_frame, SerialFrameError};
        let (wire, _) = init_syn_with_auth();
        let mut damaged = sealed(&serial(), &wire);
        let body = damaged
            .iter()
            .rposition(|&byte| byte == 0x5a)
            .expect("a byte of the extension's body");
        damaged[body] ^= 0x01;
        assert_eq!(
            decode_frame(&damaged),
            Err(SerialFrameError::CrcMismatch),
            "CONTROL"
        );
        let other = sealed(&serial(), &[0x05; 60]);
        for unit in [damaged, other] {
            let link: Link =
                StreamFlow::framed(Pipe::<false>::default(), buffer(), 0, slots(), serial())
                    .expect("the place holds the socket's type");
            queue(&link, &[unit, sealed(&serial(), b"next")].concat());
            assert_eq!(received(&link).as_deref(), Some(&b"next"[..]));
            assert_eq!(link.lost(), None);
        }
    }

    /// The bytes a part of a unit lacks, as a link over a pool reads for them: the rest of the
    /// length first, then the rest of the batch it counts; nothing for a whole batch.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn the_rest_of_a_length_prefixed_part_is_told_by_its_length() {
        let framing = StreamFraming::LengthPrefix;
        let wire = batch(b"abc");
        assert_eq!(lacks(&framing, &wire[..1]), Some(1), "half a length");
        assert_eq!(lacks(&framing, &wire[..2]), Some(3));
        assert_eq!(lacks(&framing, &wire[..4]), Some(1));
        assert_eq!(lacks(&framing, &wire), None, "the batch is whole");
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
    /// end), or by `StreamFraming::unit_end` not asking it.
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
        assert_eq!(lacks(&framing, &[0x82]), Some(1), "half the shortest head");
        assert_eq!(lacks(&framing, &[0x82, 0x7E]), Some(2), "a 16-bit length");
        assert_eq!(lacks(&framing, &[0x82, 0x7F]), Some(8), "a 64-bit length");
        assert_eq!(
            lacks(&framing, &[0x82, 0xFE]),
            Some(6),
            "a length and a mask key"
        );
        assert_eq!(lacks(&framing, &[0x82, 5, b'f']), Some(4));
        // A message in two frames, a Ping between them.
        let message = [
            &[0x02, 2, b'a', b'b'][..],
            &[0x89, 1, b'p'],
            &[0x80, 3, b'c', b'd', b'e'],
        ]
        .concat();
        assert_eq!(lacks(&framing, &message[..4]), Some(2), "the next head");
        assert_eq!(lacks(&framing, &message[..7]), Some(2), "past the Ping");
        assert_eq!(lacks(&framing, &message[..9]), Some(3));
        rest_reads_to_the_end_of_the_unit(&framing, &message);
        assert_eq!(lacks(&framing, &[0x89, 0]), None, "a Ping before a message");
        assert_eq!(lacks(&framing, &[0xF2, 1]), None, "reserved bits set");
    }

    /// A serial line's framing, of a line no test opens.
    #[cfg(all(feature = "session-unicast-accept", feature = "serial"))]
    fn serial() -> StreamFraming {
        use crate::session_drive::{SerialLine, SerialLocator, SerialPath};
        use wz_session_core::locator_grammar::SerialOptions;
        StreamFraming::Serial(crate::serial_link::SerialFraming::new(SerialLocator {
            line: SerialLine::device(SerialPath::new("/dev/ttyTEST0").expect("a path a row holds")),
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
    /// or by `StreamFraming::unit_end` not asking it.
    #[cfg(all(feature = "session-unicast-accept", feature = "serial"))]
    #[test]
    fn a_serial_link_over_a_pool_reads_only_the_rest_of_the_frame_it_holds_part_of() {
        reads_only_the_rest_of_the_unit_it_holds_part_of(serial, &serial());
    }

    /// A serial link writes on its line the frame of a batch handed over as bytes, as the session
    /// hands over its handshake's messages: the frame its stuffing writes over the reservation is
    /// longer than the batch, and the room lent for the batch holds it whole. The CONTROL is a link
    /// of zenoh's own framing, whose unit is the batch behind its length. Turned red by a lend that
    /// reserves the batch's bytes alone (`StreamFlow::tx_lend`), where the frame does not fit and
    /// the batch is dropped as oversize.
    #[cfg(all(feature = "session-unicast-accept", feature = "serial"))]
    #[test]
    fn a_serial_link_writes_the_frame_of_a_batch_handed_over_as_bytes() {
        let control = link();
        assert_eq!(
            control.send_blocking(b"first", Reliability::Reliable),
            LinkSendOutcome::Sent,
            "CONTROL"
        );
        assert_eq!(control.pipe().writes.borrow().concat(), batch(b"first"));
        let link: Link =
            StreamFlow::framed(Pipe::<false>::default(), buffer(), 0, slots(), serial())
                .expect("the place holds the socket's type");
        assert_eq!(
            link.send_blocking(b"first", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            sealed(&serial(), b"first"),
            "the batch's whole frame"
        );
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
            lacks(&framing, &short[..1]),
            Some(usize::from(short[0])),
            "through the byte after the first block"
        );
        assert_eq!(
            lacks(&framing, &short[..short.len() - 1]),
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

    /// A stream that holds its input in places of its own, one for each piece the test puts, and
    /// lends its link the oldest to read where it lies.
    #[cfg(feature = "placed-reads")]
    #[derive(Default)]
    struct Placing {
        pieces: RefCell<VecDeque<Vec<u8>>>,
        /// How much of the oldest piece is read.
        read: Cell<usize>,
        /// The link holds the oldest piece.
        held: Cell<bool>,
        /// How many times the link let go of what it held, reached past the stream's own drop.
        let_go: std::rc::Rc<Cell<usize>>,
        /// The bytes a read copied out: into the link's buffer, or past it as a close reads its peer
        /// out.
        copied: Cell<usize>,
    }

    #[cfg(feature = "placed-reads")]
    impl Placing {
        fn put(&self, piece: &[u8]) {
            self.pieces.borrow_mut().push_back(piece.to_vec());
        }

        /// The next `n` bytes of the oldest piece are read, and a piece read to its end goes.
        fn spend(&self, n: usize) {
            let mut pieces = self.pieces.borrow_mut();
            let read = self.read.get() + n;
            let whole = pieces.front().is_none_or(|piece| read == piece.len());
            if whole {
                pieces.pop_front();
            }
            self.read.set(if whole { 0 } else { read });
        }
    }

    #[cfg(feature = "placed-reads")]
    impl StreamSocket for Placing {
        type Error = Broken;
        type Carried = crate::erased_socket::Present;

        fn lost_cause_of(_: &Broken) -> wz_session_core::link::LostCause {
            wz_session_core::link::LostCause::OsError(0)
        }

        fn holds_its_input(&self) -> bool {
            true
        }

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

        fn try_read_by(
            &self,
            _right: ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<usize>, Broken> {
            assert!(!self.held.get(), "read past what the link holds");
            let read = self.read.get();
            let n = match self.pieces.borrow().front() {
                Some(piece) => {
                    let n = buf.len().min(piece.len() - read);
                    buf[..n].copy_from_slice(&piece[read..read + n]);
                    n
                }
                None => return Ok(None),
            };
            self.copied.set(self.copied.get() + n);
            self.spend(n);
            Ok(Some(n))
        }

        fn hold_input(&self, _right: ReadRight<'_>) -> Result<Option<HeldInput>, Broken> {
            assert!(!self.held.get(), "held twice");
            let mut pieces = self.pieces.borrow_mut();
            let Some(piece) = pieces.front_mut() else {
                return Ok(None);
            };
            self.held.set(true);
            let run = NonNull::from(&mut piece[self.read.get()..]);
            // SAFETY: the piece's bytes stay where they are and are reached by the link alone until
            // it lets go of them, which is what `held` and `spend` keep.
            Ok(Some(unsafe { HeldInput::over(run) }))
        }

        fn let_go_input(&self, read: usize) -> bool {
            assert!(self.held.replace(false), "let go of nothing held");
            self.let_go.set(self.let_go.get() + 1);
            self.spend(read);
            // It tells of nothing unread, as the provided `holds_unread`.
            false
        }

        fn shutdown(&self) {}
    }

    /// A link over [`Placing`] that collects a cut batch in `buffer`.
    #[cfg(feature = "placed-reads")]
    fn placing(buffer: RxRegion) -> super::StreamFlow<OneStream<Placing>> {
        super::StreamFlow::over(Placing::default(), buffer, slots())
            .expect("the place holds the socket's type")
    }

    /// A batch cut at a place's end while the pool has no buffer stays in its place, whole, and its
    /// link waits for a buffer; a batch that lies whole in the place is read with none. Once a
    /// buffer is free the cut batch is collected there, and it alone: the next is read in its place
    /// again. Turned red by a part let go of before a buffer is had, whose bytes are lost, and by a
    /// link that claims a buffer for a batch it reads where it lies.
    #[cfg(all(feature = "placed-reads", feature = "session-unicast-accept"))]
    #[test]
    fn a_batch_cut_at_a_places_end_waits_there_for_a_buffer() {
        let pool = pool(1);
        let other = pooled(pool);
        let first = batch(b"first");
        queue(&other, &first[..4]);
        assert_eq!(received(&other), None);
        assert_eq!(pool.in_use(), 1, "CONTROL: the pool is dry");
        let link = placing(RxRegion::pooled(pool));
        let stream = link.held::<Placing>();
        let cut = batch(b"cut here");
        stream.put(&[batch(b"whole").as_slice(), &cut[..5]].concat());
        stream.put(&cut[5..]);
        assert_eq!(received(&link).as_deref(), Some(&b"whole"[..]));
        assert!(!link.waits_for_buffer(), "it asked for none");
        assert_eq!(received(&link), None);
        assert!(link.waits_for_buffer());
        assert_eq!(stream.copied.get(), 0);
        queue(&other, &first[4..]);
        assert_eq!(received(&other).as_deref(), Some(&b"first"[..]));
        assert_eq!(received(&link).as_deref(), Some(&b"cut here"[..]));
        assert_eq!(stream.copied.get(), cut.len());
        stream.put(&batch(b"next"));
        assert_eq!(received(&link).as_deref(), Some(&b"next"[..]));
        assert_eq!(stream.copied.get(), cut.len(), "read where it lies");
        assert_eq!(pool.in_use(), 0);
        assert_eq!(link.lost(), None);
    }

    /// A stream that ends or fails with its input in places of its own ends its link once what lay
    /// before was read, with no buffer asked for: the pool here is dry. The CONTROL is a stream that
    /// holds nothing, whose link stands. Turned red by a receive that reads the end through a
    /// buffer, which waits for one, and by one that takes the end for nothing held.
    #[cfg(all(feature = "placed-reads", feature = "session-unicast-accept"))]
    #[test]
    fn a_stream_read_in_its_places_ends_its_link_with_no_buffer() {
        let pool = pool(1);
        let other = pooled(pool);
        queue(&other, &batch(b"first")[..4]);
        assert_eq!(received(&other), None);
        assert_eq!(pool.in_use(), 1, "CONTROL: the pool is dry");
        let link = placing(RxRegion::pooled(pool));
        let stream = link.held::<Placing>();
        stream.put(&batch(b"last"));
        assert_eq!(received(&link).as_deref(), Some(&b"last"[..]));
        assert_eq!(received(&link), None);
        assert_eq!(link.lost(), None, "CONTROL: nothing held is no end");
        stream.put(&[]);
        assert_eq!(received(&link), None);
        assert_eq!(link.lost(), Some(LostCause::PeerClosed));
        assert!(!link.waits_for_buffer(), "it asked for none");
    }

    /// Batches in one place are handed one after another while the session reads on, an empty one
    /// among them, up to the one cut at the place's end, which the next receive hands from the
    /// buffer; a batch kept is handed again from its place. Turned red by a link that says it holds
    /// the cut batch, by one that hands the kept batch once, and by one that copies what lies whole.
    #[cfg(feature = "placed-reads")]
    #[test]
    fn batches_in_one_place_are_read_on_where_they_lie() {
        let link = placing(buffer());
        let stream = link.held::<Placing>();
        let cut = batch(b"cut");
        stream.put(&[&batch(b"one")[..], &batch(b""), &batch(b"two"), &cut[..3]].concat());
        stream.put(&cut[3..]);
        assert!(link.recv_after(|unit| {
            assert_eq!(unit, b"one");
            AfterUnit::Keep
        }));
        assert_eq!(read_on(&link), [&b"one"[..], b"", b"two"]);
        assert_eq!(stream.copied.get(), 0, "each read where it lay");
        assert_eq!(received(&link).as_deref(), Some(&b"cut"[..]));
        assert_eq!(stream.copied.get(), cut.len());
        assert_eq!(received(&link), None);
        assert_eq!(link.lost(), None);
    }

    /// Batches whole in front of a unit that cannot be read are lent before the link ends for it, and
    /// what lies behind it never is: the receive that lends the batches leaves the unit to the next,
    /// which ends the link by this end's refusal. The CONTROL is the link that stands between the
    /// two. Turned red by a receive that ends the link before it lends what came in front, by one that
    /// lends a unit past the buffer, and by one that reads on behind it.
    #[cfg(feature = "placed-reads")]
    #[test]
    fn what_lies_before_a_unit_no_place_can_read_is_lent_before_the_link_ends() {
        let link = placing(buffer());
        let stream = link.held::<Placing>();
        let too_long = batch(&[7u8; 33]);
        stream.put(
            &[
                &batch(b"one")[..],
                &batch(b"two"),
                &too_long,
                &batch(b"behind"),
            ]
            .concat(),
        );
        assert_eq!(read_on(&link), [&b"one"[..], b"two"]);
        assert_eq!(link.lost(), None, "CONTROL: the link stands");
        assert!(read_on(&link).is_empty());
        assert!(read_on(&link).is_empty(), "an ended link hands nothing");
        assert_eq!(link.lost(), Some(LostCause::Unreadable));
    }

    /// A link closed inside the receive that holds its stream's place leaves the stream unread there,
    /// and once that receive let go of the place, the turns of its reader read what the places still
    /// hold by the read that fills the link's buffer, to the peer's end. The CONTROL is the batch
    /// handed over where it lay. Turned red by a turn that reads the stream past the place held
    /// (`StreamFlow::read_out_turn`), or by a close that lets go of such a stream with its places
    /// unread.
    #[cfg(feature = "placed-reads")]
    #[test]
    fn a_closed_link_reads_its_peer_out_of_the_places() {
        use crate::session_drive::CloseTurn;
        let link = placing(buffer());
        link.stream()
            .expect("a link of a stream")
            .keep_waits(&wz_session_core::link::TxPipeline::DEFAULT);
        let stream = link.held::<Placing>();
        let second = batch(b"second");
        stream.put(&[batch(b"first"), second.clone()].concat());
        stream.put(&[7; 30]);
        let mut closing = CloseTurn::Ended;
        link.recv_with(&mut |unit| {
            assert_eq!(unit, b"first");
            assert!(stream.held.get(), "CONTROL: read where it lies");
            closing = link.close_turn(5);
            assert_eq!(link.read_out_turn(5), CloseTurn::Held);
        });
        assert!(matches!(closing, CloseTurn::Reads { .. }), "{closing:?}");
        assert_eq!(stream.copied.get(), 0, "nothing read beside the receive");
        assert_eq!(link.read_out_turn(6), closing, "no end yet");
        assert_eq!(stream.copied.get(), second.len() + 30);
        // An empty piece is the peer's end.
        stream.put(&[]);
        assert_eq!(link.read_out_turn(7), CloseTurn::Ended);
        assert_eq!(link.lost(), Some(LostCause::ClosedHere));
    }

    /// A handshake message longer than the link's buffer is read through from the places it lies
    /// in, whole in one or a byte in each, and the batch behind it after it; a frame as long ends
    /// the link. Turned red by a unit too long for the buffer answered where it lies, which ends the
    /// link on the handshake.
    #[cfg(all(feature = "placed-reads", feature = "handshake-sieve"))]
    #[test]
    fn a_handshake_longer_than_the_buffer_is_read_through_from_its_places() {
        let (wire, without) = init_syn_with_auth();
        let stream = [batch(&wire), batch(b"next")].concat();
        for piece in [stream.len(), 50, 1] {
            let link = placing(buffer());
            for part in stream.chunks(piece) {
                link.held::<Placing>().put(part);
            }
            assert_eq!(received(&link), Some(without.clone()), "pieces of {piece}");
            assert_eq!(received(&link), Some(b"next".to_vec()), "pieces of {piece}");
            assert_eq!(link.lost(), None, "pieces of {piece}");
        }
        let link = placing(buffer());
        let mut frame = std::vec![0x05; 40];
        frame[1] = 0;
        link.held::<Placing>().put(&batch(&frame));
        assert_eq!(received(&link), None);
        assert_eq!(link.lost(), Some(LostCause::Unreadable));
    }

    /// A stream whose reads are posted into the buffer they are given and complete there later, as
    /// a socket's on a completion port do: bytes the test queues (`arriving`) are written into a
    /// read posted only when the test completes it ([`Posting::complete`]), or in the call that
    /// posts it when they are queued already, a completion in place. A read in the call takes what
    /// is queued, and is counted.
    #[cfg(feature = "posted-reads")]
    #[derive(Default)]
    pub(super) struct Posting {
        arriving: RefCell<VecDeque<u8>>,
        /// The read posted: where its room lies, its length, and what it completed with.
        posted: Cell<Option<(*mut u8, usize, Option<usize>)>>,
        /// The reads posted.
        posts: Cell<u32>,
        /// The calls handed a room other than the one a read is posted into.
        moved_under: Cell<u32>,
        /// The reads in the call.
        in_call: Cell<u32>,
        /// Whether the peer ended its stream, which a read in the call finds behind all that is
        /// queued.
        ended: Cell<bool>,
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
        type Carried = crate::erased_socket::Present;

        const COMPLETES_INTO_BUFFER: bool = true;

        fn lost_cause_of(_: &Broken) -> wz_session_core::link::LostCause {
            wz_session_core::link::LostCause::OsError(0)
        }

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

        fn try_read_by(
            &self,
            _right: crate::read_right::ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<usize>, Broken> {
            self.in_call.set(self.in_call.get() + 1);
            Ok(Some(self.fill(buf)).filter(|&n| n > 0 || self.ended.get()))
        }

        unsafe fn read_posted_by(
            &self,
            _right: crate::read_right::ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<usize>, Broken> {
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
            .expect("the place holds the socket's type")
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

    /// A close beside a read its link posted reads nothing of the stream in any turn of its own,
    /// before a look of the link's reader and after it: the read stands into the one room, no
    /// other is posted and none is made in the call, so a stack that writes one structure of the
    /// socket's for a read has one read of it at a time. The reader's turn then reads the peer to
    /// its end. The CONTROL is the read standing before the close begins. Turned red by a close's
    /// turn that reads its stream (`StreamFlow::close_turn`), or a reader's that ends the link with
    /// the peer's end unread (`StreamFlow::read_out_turn`).
    #[cfg(feature = "posted-reads")]
    #[test]
    fn a_close_leaves_a_posted_read_to_the_links_reader() {
        use crate::session_drive::CloseTurn;
        let link = posting();
        link.stream()
            .expect("a link of a stream")
            .keep_waits(&wz_session_core::link::TxPipeline::DEFAULT);
        let stream = link.held::<Posting>();
        let reads = || (stream.posts.get(), stream.in_call.get());
        assert_eq!(posting_received(&link), None);
        assert_eq!(stream.posted_read(), PostedRead::Pending, "CONTROL");
        assert_eq!(reads(), (1, 0));
        for turn in 0..3 {
            let closing = link.close_turn(turn);
            assert!(matches!(closing, CloseTurn::Reads { .. }), "{closing:?}");
            assert_eq!(reads(), (1, 0), "the close's turn {turn} reads nothing");
            assert_eq!(stream.posted_read(), PostedRead::Pending);
            assert_eq!(posting_received(&link), None, "the peer sent nothing");
            assert_eq!(reads(), (1, 0), "the reader's look posts no second read");
        }
        stream.ended.set(true);
        assert!(matches!(link.close_turn(3), CloseTurn::Reads { .. }));
        assert_eq!(link.lost(), None, "the peer's end is its reader's to read");
        assert_eq!(link.read_out_turn(3), CloseTurn::Ended);
        assert_eq!(reads(), (1, 1), "the reader read the peer's end");
        assert_eq!(link.lost(), Some(LostCause::ClosedHere));
        assert_eq!(
            stream.moved_under.get(),
            0,
            "every look handed its own room"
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

    /// A stream whose writes stand on its stack once the stack has no room, as a socket's on a
    /// completion port do: a write takes as much as the stack has room for (`takes`, `None` for
    /// all) and leaves the rest standing until the test completes it ([`Sending::complete`]), which
    /// the next write handed the same bytes takes. What the stack took, in order, is `sent`. The
    /// state lies apart, as a [`Pipe`]'s does, so the socket fits the test's place.
    #[cfg(feature = "posted-writes")]
    #[derive(Default)]
    pub(super) struct Sending(std::boxed::Box<SendingState>);

    #[cfg(feature = "posted-writes")]
    impl core::ops::Deref for Sending {
        type Target = SendingState;

        fn deref(&self) -> &SendingState {
            &self.0
        }
    }

    /// What a [`Sending`] took and what stands on it.
    #[cfg(feature = "posted-writes")]
    #[derive(Default)]
    pub(super) struct SendingState {
        pub(super) takes: Cell<Option<usize>>,
        /// The write standing: where its bytes lie, their length, and whether it completed.
        standing: Cell<Option<(*const u8, usize, bool)>>,
        pub(super) sent: RefCell<Vec<u8>>,
        /// The writes left standing.
        pub(super) posts: Cell<u32>,
        /// The calls handed bytes other than those the write standing stands for.
        pub(super) moved_under: Cell<u32>,
        /// What the bytes of a write ended while it stood held as it was ended.
        pub(super) ended_with: RefCell<Option<Vec<u8>>>,
        /// The table the link's ring was lent from, where the test says so.
        ring_table: Cell<Option<&'static wz_session_core::byte_cells::LentByteCells>>,
        /// What that table had lent as the stream went with a write standing.
        dropped_standing: std::rc::Rc<Cell<Option<usize>>>,
    }

    #[cfg(feature = "posted-writes")]
    impl Sending {
        /// Take as much of `bytes` as the stack has room for: how many.
        fn take_now(&self, bytes: &[u8]) -> usize {
            let taken = self
                .takes
                .get()
                .map_or(bytes.len(), |left| left.min(bytes.len()));
            if let Some(left) = self.takes.get() {
                self.takes.set(Some(left - taken));
            }
            self.sent.borrow_mut().extend_from_slice(&bytes[..taken]);
            taken
        }

        /// Complete the write standing, as the stack does once its peer has read.
        pub(super) fn complete(&self) {
            let Some((at, len, false)) = self.standing.get() else {
                panic!("no write stands");
            };
            self.standing.set(Some((at, len, true)));
        }

        /// The bytes the write standing stands for, as they lie now.
        pub(super) fn stood_for(&self) -> Option<Vec<u8>> {
            self.standing.get().map(|(at, len, _)| {
                // SAFETY: the link keeps the bytes a write stands for where they lie, untouched,
                // until the write is taken or ended (`StreamSocket::write_posted`).
                unsafe { core::slice::from_raw_parts(at, len) }.to_vec()
            })
        }
    }

    #[cfg(feature = "posted-writes")]
    impl StreamSocket for Sending {
        type Error = Broken;
        type Carried = crate::erased_socket::Present;

        const WRITES_NOW: bool = true;

        const CLOSE_WITH_UNREAD_RESETS: bool = false;

        const COMPLETES_FROM_BUFFER: bool = true;

        fn lost_cause_of(_: &Broken) -> wz_session_core::link::LostCause {
            wz_session_core::link::LostCause::OsError(0)
        }

        fn ends(&self) -> StreamEnds<'_> {
            StreamEnds::Ip {
                proto: LinkProto::Tcp,
                local: SocketAddr::from(([10, 0, 0, 2], 40_000)),
                peer: SocketAddr::from(([10, 0, 0, 1], 7447)),
            }
        }

        fn write(&self, bytes: &[u8]) -> Result<usize, Broken> {
            assert!(
                self.standing.get().is_none(),
                "nothing else is written to the stream while a write stands"
            );
            Ok(self.take_now(bytes))
        }

        unsafe fn write_posted(&self, bytes: &[u8]) -> Result<Option<usize>, Broken> {
            if let Some((at, len, done)) = self.standing.get() {
                if at != bytes.as_ptr() || len != bytes.len() {
                    self.moved_under.set(self.moved_under.get() + 1);
                }
                if !done {
                    return Ok(None);
                }
                self.standing.set(None);
                self.sent.borrow_mut().extend_from_slice(bytes);
                return Ok(Some(len));
            }
            let taken = self.take_now(bytes);
            let rest = &bytes[taken..];
            if rest.is_empty() {
                return Ok(Some(taken));
            }
            self.posts.set(self.posts.get() + 1);
            self.standing.set(Some((rest.as_ptr(), rest.len(), false)));
            Ok(Some(taken).filter(|&taken| taken > 0))
        }

        fn end_posted_write(&self) -> bool {
            if let Some(bytes) = self.stood_for() {
                *self.ended_with.borrow_mut() = Some(bytes);
            }
            self.standing.set(None);
            true
        }

        fn wait_readable(&self, _timeout_ms: c_int) {}

        fn try_read_by(
            &self,
            _right: crate::read_right::ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<usize>, Broken> {
            Ok(None)
        }

        fn shutdown(&self) {}
    }

    #[cfg(feature = "posted-writes")]
    impl Drop for Sending {
        fn drop(&mut self) {
            if self.standing.get().is_some() {
                self.dropped_standing.set(Some(
                    self.ring_table
                        .get()
                        .map_or(usize::MAX, |table| table.in_use()),
                ));
            }
        }
    }

    /// A link over [`Sending`] with a test's buffers.
    #[cfg(feature = "posted-writes")]
    pub(super) fn sending() -> StreamFlow {
        StreamFlow::over(Sending::default(), buffer(), slots())
            .expect("the place holds the socket's type")
    }

    /// Hand `link` a frame of `bytes` it lends ([`lend`]).
    #[cfg(feature = "posted-writes")]
    pub(super) fn send_frame(link: &StreamFlow, bytes: &[u8]) -> LinkSendOutcome {
        let grant = lend(link, bytes);
        link.tx_slot_send(
            grant.slot,
            grant.headroom,
            bytes.len(),
            Reliability::Reliable,
            Priority::DEFAULT,
        )
    }

    /// A link dropped while a write of a record stands drops its stream first, which ends the write
    /// while the ring it stands on is still the link's; the ring goes back to its table after.
    /// Turned red by a link whose ring goes before its stream (the field order of `StreamFlow`).
    #[cfg(feature = "posted-writes")]
    #[test]
    fn a_link_dropped_while_a_write_stands_ends_it_before_its_ring_goes() {
        let len = 64;
        let bytes =
            wz_session_core::bounded::Arena::byte_cells_bytes(len, 1).expect("a test's table fits");
        let table: &'static wz_session_core::byte_cells::LentByteCells =
            std::boxed::Box::leak(std::boxed::Box::new(
                crate::link_storage::tests::arena_of(bytes)
                    .lend_byte_cells(len, 1)
                    .expect("the table"),
            ));
        let stream = Sending::default();
        stream.ring_table.set(Some(table));
        stream.takes.set(Some(0));
        let seen = std::rc::Rc::clone(&stream.dropped_standing);
        let ring = TxRegion::slotted(table.claim().expect("its buffer"), 32);
        let link: StreamFlow =
            StreamFlow::over(stream, buffer(), ring).expect("the place holds the socket's type");
        assert_eq!(send_frame(&link, b"stand"), LinkSendOutcome::Sent);
        assert_eq!(link.held::<Sending>().posts.get(), 1);
        drop(link);
        assert_eq!(
            seen.get(),
            Some(1),
            "the stream went with its write standing while the ring was still lent"
        );
        assert_eq!(table.in_use(), 0, "and the ring went back after");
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
            StreamFlow::over(Posting::default(), RxRegion::pooled(pool), slots())
                .expect("the place holds the socket's type");
        let talking: StreamFlow =
            StreamFlow::over(Posting::default(), RxRegion::pooled(pool), slots())
                .expect("the place holds the socket's type");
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

    /// On a stream whose reads are posted, a read that completes in the call filling the room it
    /// was posted with leaves input held: the stack may hold more, and the next receive posts its
    /// read at once, which completes in the call where the stack held more. A read completed short
    /// of its room says it held no more. CONTROL: where the stack held exactly the room, the next
    /// posted read stands, which leaves no input held, so the link waits for the port. Turned red by
    /// a completion that filled its room answered as no input, or by a read left standing answered
    /// as input.
    #[cfg(feature = "posted-reads")]
    #[test]
    fn a_posted_read_that_filled_its_room_holds_input_until_one_stands() {
        let full = batch(&[1; 32]);
        let link = posting();
        let socket = link.held::<Posting>();
        socket.arriving.borrow_mut().extend(full.iter().copied());
        socket.arriving.borrow_mut().extend(batch(b"two"));
        assert_eq!(posting_received(&link), Some(full[2..].to_vec()));
        assert_eq!(
            socket.posted_read(),
            PostedRead::None,
            "completed in the call"
        );
        assert!(
            link.holds_input(),
            "the read filled its room: more may follow"
        );
        assert_eq!(posting_received(&link).as_deref(), Some(&b"two"[..]));
        assert_eq!(
            socket.posts.get(),
            2,
            "posted at once, completed in the call"
        );
        assert!(!link.holds_input(), "a read short of its room: no more");

        let control = posting();
        let socket = control.held::<Posting>();
        socket.arriving.borrow_mut().extend(full.iter().copied());
        assert_eq!(posting_received(&control), Some(full[2..].to_vec()));
        assert!(control.holds_input());
        assert_eq!(posting_received(&control), None, "CONTROL: nothing more");
        assert_eq!(
            socket.posted_read(),
            PostedRead::Pending,
            "CONTROL: a read stands"
        );
        assert!(!control.holds_input(), "CONTROL: so the link waits");
    }

    /// A pooled link over a stream whose reads are posted reads in the call, and its read that
    /// filled the buffer leaves input held once the buffer goes back, as over a stream read in
    /// the call alone. CONTROL: a read in the call that finds nothing leaves no input held and no
    /// read standing. Turned red by a pooled buffer spent to its end behind a filled read answered
    /// as no input, or by a read that found nothing answered as input.
    #[cfg(all(feature = "session-unicast-accept", feature = "posted-reads"))]
    #[test]
    fn a_pooled_posted_link_that_read_its_buffer_full_holds_input() {
        let full = batch(&[1; POOL_BUFFER_BYTES - 2]);
        let buffers = pool(2);
        let link: StreamFlow =
            StreamFlow::over(Posting::default(), RxRegion::pooled(buffers), slots())
                .expect("the place holds the socket's type");
        let socket = link.held::<Posting>();
        socket.arriving.borrow_mut().extend(full.iter().copied());
        assert_eq!(posting_received(&link), Some(full[2..].to_vec()));
        assert_eq!(buffers.in_use(), 0, "the buffer spent to its end went back");
        assert!(
            link.holds_input(),
            "the read filled its room: more may follow"
        );
        assert_eq!(posting_received(&link), None, "CONTROL: nothing more");
        assert_eq!(
            (
                socket.posts.get(),
                socket.in_call.get(),
                socket.posted_read()
            ),
            (0, 2, PostedRead::None),
            "CONTROL: read in the call, nothing left standing"
        );
        assert!(!link.holds_input(), "CONTROL: so the link waits");
    }

    /// A receive asked while the session holds a unit reads nothing, and the batch behind waits for
    /// the next receive. Turned red by a link that hands a second unit over the one it handed.
    #[test]
    fn a_receive_under_a_held_unit_reads_nothing() {
        let link = link();
        let mut wire = batch(b"one");
        wire.extend(batch(b"two"));
        queue(&link, &wire);
        let mut inner = None;
        assert!(link.recv_with(&mut |_| inner = Some(received(&link))));
        assert_eq!(inner, Some(None), "the inner receive reads nothing");
        assert_eq!(received(&link).as_deref(), Some(&b"two"[..]));
    }

    /// A batch the session keeps is handed again whole by the next receive, before the batch behind it and with no read of the stream; one not
    /// kept is let go, and the next receive hands the batch behind it.
    #[test]
    fn a_kept_batch_is_lent_again_before_the_next() {
        let link = link();
        let mut wire = batch(b"one");
        wire.extend(batch(b"two"));
        queue(&link, &wire);
        assert!(link.recv_after(|bytes| {
            assert_eq!(bytes, b"one");
            AfterUnit::Keep
        }));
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

    /// A unit in a buffer of the pool the session's links share holds that buffer, unwritten, until
    /// the session is done with it, and one that holds the next batch behind it stays the link's.
    /// Turned red by a link that gives back the buffer of a unit the session holds, by one that
    /// gives back none, or by one that gives back a buffer with a batch in it.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn a_unit_in_a_pools_buffer_holds_it_until_it_is_over() {
        let pool = pool(2);
        let link = pooled(pool);
        queue(&link, &batch(b"one"));
        let unit = link.next_unit().expect("a whole batch");
        assert_eq!(pool.in_use(), 1);
        // SAFETY: the link stands, and the unit is over below.
        assert_eq!(unsafe { unit.bytes() }, b"one");
        assert!(!link.unit_over(unit, AfterUnit::Passed), "nothing behind");
        assert_eq!(pool.in_use(), 0);

        queue(&link, &[batch(b"two"), batch(b"three")].concat());
        assert!(link.recv_after(|_| AfterUnit::Passed));
        assert_eq!(pool.in_use(), 1, "the next batch lies behind it");
        assert!(link.recv_after(|_| AfterUnit::Passed));
        assert_eq!(pool.in_use(), 0);
        assert_eq!(received(&link), None);
    }

    /// A unit in a place of the stream's own holds the place until the session is done with it.
    /// Turned red by a link that lets go of the place of a unit the session holds, or by one that
    /// holds a place again before it let go of it.
    #[cfg(feature = "placed-reads")]
    #[test]
    fn a_unit_in_a_streams_place_holds_it_until_it_is_over() {
        let link = placing(buffer());
        let stream = link.held::<Placing>();
        for word in [&b"one"[..], b"two"] {
            stream.put(&batch(word));
        }
        for word in [&b"one"[..], b"two"] {
            assert!(!stream.held.get());
            let unit = link.next_unit().expect("a whole batch");
            assert!(stream.held.get());
            // SAFETY: the link stands, and the unit is over below.
            assert_eq!(unsafe { unit.bytes() }, word);
            link.unit_over(unit, AfterUnit::Passed);
        }
        assert!(!stream.held.get());
        assert_eq!(received(&link), None);
        assert_eq!(stream.copied.get(), 0, "each read where it lay");
    }
    /// Batches that lie whole in one place are read on in it while the session reads on, the front of
    /// each read once: the place is held once and let go of once, behind the last of them, and the
    /// batch cut at its end is the buffer's. The CONTROL is a session that ends its walk between two,
    /// whose place goes and is held again for the next. Turned red by a link that lets go of a place
    /// it reads on in, by one that hands a batch of it twice or passes one over, by one that reads a
    /// front to pass a unit over and again to hand the next, and by a link that keeps the place of a
    /// walk that ended.
    #[cfg(feature = "placed-reads")]
    #[test]
    fn batches_in_one_place_are_read_on_without_letting_it_go() {
        let cut = batch(b"cut");
        let whole: [&[u8]; 3] = [b"one", b"two", b"three"];
        for (ends_after, lets_go) in [(None, 1), (Some(1), 2)] {
            let link = placing(buffer());
            let stream = link.held::<Placing>();
            let mut piece = whole.map(batch).concat();
            piece.extend_from_slice(&cut[..3]);
            stream.put(&piece);
            stream.put(&cut[3..]);
            let mut next = link.next_unit();
            for (at, word) in whole.into_iter().enumerate() {
                let unit = next.expect("a whole batch");
                // SAFETY: the link stands, and the unit is over below.
                assert_eq!(unsafe { unit.bytes() }, word);
                assert!(stream.held.get(), "the unit's");
                let fronts = link.rx.fronts.get();
                if ends_after == Some(at) {
                    assert!(
                        link.unit_over(unit, AfterUnit::Passed),
                        "the next lies whole"
                    );
                    assert!(!stream.held.get(), "batch {at}: the walk ended");
                    next = link.next_unit();
                } else {
                    next = link.unit_after(unit, WalkedBy::READER).ok();
                    if at < 2 {
                        assert_eq!(link.rx.fronts.get(), fronts + 1, "batch {at}");
                    }
                }
                assert_eq!(stream.held.get(), at < 2, "batch {at}");
            }
            assert_eq!(stream.let_go.get(), lets_go);
            assert_eq!(stream.copied.get(), 0, "each read where it lay");
            assert!(next.is_none(), "the place ends in the cut batch");
            assert_eq!(received(&link).as_deref(), Some(&b"cut"[..]));
            assert_eq!(received(&link), None);
            assert_eq!(link.lost(), None);
        }
    }

    /// A place that ends with its batch goes back as the session reads on from that batch, which is
    /// handed nothing where the stream tells of no more, and asks the stream for no other place. The
    /// CONTROL is the batch put behind, a later receive's. Turned red by a link that keeps the place
    /// of a batch read to its end, or that lets go of it twice.
    #[cfg(feature = "placed-reads")]
    #[test]
    fn a_place_that_ends_with_its_batch_goes_back_as_the_session_reads_on() {
        let link = placing(buffer());
        let stream = link.held::<Placing>();
        stream.put(&batch(b"one"));
        let unit = link.next_unit().expect("a whole batch");
        assert!(stream.held.get(), "CONTROL: the unit's");
        assert_eq!(link.unit_after(unit, WalkedBy::READER).err(), Some(false));
        assert!(!stream.held.get());
        assert_eq!(stream.let_go.get(), 1);
        assert!(!link.holds_input());
        stream.put(&batch(b"two"));
        assert_eq!(received(&link).as_deref(), Some(&b"two"[..]));
        assert_eq!(stream.let_go.get(), 2);
        assert_eq!(link.lost(), None);
    }

    /// A link closed while its session holds a unit in a place of its stream's reads its peer out
    /// once the place is let go of, and one dropped meanwhile lets go of it. Turned red by a turn that reads
    /// the stream past the place held, and by a drop that leaves the place held, whose stream keeps
    /// its row for good.
    #[cfg(feature = "placed-reads")]
    #[test]
    fn a_link_that_ends_with_a_unit_held_lets_go_of_its_place() {
        use crate::session_drive::CloseTurn;
        let link = placing(buffer());
        link.stream()
            .expect("a link of a stream")
            .keep_waits(&wz_session_core::link::TxPipeline::DEFAULT);
        let stream = link.held::<Placing>();
        stream.put(&[batch(b"one"), batch(b"two")].concat());
        assert!(link.next_unit().is_some());
        assert_eq!(link.read_out_turn(5), CloseTurn::Held);
        assert!(stream.held.get(), "CONTROL: held still");
        let let_go = stream.let_go.clone();
        assert_eq!(let_go.get(), 0);
        drop(link);
        assert_eq!(let_go.get(), 1);
    }

    /// A batch kept behind one read on from is the one lent again, whole and before the batch behind
    /// it: the link stands where that batch starts, and not where the receive began or where the
    /// batch ends. Turned red by a receive that keeps from either.
    #[test]
    fn a_batch_kept_behind_another_is_lent_again_from_where_it_starts() {
        let link = link();
        let wire = [batch(b"first"), batch(b"kept"), batch(b"last")].concat();
        queue(&link, &wire);
        let first = link.next_unit().expect("the first batch");
        let kept = link
            .unit_after(first, WalkedBy::READER)
            .expect("the batch behind it");
        // SAFETY: the link stands, and the unit is over below.
        assert_eq!(unsafe { kept.bytes() }, b"kept");
        assert!(link.unit_over(kept, AfterUnit::Keep));
        assert_eq!(received(&link).as_deref(), Some(&b"kept"[..]));
        assert_eq!(received(&link).as_deref(), Some(&b"last"[..]));
        assert_eq!(received(&link), None);
    }

    /// A link says of the unit that is over whether the buffer holds the next whole, an empty batch
    /// among them, so a session that reads on is handed each with no read of the stream:
    /// the part of a batch behind waits for the next receive, though the stream holds its rest.
    /// Turned red by a link that says it holds nothing behind its first batch, or by one that reads
    /// the stream for the part.
    #[test]
    fn a_batch_read_on_from_is_followed_by_the_next_the_buffer_holds_whole() {
        let link = link();
        let mut wire = batch(b"one");
        wire.extend(batch(b"two"));
        wire.extend(batch(b""));
        wire.extend(batch(b"three"));
        wire.extend(&batch(b"four")[..3]);
        queue(&link, &wire);
        assert_eq!(received(&link).as_deref(), Some(&b"one"[..]));
        queue(&link, &batch(b"four")[3..]);
        let reads = link.pipe().reads.get();
        assert_eq!(read_on(&link), [&b"two"[..], b"", b"three"]);
        assert_eq!(link.pipe().reads.get(), reads, "from the buffer alone");
        assert_eq!(
            received(&link).as_deref(),
            Some(&b"four"[..]),
            "the part, once the stream brought its rest"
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

    /// A receive that reads more of a batch and hands none says so once, whatever the part it held
    /// already, and one that reads nothing, or hands the batch, does not. Turned red by a part that
    /// tells for as long as it is held, or by one behind a batch handed told as come at a receive
    /// that read nothing.
    #[test]
    fn a_receive_tells_the_part_of_a_batch_that_came() {
        let link = link();
        assert_eq!(received(&link), None);
        assert!(!link.part_came(), "nothing came");
        let wire = [batch(b"one"), batch(b"two")].concat();
        for piece in [&wire[..1], &wire[1..4]] {
            queue(&link, piece);
            assert_eq!(received(&link), None);
            assert!(!link.holds_input(), "a part is no input");
            assert!(link.part_came(), "{piece:?}");
            assert!(!link.part_came(), "told once");
            assert_eq!(received(&link), None);
            assert!(!link.part_came(), "nothing more came");
        }
        queue(&link, &wire[4..7]);
        assert_eq!(received(&link).as_deref(), Some(&b"one"[..]));
        assert!(!link.part_came(), "the batch says it");
        assert_eq!(received(&link), None);
        assert!(!link.part_came(), "read with the batch before it");
        queue(&link, &wire[7..]);
        assert_eq!(received(&link).as_deref(), Some(&b"two"[..]));
    }

    /// A link lends the part of a batch it holds without the length ahead of it, at its buffer's front or
    /// behind the batch before it, and under the lean transport's length of four bytes; of a length not
    /// whole, none. Turned red by a part lent with its length, or from the front of a batch handed.
    #[cfg(feature = "hears-parts")]
    #[test]
    fn a_link_lends_the_part_of_a_batch_it_holds() {
        // SAFETY: the link stands, and receives nothing before the bytes are copied.
        let part =
            |link: &StreamFlow| (link.held_part()).map(|part| unsafe { part.bytes() }.to_vec());
        let link = link();
        let wire = [batch(b"one"), batch(b"two")].concat();
        for (piece, held) in [(&wire[..1], None), (&wire[1..4], Some(&b"on"[..]))] {
            queue(&link, piece);
            assert_eq!(received(&link), None);
            assert_eq!(part(&link).as_deref(), held);
        }
        queue(&link, &wire[4..8]);
        assert_eq!(received(&link).as_deref(), Some(&b"one"[..]));
        assert_eq!(received(&link), None);
        assert_eq!(part(&link).as_deref(), Some(&b"t"[..]), "behind another");
        queue(&link, &wire[8..]);
        assert_eq!(received(&link).as_deref(), Some(&b"two"[..]));
        #[cfg(feature = "transport-lowlatency")]
        {
            link.lean_framing();
            queue(&link, &lean_batch(b"lean")[..6]);
            assert_eq!(received(&link), None);
            assert_eq!(part(&link).as_deref(), Some(&b"le"[..]));
        }
    }

    /// A receive says whether a whole batch lies behind what it lent, from the one reading of the
    /// front that follows the lend: an empty batch is one (the next receive lends it), a
    /// batch kept is one (lent again), and a length past the buffer is input the next receive takes
    /// with no read, the link ending at the receive that reads that length and the first byte of a
    /// unit that is no handshake message, which no link reads through, and not at the one before
    /// it. Turned red by such a length left as no input, whose link then stands until its session
    /// is turned for something else.
    #[test]
    fn a_receive_says_whether_a_whole_batch_lies_behind_what_it_lent() {
        let empty = link();
        let mut wire = batch(b"one");
        wire.extend(batch(b""));
        queue(&empty, &wire);
        assert_eq!(received(&empty).as_deref(), Some(&b"one"[..]));
        assert!(empty.holds_input(), "an empty batch is a whole one");
        assert_eq!(received(&empty).as_deref(), Some(&b""[..]));
        assert_eq!(received(&empty), None, "nothing behind it");
        assert!(!empty.holds_input());

        let kept = link();
        queue(&kept, &batch(b"two"));
        assert!(kept.recv_after(|_| AfterUnit::Keep));
        assert!(kept.holds_input(), "the batch kept is lent again");

        let long = link();
        let mut wire = batch(b"one");
        wire.extend([0xff, 0x00, 0x05]);
        queue(&long, &wire);
        assert_eq!(received(&long).as_deref(), Some(&b"one"[..]));
        assert!(long.holds_input(), "a length past the buffer ends the link");
        assert_eq!(
            long.lost(),
            None,
            "not ended by the receive that lent a batch"
        );
        assert_eq!(received(&long), None);
        assert_eq!(long.lost(), Some(LostCause::Unreadable));
        assert!(!long.holds_input(), "nothing is read of a link that ended");
    }

    /// A link that ends in the receive behind a unit says so where the session asked for the next
    /// one, so the session reads on and finds the link lost, with no input to wait for. CONTROL: a
    /// link with nothing behind its unit says it holds none. Turned red by an answer that is what
    /// the link's buffer holds alone.
    #[test]
    fn a_link_ended_behind_a_unit_has_its_session_read_on_to_the_end() {
        for (behind, answer, lost) in [
            (&[][..], Err(false), None),
            (
                &[0xff, 0x00, 0x05][..],
                Err(true),
                Some(LostCause::Unreadable),
            ),
        ] {
            let link = link();
            let mut wire = batch(b"one");
            wire.extend(behind);
            queue(&link, &wire);
            let unit = link.next_unit().expect("the batch before it");
            let after = link.unit_after(unit, WalkedBy::READER);
            assert_eq!(after.map(|_| ()), answer);
            assert_eq!(link.lost(), lost);
        }
    }

    /// A receive reads the front of its buffer before it reads the stream and once more for the
    /// batch it hands, and the link reads none behind a batch that was the last of its bytes; one the
    /// stream brings nothing to reads it once. Turned red by a receive that asks the front again
    /// after a read that brought nothing.
    #[test]
    fn a_receive_reads_the_front_before_the_stream_and_behind_the_batch_it_lends() {
        let link = link();
        queue(&link, &batch(b"one"));
        assert_eq!(received(&link).as_deref(), Some(&b"one"[..]));
        let first = link.rx.fronts.get();
        assert_eq!(first, 2, "before the read, and the batch");
        queue(&link, &batch(b"two"));
        assert_eq!(received(&link).as_deref(), Some(&b"two"[..]));
        assert_eq!(link.rx.fronts.get(), first + 2);
        let reads = link.pipe().reads.get();
        assert_eq!(received(&link), None, "nothing more was sent");
        assert_eq!(link.rx.fronts.get(), first + 3, "before the read alone");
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
            fronts + 1,
            "asked before the read, and not after one that leaves it short"
        );
        assert!(link.pipe().reads.get() > reads, "the stream is read");
        queue(&link, &whole[7..]);
        assert_eq!(received(&link).as_deref(), Some(&b"twelve bytes"[..]));
        assert_eq!(
            link.rx.fronts.get(),
            fronts + 3,
            "before the read, and the batch"
        );
    }

    /// A receive that ends on a whole unit leaves it whole for the next, as it leaves a front that
    /// ends the link, which the next receive takes with no read either; one that ends on the part
    /// of one leaves a part, and one that ends on none leaves the front to be read again; whether
    /// the stack may hold more is kept with each but the last. Turned red by a unit passed over or
    /// a length past the buffer left as unread, or the stack's `more` dropped from what is left.
    #[test]
    fn a_receive_leaves_what_the_front_it_read_last_says() {
        let batch = Front::Batch {
            at: 2,
            len: 3,
            used: 5,
        };
        for more in [false, true] {
            let (whole, part) = match more {
                false => (Behind::Whole, Behind::Part),
                true => (Behind::WholeMore, Behind::PartMore),
            };
            assert_eq!(Behind::after(Some(batch), more), whole);
            assert_eq!(Behind::after(Some(Front::Skip(2)), more), whole);
            assert_eq!(Behind::after(Some(Front::Partial { need: 9 }), more), part);
            assert_eq!((whole.more(), part.more()), (more, more));
            assert_eq!(Behind::after(Some(Front::TooLong), more), whole);
            assert_eq!(Behind::after(Some(Front::Closed), more), whole);
            assert_eq!(Behind::after(Some(Front::Refused), more), whole);
            assert_eq!(Behind::after(None, more), Behind::Unread);
        }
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
        assert_eq!(
            front(&[0, 0, 7], 10),
            Front::Batch {
                at: 2,
                len: 0,
                used: 2
            },
            "an empty batch"
        );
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
            link.rx.len(),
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

    /// A buffer the last read filled holds input though no whole batch: the stack still holds the
    /// rest of the batch it holds the part of, so the run of the face's walk reads on from the
    /// stack rather than end its walk and wait for what lies there already. A whole batch behind
    /// the one handed over is held as well. CONTROL: once the last batch is handed over, nothing is
    /// held. Turned red by a filled buffer answered as no input (the walk ends at every buffer and
    /// the read waits before each next one), or a whole batch held answered so.
    #[test]
    fn a_filled_buffer_holds_input() {
        let link = link();
        let mut wire = batch(&[7; 32]);
        wire.extend(batch(b"two"));
        queue(&link, &wire);
        assert_eq!(received(&link), Some(std::vec![7; 32]));
        assert_eq!(
            link.rx.held.get(),
            link.rx.len(),
            "the read filled the buffer"
        );
        assert!(
            link.holds_input(),
            "the stack holds the rest of the next batch"
        );
        assert_eq!(received(&link).as_deref(), Some(&b"two"[..]));
        assert!(
            !link.holds_input(),
            "CONTROL: nothing behind the last batch"
        );

        let behind = self::link();
        let mut wire = batch(b"one");
        wire.extend(batch(b"two"));
        queue(&behind, &wire);
        assert_eq!(received(&behind).as_deref(), Some(&b"one"[..]));
        assert!(
            behind.holds_input(),
            "the second batch lies behind the first"
        );
    }

    /// The receive lends each whole batch once, an empty one too, and nothing while only part of the
    /// next is held. Turned red by a receive that takes the length with the batch, or
    /// lends a batch twice.
    #[test]
    fn a_receive_lends_each_whole_batch_once() {
        let link = link();
        let mut wire = batch(b"");
        wire.extend(batch(b"one"));
        wire.extend(batch(b"two"));
        wire.extend(&batch(b"three")[..3]);
        queue(&link, &wire);
        assert_eq!(received(&link).as_deref(), Some(&b""[..]));
        assert_eq!(received(&link).as_deref(), Some(&b"one"[..]));
        assert_eq!(received(&link).as_deref(), Some(&b"two"[..]));
        assert_eq!(received(&link), None, "part of a batch is not one");
        queue(&link, &batch(b"three")[3..]);
        assert_eq!(received(&link).as_deref(), Some(&b"three"[..]));
    }

    /// The driver cuts a stream into batches in its own buffer, in place, and the shared window
    /// (`wz_session_core::stream_window`) cuts the bytes a reader was handed: two designs for two
    /// kinds of reader, and one rule. This holds them to it: however the stream is cut into
    /// reads, the batches they hand over are the same, but for the empty one, which the window
    /// passes over and the driver hands its session. The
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
                assert_eq!(got.len(), 4, "the empty batch is handed over");
                got.retain(|frame| !frame.is_empty());
                assert_eq!(got, expected, "delivered as [0..{i}, {i}..{j}, {j}..{len}]");
                assert_eq!(got.len(), 3, "the window passes the empty one over");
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

    /// A link whose write failed answers a question of room that it is gone, whether the question asks
    /// for a frame's bytes or not and whether its sender may wait, and lends none. Turned red by an
    /// answer of room, for which a frame is built that its link does not write.
    #[test]
    fn a_link_whose_write_failed_has_no_room_and_is_gone() {
        let link = trying();
        link.pipe().write_fails.set(true);
        assert_eq!(
            link.send_blocking(b"ours", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
        );
        for lend in [false, true] {
            for wait in [
                RoomWait::Drop { wait_us: 0 },
                RoomWait::Block { wait_us: 1_000 },
            ] {
                let (answer, lent) = link.room_for(lend, TxLane::of(Priority::DEFAULT), wait);
                assert_eq!(answer.room, LinkRoom::Gone, "lend {lend}, {wait:?}");
                assert!(lent.is_none(), "lend {lend}, {wait:?}");
            }
        }
    }

    /// What the peer sent before a write of ours failed is received before the link is lost, and
    /// the link is lost for the failed write: a peer that resets the connection leaves what it
    /// sent first in the stream, which hands it over before the reset. Turned red by a failed write
    /// that ends the link at once, whose receive then reads nothing.
    #[test]
    fn what_came_before_a_failed_write_is_received_and_the_write_is_the_cause() {
        let link = trying();
        queue(&link, &batch(b"sent before"));
        link.pipe().ends.set(true);
        link.pipe().write_fails.set(true);
        assert_eq!(
            link.send_blocking(b"ours", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
        );
        assert_eq!(
            link.lost(),
            None,
            "CONTROL: the receive has read nothing yet"
        );
        assert_eq!(received(&link).as_deref(), Some(&b"sent before"[..]));
        assert_eq!(received(&link), None);
        assert_eq!(link.lost(), Some(LostCause::OsError(BROKEN_NUMBER)));
    }

    /// A link whose receive read the bare end of its stream while a write beside it was told that the
    /// connection was reset is lost for the reset, whichever of the two is kept first: a host tells a
    /// reset once, to whichever call asks first. A write that found the pipe broken says nothing of
    /// why, so the end stands. Turned red by a link told by its first end alone, or by its write's
    /// failure whatever it says (`StreamFlow::lost`).
    #[cfg(all(feature = "call-cause", target_os = "linux"))]
    #[test]
    fn a_link_that_read_a_bare_end_is_lost_for_the_reset_its_write_met() {
        const EPIPE: i32 = 32;
        let reset = LostCause::OsError(BROKEN_NUMBER);
        for (met, told) in [
            (reset, reset),
            (LostCause::OsError(EPIPE), LostCause::PeerClosed),
        ] {
            let link = link();
            link.end(LostCause::PeerClosed);
            assert_eq!(link.lost(), Some(LostCause::PeerClosed), "CONTROL");
            link.error.set(SocketFault {
                lost: Some(met),
                lost_datagram: None,
            });
            assert_eq!(link.lost(), Some(told), "{met:?}");
            assert_eq!(link.failed_for(), told.link_cause(), "{met:?}");
        }
    }

    /// A link that failed a write and then reads why its peer ended the secure channel is lost for
    /// that, over a stream read into its buffer: the peer refuses this end and closes behind its
    /// alert, which the write that finds it closed does not read. The CONTROL is a read that fails as
    /// the stream did, whose end is the write's. Turned red by a link that keeps its first failure
    /// over what its channel said (`StreamFlow::end_with`), or a receive that ends it for the write
    /// whatever the read told (`StreamFlow::receive`).
    #[cfg(feature = "call-cause")]
    #[test]
    fn a_link_that_failed_a_write_is_lost_for_what_its_channel_then_says() {
        const ALERT: i32 = -30_592;

        /// A stream whose writes fail for the peer that is gone, and whose reads fail with this.
        struct Left(LostCause);

        impl StreamSocket for Left {
            type Error = LostCause;
            type Carried = crate::erased_socket::Present;

            fn lost_cause_of(error: &LostCause) -> LostCause {
                *error
            }

            fn ends(&self) -> StreamEnds<'_> {
                StreamEnds::Ip {
                    proto: LinkProto::Tls,
                    local: SocketAddr::from(([10, 0, 0, 2], 40_000)),
                    peer: SocketAddr::from(([10, 0, 0, 1], 7447)),
                }
            }

            fn write(&self, _bytes: &[u8]) -> Result<usize, LostCause> {
                Err(LostCause::OsError(BROKEN_NUMBER))
            }

            fn wait_readable(&self, _timeout_ms: c_int) {}

            fn try_read_by(
                &self,
                _right: crate::read_right::ReadRight<'_>,
                _buf: &mut [u8],
            ) -> Result<Option<usize>, LostCause> {
                Err(self.0)
            }

            fn shutdown(&self) {}
        }

        let write = LostCause::OsError(BROKEN_NUMBER);
        for (read, lost) in [
            (LostCause::of_channel(ALERT), LostCause::of_channel(ALERT)),
            (LostCause::OsError(5), write),
        ] {
            let link: super::StreamFlow<OneStream<Left>> =
                link_over(Left(read), buffer(), slots()).expect("the place holds the stream");
            assert_eq!(
                link.send_blocking(b"ours", Reliability::Reliable),
                LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
            );
            assert_eq!(link.failed_for(), write.link_cause(), "the write says why");
            assert_eq!(received(&link), None);
            assert_eq!(link.lost(), Some(lost), "the read told {read:?}");
        }
    }

    /// A stream that fails a write while its reads stand ends the link for that failure at the
    /// next receive that finds nothing more queued, after what was queued is handed over, and where
    /// the link's writes may be owed (`keeps-rest`) the sender is told the link owes that end
    /// (`owes_write_if_free`), which wakes its reader: a link that writes nothing more keeps no
    /// peer, whose end the stream may never give. Turned red by a receive that keeps a link whose
    /// write failed when nothing more is queued (the `Ok(None)` arm of `StreamFlow::receive`), and
    /// by a failed link that owes nothing, whose reader then waits for input that never comes.
    #[test]
    fn a_failed_write_ends_the_link_once_its_receive_finds_nothing_more_queued() {
        let link = trying();
        #[cfg(feature = "keeps-rest")]
        assert_eq!(
            link.owes_write_if_free(),
            Some(false),
            "CONTROL: a link with nothing to write owes nothing"
        );
        queue(&link, &batch(b"sent before"));
        link.pipe().write_fails.set(true);
        assert_eq!(
            link.send_blocking(b"ours", Reliability::Reliable),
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
            None,
            "CONTROL: the receive has read nothing yet"
        );
        #[cfg(feature = "call-cause")]
        assert_eq!(
            link.failed_for(),
            LostCause::OsError(BROKEN_NUMBER).link_cause(),
            "the link says why before its receive tells its end"
        );
        assert_eq!(received(&link).as_deref(), Some(&b"sent before"[..]));
        assert_eq!(received(&link), None);
        assert_eq!(link.lost(), Some(LostCause::OsError(BROKEN_NUMBER)));
        #[cfg(feature = "keeps-rest")]
        assert_eq!(
            link.owes_write_if_free(),
            Some(false),
            "a link that is gone owes nothing"
        );
    }

    /// A link whose stream failed a write answers the write of what it owes with that failure
    /// while it stands, until its receive ends it: a caller that waits for what it owes (a
    /// flush's) waits for nothing. The CONTROL is the same link before the failure, whose write
    /// answers none. Turned red by a `write_owed_now` that answers a failed stream's write as one
    /// that went.
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_link_whose_stream_failed_a_write_answers_its_owed_write_with_the_failure() {
        let link = trying();
        assert_eq!(
            link.write_owed_now(),
            Ok(()),
            "CONTROL: a stream that writes"
        );
        link.pipe().write_fails.set(true);
        assert_eq!(
            link.send_blocking(b"ours", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
        );
        assert_eq!(link.lost(), None, "the link stands");
        assert_eq!(
            link.write_owed_now(),
            Err(LostCause::OsError(BROKEN_NUMBER))
        );
    }

    /// A length the buffer cannot hold ends the link by this end's refusal, not as the peer's end
    /// of its stream: the cause a face's departure tells, and the one the session's `loss-close`
    /// policy reads, is the link's own. Turned red by a receive that ends such a link as
    /// `PeerClosed` (`StreamFraming::unreadable` answering `Front::Closed`).
    #[test]
    fn a_length_the_buffer_cannot_hold_ends_the_link() {
        let link = link();
        queue(&link, &batch(&[7u8; 33]));
        assert_eq!(received(&link), None);
        assert_eq!(link.lost(), Some(LostCause::Unreadable));
    }

    /// A link whose count of its receive buffer says more than the buffer holds has no room to read
    /// the rest of a part into, and ends by this end's refusal: a read of no room reads no bytes,
    /// which is not the peer's end. Turned red by a receive that reads its stream there all the same
    /// and ends the link as `PeerClosed`.
    #[test]
    fn a_link_with_no_room_for_the_rest_of_a_part_says_it_was_not_the_peer() {
        let link = link();
        queue(&link, &batch(&[7u8; 4]));
        let len = link.rx.len();
        link.rx.held.set(len + 1);
        assert_eq!(received(&link), None);
        assert_eq!(
            link.lost(),
            Some(LostCause::found(
                LinkCauseKind::BrokenState,
                LostCause::Unreadable
            ))
        );
    }

    /// A stream that ends with part of a unit read ends its link as an end inside the unit, by the
    /// peer's end read here and by one its stack states alike, whether the part lay in the buffer
    /// before the end or came with it; one that ends between two units as the peer's end. The link
    /// takes its Close either way where the end was read. Turned red by a receive that hands
    /// `UnitPart::NONE` to `StreamFlow::end_with` where it holds a part, or the part's bytes where it
    /// holds none.
    #[test]
    fn an_end_inside_a_unit_is_not_an_end_between_two() {
        let whole = batch(b"whole");
        let close = [0x03, 0x05];
        for part in [0, 1, 2, whole.len() - 1] {
            for apart in [false, true] {
                let link = link();
                queue(&link, &whole);
                if apart {
                    assert_eq!(received(&link).as_deref(), Some(&b"whole"[..]));
                }
                if part > 0 {
                    queue(&link, &whole[..part]);
                }
                if apart {
                    assert_eq!(received(&link), None);
                    assert_eq!(link.lost(), None, "CONTROL: the link stands");
                }
                link.pipe().ends.set(true);
                if !apart {
                    assert_eq!(received(&link).as_deref(), Some(&b"whole"[..]));
                }
                assert_eq!(received(&link), None);
                let end = LostCause::PeerClosed.inside(UnitPart::held(part));
                assert_eq!(link.lost(), Some(end), "{part} bytes, apart {apart}");
                assert_eq!(link.tx_last(&close), LinkSendOutcome::Sent, "{part}");
            }
        }
        for part in [0, 3] {
            let link = link();
            if part > 0 {
                queue(&link, &whole[..part]);
            }
            assert_eq!(received(&link), None);
            let stated = LostCause::Stated(wz_session_core::link::LinkCause::new(
                LinkCauseKind::ClosedByPeer,
                0,
            ));
            link.error.set(SocketFault {
                lost: Some(stated),
                lost_datagram: None,
            });
            assert_eq!(received(&link), None);
            assert_eq!(link.lost(), Some(stated.inside(UnitPart::held(part))));
        }
    }

    /// A link ended on a unit it cannot read, or at the end of what its peer sends, takes its Close
    /// still, as the peer may read on: the Close is written, and the link's close ends the stream
    /// behind it. CONTROL: one this side tore down takes none. Turned red by an end that has the
    /// link refuse its Close whatever its cause (`StreamFlow::refuses`), or by one that takes a put
    /// of the session's behind its end.
    #[test]
    fn a_link_ended_by_what_it_read_writes_its_close() {
        let close = [0x03, 0x05];
        for cause in [LostCause::Unreadable, LostCause::PeerClosed] {
            let link = link();
            match cause {
                LostCause::PeerClosed => link.pipe().ends.set(true),
                _ => queue(&link, &[0xff, 0xff, 0x05]),
            }
            assert_eq!(received(&link), None);
            assert_eq!(link.lost(), Some(cause));
            assert_eq!(
                link.send_blocking(b"late", Reliability::Reliable),
                LinkSendOutcome::Dropped(LinkDropCause::WriterGone),
                "{cause:?}: no frame but the Close"
            );
            assert_eq!(link.tx_last(&close), LinkSendOutcome::Sent, "{cause:?}");
            assert_eq!(link.pipe().writes.borrow().concat(), batch(&close));
            link.close(wz_session_core::link::CloseWait::Room);
            assert_eq!(link.lost(), Some(cause), "the first cause");
        }

        let ended = self::link();
        ended.end(LostCause::ReliableGap);
        assert_ne!(ended.tx_last(&close), LinkSendOutcome::Sent, "CONTROL");
        assert!(ended.pipe().writes.borrow().is_empty(), "CONTROL");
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
            LostCause::CloseExpired,
            LostCause::ClosedHere,
            LostCause::Unreadable,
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

    /// A mark of the send half says how the word stood and leaves it held with what it owed, in a
    /// build of one thread as in any. Turned red by an arm of `TxHalf::mark_held` that marks
    /// nothing, that drops what the ring owes, or that tells the word it left.
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_mark_of_the_send_half_reads_the_word_it_leaves_held() {
        for one_thread in [false, true] {
            let link = trying();
            assert_eq!(send_lent(&link, b"slow!", Some(3)), LinkSendOutcome::Sent);
            assert!(link.owes(), "CONTROL: the rest is owed");
            assert_eq!(link.tx.mark_held(one_thread), tx_half::OWED);
            let held = tx_half::OWED | tx_half::HELD;
            assert_eq!(link.tx.mark_held(one_thread), held, "the word is left held");
            assert_eq!(link.tx.mark_held(one_thread), held, "a mark twice is one");
            // The link's drop takes the half, so the marks are let go of as a hold's are.
            link.tx.let_go();
            assert_eq!(link.tx.owed_if_free(), Some(true), "free, and owing still");
        }
    }

    /// The send half is reached by one holder at a time: a service that finds it held by a send
    /// writes nothing of what is owed, and answers that the link owes, so the read never takes a
    /// debt for paid that the send beside it is paying; once the hold goes, the next service
    /// writes it. Turned red by a service that writes what is owed without holding the half
    /// (`StreamFlow::service` past a `TxHalf::try_hold` that found it held), or by `owes`
    /// reading the queue another holder has.
    #[cfg(feature = "keeps-rest")]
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
    #[cfg(feature = "keeps-rest")]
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

    /// What a holder of the send half leaves owed is recorded as it lets go, and a teller reads it
    /// with no hold of the half: the rest of a frame the stream took part of is owed once its send
    /// let go, owed still past a hold that changed nothing, and owed no more once a service wrote
    /// it and let go. Turned red by a let-go that records nothing of the ring (`TxHold`'s drop),
    /// whose teller then answers what the hold before it found, by one that forgets what the word
    /// said as the hold took the half (`TxHalf::let_go`), or by a write that reads the ring by
    /// `TxHold::region` and so leaves the let-go to answer what was owed before it.
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_teller_reads_what_the_last_holder_of_the_send_half_left_owed() {
        let link = trying();
        assert_eq!(
            link.owes_write_if_free(),
            Some(false),
            "CONTROL: nothing sent"
        );
        assert_eq!(send_lent(&link, b"slow!", Some(3)), LinkSendOutcome::Sent);
        assert_eq!(
            link.owes_write_if_free(),
            Some(true),
            "the rest is owed as the send let go"
        );
        drop(link.tx.hold());
        assert_eq!(
            link.owes_write_if_free(),
            Some(true),
            "a hold that changed nothing leaves what the one before it found"
        );
        link.pipe().takes.set(None);
        link.service();
        assert_eq!(
            link.owes_write_if_free(),
            Some(false),
            "the service wrote the rest as it held the half"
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
        let lent = link
            .tx_lend(30, Priority::Data)
            .expect("a frame of the longest");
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
        let again = link
            .tx_lend(30, Priority::Data)
            .expect("the ring is free again");
        let other = link.tx_lend(30, Priority::Data).expect("its other half");
        assert!(link.tx_lend(30, Priority::Data).is_none(), "both out");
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
            "past the frame"
        );
        assert!(
            link.tx_lend(30, Priority::Data).is_some(),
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
        let link =
            StreamFlow::over(pipe, buffer(), slots()).expect("the place holds the socket's type");
        let ends = endpoints(&link).expect("known from the connection");
        assert_eq!(ends.src.as_str(), "tcp/[fe80::2%2]:40000");
        assert_eq!(ends.dst.as_str(), "tcp/[::1]:7447");
    }

    #[test]
    fn a_closed_link_shuts_the_stream_and_is_gone() {
        let link = link();
        link.close(wz_session_core::link::CloseWait::Room);
        assert!(link.pipe().shut.get());
        assert_eq!(link.lost(), Some(LostCause::ClosedHere));
    }

    /// The ring of a test's link is free: it lends two frames of the longest, the whole of its 64
    /// bytes, which are let go.
    pub(super) fn ring_is_free(link: &StreamFlow) -> bool {
        let lent: Vec<_> = core::iter::from_fn(|| link.tx_lend(30, Priority::DEFAULT))
            .take(3)
            .collect();
        let free = lent.len() == 2;
        for frame in lent {
            link.tx_slot_abort(frame.grant.slot);
        }
        free
    }

    /// A question of room asked with no wait never waits for the stream: a link whose stream
    /// takes no bytes has room while its ring has room for a frame of the longest, and a frame
    /// sent then is owed whole, nothing written. Once the frames owed fill the ring there is no
    /// room, and a frame of bytes is refused. Every ask of the stream is for no wait, and a link
    /// that has ended has room at once, so the send that follows reports the end. Turned red by a
    /// question with no wait that waits for the stream, or one that answers room over a ring the
    /// frames owed fill.
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_question_of_room_with_no_wait_never_waits_for_the_stream() {
        let link = link();
        link.pipe().full.set(true);
        let drop = RoomWait::Drop { wait_us: 0 };
        let block = RoomWait::Block { wait_us: 0 };
        let longest = [b'l'; 30];
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, drop),
            RoomAnswer::at_once(LinkRoom::Free),
            "an empty ring"
        );
        assert_eq!(
            link.send_blocking(&longest, Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert!(link.pipe().writes.borrow().is_empty(), "nothing written");
        assert!(link.owes(), "the frame is owed");
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, drop),
            RoomAnswer::at_once(LinkRoom::Free),
            "room for another frame behind the owed one"
        );
        assert_eq!(
            link.send_blocking(&longest, Reliability::Reliable),
            LinkSendOutcome::Sent,
            "published behind the owed one"
        );
        for wait in [drop, block] {
            assert_eq!(
                link.wait_for_room(Priority::DEFAULT, wait),
                RoomAnswer::at_once(LinkRoom::Congested),
                "the frames owed fill the ring: {wait:?}"
            );
        }
        assert_eq!(
            link.send_blocking(b"third", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot),
            "a frame of bytes the full ring has no room for"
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
            link.wait_for_room(Priority::DEFAULT, RoomWait::Block { wait_us: 5_000_000 }),
            RoomAnswer::at_once(LinkRoom::Gone),
            "an ended link waits for nothing"
        );
    }

    /// A promise of room is room the ring holds back: while the permit of one frame's promise
    /// lives, a sender that asks for room is answered past it, no room where the ring holds none
    /// for one frame more, a frame lent with no promise is refused it, and a promise past the
    /// ring's room is refused; the promise's own frame, lent under it, takes the room promised, and
    /// the permit's drop gives the room back. The CONTROL is the same question before the promise,
    /// answered room. Turned red by a promise that holds nothing (`Self::room_past_promises` not
    /// asked), one granted past the ring's room, or a plain lend of the room promised.
    #[cfg(wz_room_promises)]
    #[test]
    fn a_promise_of_room_holds_it_from_every_sender_that_asks() {
        let word = wz_session_core::promise_word::PromiseWord::new();
        let link = link();
        // SAFETY: the word outlives the link and every permit of this test.
        link.lend_promises(unsafe { wz_session_core::promise_word::PromiseLend::new(&word) });
        link.pipe().full.set(true);
        let drop = RoomWait::Drop { wait_us: 0 };
        assert_eq!(
            link.send_blocking(&[b'l'; 30], Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, drop),
            RoomAnswer::at_once(LinkRoom::Free),
            "CONTROL: room for a frame behind the owed one"
        );
        let promise = link
            .try_reserve_rooms_for(Reliability::Reliable, Priority::DEFAULT, 1)
            .expect("room for the frame behind the owed one");
        assert!(promise.is_held(), "held by the ring");
        assert!(
            link.try_reserve_rooms_for(Reliability::Reliable, Priority::DEFAULT, 1)
                .is_none(),
            "no room past the frame promised"
        );
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, drop),
            RoomAnswer::at_once(LinkRoom::Congested),
            "a sender that asks is answered past the promise"
        );
        assert!(
            link.tx_lend(30, Priority::DEFAULT).is_none(),
            "a frame with no promise is lent no room past it"
        );
        let promised = link
            .tx_lend_promised(30, Priority::DEFAULT)
            .expect("the promise's frame takes the room promised");
        link.tx_slot_abort(promised.grant.slot);
        core::mem::drop(promise);
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, drop),
            RoomAnswer::at_once(LinkRoom::Free),
            "the room is back once the permit drops"
        );
    }

    /// The room a link's promises hold is counted in its row's word, so a link placed in the row
    /// after another answers its room past the promises still held on the last one, and has it
    /// once their permits drop: a promise outlives its link and its room is not promised twice.
    /// The CONTROL is the same link lent a word of its own, which promises the room at once.
    /// Turned red by a count kept by the link (the next link finds none held), or a word set back
    /// to none as it is lent again.
    #[cfg(wz_room_promises)]
    #[test]
    fn a_link_placed_after_another_answers_past_the_promises_held_on_the_last() {
        use wz_session_core::promise_word::{PromiseLend, PromiseWord};
        let (row, apart) = (PromiseWord::new(), PromiseWord::new());
        // SAFETY: both words outlive every link and every permit of this test.
        let (row_lend, apart_lend) = unsafe { (PromiseLend::new(&row), PromiseLend::new(&apart)) };
        let (class, priority) = (Reliability::Reliable, Priority::DEFAULT);
        // A link lent `lend` whose ring holds one frame its stream did not take, and has room
        // for one frame more.
        let filled = |lend: PromiseLend| {
            let link = link();
            link.lend_promises(lend);
            link.pipe().full.set(true);
            assert_eq!(
                link.send_blocking(&[b'l'; 30], class),
                LinkSendOutcome::Sent
            );
            link
        };
        let last = filled(row_lend);
        let held = last
            .try_reserve_rooms_for(class, priority, 1)
            .expect("room for the frame behind the owed one");
        core::mem::drop(last);
        assert!(held.is_held(), "the promise outlives its link");
        assert_eq!(row.promised(), 1, "counted in the row's word");
        let control = filled(apart_lend);
        assert!(
            control.try_reserve_rooms_for(class, priority, 1).is_some(),
            "CONTROL: a link counted apart has room for one frame"
        );
        let next = filled(row_lend);
        assert!(
            next.try_reserve_rooms_for(class, priority, 1).is_none(),
            "the room the last link's promise holds is not promised again"
        );
        assert_eq!(
            next.wait_for_room(priority, RoomWait::Drop { wait_us: 0 }),
            RoomAnswer::at_once(LinkRoom::Congested),
            "a sender that asks is answered past the last link's promise"
        );
        core::mem::drop(held);
        assert!(
            next.try_reserve_rooms_for(class, priority, 1)
                .is_some_and(|permit| permit.is_held()),
            "the room is promised once the last link's permit dropped"
        );
        assert_eq!(row.promised(), 0, "and given back to the row");
    }

    /// A link's send half and the promises it makes take nothing of the heap: the count lies in
    /// the word of the row the link is lent, and a permit names that word. The CONTROL is the
    /// promise, which holds room. Turned red by a count the half keeps on the heap (a shared count
    /// made with the half), or a permit boxed for its drop.
    #[cfg(wz_room_promises)]
    #[test]
    fn a_links_promises_take_nothing_of_the_heap() {
        use wz_session_core::promise_word::{PromiseLend, PromiseWord};
        let word = PromiseWord::new();
        let tx = slots();
        let (half, made) = crate::table_tests::allocations(|| super::tx_half::TxHalf::new(tx));
        assert_eq!(made, 0, "a send half made {made} block(s) of the heap");
        core::mem::drop(half);
        let link = link();
        // SAFETY: the word outlives the link and every permit of this test.
        let lend = unsafe { PromiseLend::new(&word) };
        let (held, made) = crate::table_tests::allocations(|| {
            link.lend_promises(lend);
            let permit = link.try_reserve_rooms_for(Reliability::Reliable, Priority::DEFAULT, 1);
            let held = permit.as_ref().is_some_and(RoomPermit::is_held);
            core::mem::drop(permit);
            held
        });
        assert!(held, "CONTROL: the promise holds room");
        assert_eq!(
            made, 0,
            "a promise and its drop made {made} block(s) of the heap"
        );
        assert_eq!(word.promised(), 0, "the room is given back");
    }

    /// A question of room asked with a wait, where the frames owed fill the ring, waits on the
    /// stream for room within it: a stream that takes nothing in the wait spends it whole and the
    /// link answers no room with what it waited; one that has room after its wait is written what
    /// the link owes, and the link answers room with the wait it took, a tick of its service.
    /// CONTROL: no room before the wait. Turned red by a question that ignores its wait (answered
    /// at once), or one that answers no room once the stream took what the link owed.
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_question_of_room_waits_for_the_stream_within_its_wait() {
        let link = trying();
        link.pipe().takes.set(Some(0));
        let longest = [b'l'; 30];
        for _ in 0..2 {
            assert_eq!(
                link.send_blocking(&longest, Reliability::Reliable),
                LinkSendOutcome::Sent,
                "CONTROL: owed, nothing taken"
            );
        }
        let block = RoomWait::Block { wait_us: 5_000 };
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, RoomWait::Block { wait_us: 0 }),
            RoomAnswer::at_once(LinkRoom::Congested),
            "CONTROL: the frames owed fill the ring"
        );
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, block),
            RoomAnswer {
                room: LinkRoom::Congested,
                waited_us: 5_000
            },
            "a stream that takes nothing spends the wait"
        );
        assert_eq!(
            *link.pipe().room_waits.borrow(),
            [5_000],
            "one wait, the whole"
        );
        link.pipe().room_after_wait.set(Some(usize::MAX));
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, block),
            RoomAnswer {
                room: LinkRoom::Free,
                waited_us: SERVICE_WAIT_US.min(5_000)
            },
            "room once the stream takes what the link owes"
        );
        assert!(!link.owes(), "what the link owed was written");
        assert!(
            !link.pipe().writes.borrow().is_empty(),
            "the frames were written"
        );
    }

    /// A stream that writes without waiting is never asked for room: the write is the question,
    /// as a non-blocking write is. CONTROL: a stream that cannot write without waiting is asked
    /// before each write. Turned red by a write made to a stream that would take it only by
    /// waiting.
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
        // A build that keeps the rest of a frame asks for no wait; one that writes it whole asks
        // the question its wait and the write the link's.
        #[cfg(feature = "keeps-rest")]
        let asked = [0].repeat(3);
        #[cfg(not(feature = "keeps-rest"))]
        let asked = [
            1_000,
            wz_session_core::session_init_params::WAIT_BEFORE_CLOSE_US,
        ]
        .repeat(3);
        assert_eq!(
            *control.pipe().room_waits.borrow(),
            asked,
            "CONTROL: asked before every write"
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
    #[cfg(feature = "keeps-rest")]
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

    /// A stack that learns of its peer's acknowledgements only as it is polled (lwIP in one context)
    /// has room once the link's wait for it polled it. A face whose read stopped for room is served
    /// and not read, so on a link that names its owner no wait, that wait in its service is the
    /// stack's one poll, whatever time the service is told of. Turned red by a service that does not
    /// wait for the room of such a link (`serve_datagram_within`'s reading of 0 given to a stream).
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_stack_polled_for_its_room_is_polled_by_a_service_that_reads_nothing() {
        let link = trying();
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        assert_eq!(link.input_wait(), None, "CONTROL: no wait its owner makes");
        link.pipe().takes.set(Some(0));
        assert_eq!(
            link.send_blocking(b"late", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert!(link.owes(), "CONTROL: no room until the stack is polled");
        link.pipe().room_after_wait.set(Some(64));
        let reads = link.pipe().reads.get();
        link.service_within(0);
        assert_eq!(link.pipe().reads.get(), reads, "CONTROL: nothing read");
        assert!(!link.owes(), "the wait for room polled the stack");
        assert_eq!(*link.pipe().writes.borrow(), [batch(b"late")]);
    }

    /// A frame offered behind one the stream would not take is published behind it, nothing of it
    /// written: the offer asks the stream for room once, by the write of what is owed before it.
    /// Once the stream takes bytes, the owed frame is written and then the one behind it. Turned
    /// red by a link that writes a frame ahead of one published before it.
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_frame_behind_one_owed_is_published_behind_it_and_written_after_it() {
        let link = link();
        link.pipe().full.set(true);
        assert_eq!(
            link.send_blocking(b"late", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert_eq!(*link.pipe().room_waits.borrow(), [0], "CONTROL: asked once");
        let later = lend(&link, b"later");
        assert_eq!(
            link.tx_offer(
                later.slot,
                later.headroom,
                5,
                Reliability::Reliable,
                Priority::DEFAULT,
                Carried::NONE,
            ),
            Some(LinkSendOutcome::Sent),
            "published behind the owed frame"
        );
        assert_eq!(*link.pipe().room_waits.borrow(), [0, 0], "asked once more");
        assert!(link.pipe().writes.borrow().is_empty(), "nothing written");
        link.pipe().full.set(false);
        link.service();
        assert!(!link.owes());
        assert_eq!(
            *link.pipe().writes.borrow(),
            [batch(b"late"), batch(b"later")],
            "the owed frame, then the one behind it"
        );
    }

    /// A frame published behind a reservation the session lets go unsent leaves as the reservation
    /// goes: it leads the ring then, and is written without waiting for the link's next step.
    /// Turned red by an abort that leaves the frame behind it unwritten (`write_owed` dropped from
    /// `tx_slot_abort`).
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_frame_behind_a_reservation_let_go_leaves_as_it_goes() {
        let link = trying();
        let open = lend(&link, b"open");
        assert_eq!(
            link.send_blocking(b"behind", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        assert!(
            link.pipe().writes.borrow().is_empty(),
            "CONTROL: it waits behind the reservation"
        );
        link.tx_slot_abort(open.slot);
        assert_eq!(link.pipe().writes.borrow().concat(), batch(b"behind"));
        assert!(!link.owes());
    }

    /// A stream that takes half a frame and then would block leaves the call at once: the frame is
    /// handed over, its rest is the link's to finish, nothing is written by waiting, and a frame
    /// offered meanwhile is published behind the rest, nothing of it written. The next step that
    /// finds the stream room writes the rest and then that frame. Turned red by a frame whose
    /// bytes are written inside the rest of one taken in part.
    #[cfg(feature = "keeps-rest")]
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
        let next = lend(&link, b"next");
        assert_eq!(
            link.tx_offer(
                next.slot,
                next.headroom,
                4,
                Reliability::Reliable,
                Priority::DEFAULT,
                Carried::NONE,
            ),
            Some(LinkSendOutcome::Sent),
            "published behind the rest"
        );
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
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            [frame, batch(b"next")].concat(),
            "the rest first, then the frame behind it"
        );
        assert_eq!(link.pipe().waited_writes.get(), 0);
        assert!(
            link.pipe().room_waits.borrow().is_empty(),
            "the stream was never asked"
        );
    }

    /// The bytes of a frame the stream takes only in part stay in the ring until the rest is
    /// written, so the session is not lent them again to write over what is owed; once the stream
    /// has taken them they are lent again. Turned red by a ring that lends the bytes of a record
    /// it has not finished writing (`TxRing::take_record_part` that gives a record back early).
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_lent_frame_keeps_its_bytes_until_the_stream_has_taken_them_all() {
        let link = trying();
        let lent = link
            .tx_lend(30, Priority::DEFAULT)
            .expect("a frame of the longest");
        let owed = [b'o'; 30];
        // SAFETY: the frame was just lent to this test, 32 bytes long, and its 30 bytes past the
        // headroom are inside it.
        unsafe {
            core::ptr::copy_nonoverlapping(owed.as_ptr(), lent.base.add(lent.grant.headroom), 30)
        };
        link.pipe().takes.set(Some(3));
        assert_eq!(
            link.tx_slot_send(
                lent.grant.slot,
                lent.grant.headroom,
                30,
                Reliability::Reliable,
                Priority::DEFAULT
            ),
            LinkSendOutcome::Sent
        );
        let other = link
            .tx_lend(30, Priority::DEFAULT)
            .expect("CONTROL: the ring's other half is free");
        assert!(
            link.tx_lend(30, Priority::DEFAULT).is_none(),
            "the owed frame's bytes are not lent again while the stream takes nothing"
        );
        link.pipe().takes.set(None);
        let freed = link
            .tx_lend(30, Priority::DEFAULT)
            .expect("the owed frame is written and its bytes lent");
        assert_eq!(freed.base, lent.base, "where the owed frame lay");
        assert_eq!(link.pipe().writes.borrow().concat(), batch(&owed));
        assert_eq!(
            link.pipe().waited_writes.get(),
            0,
            "written without waiting"
        );
        link.tx_slot_abort(other.grant.slot);
        link.tx_slot_abort(freed.grant.slot);
        assert!(ring_is_free(&link));
    }

    /// The frames a link published while its stream had no room leave together once it has: the
    /// stream is handed them in one gathered write. CONTROL: a stream that writes the parts one by
    /// one is handed the same bytes, a write each. Turned red by a link that writes what it owes a
    /// record at a time (`TxRegion::write_first` in `StreamFlow::write_owed`). A build whose
    /// streams post their writes or carry lanes, or whose ring keeps one record, writes a record
    /// at a time.
    #[cfg(all(wz_many_records, not(any(feature = "quic", feature = "posted-writes"))))]
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn frames_owed_together_leave_in_one_write() {
        for gathers in [true, false] {
            let link = trying();
            link.pipe().gathers.set(gathers);
            link.pipe().full.set(true);
            assert_eq!(send_lent(&link, b"one", None), LinkSendOutcome::Sent);
            assert_eq!(send_lent(&link, b"two", None), LinkSendOutcome::Sent);
            assert!(link.pipe().writes.borrow().is_empty(), "nothing taken yet");
            link.pipe().full.set(false);
            link.service();
            assert!(!link.owes(), "everything owed is written");
            let written = link.pipe().writes.borrow().clone();
            assert_eq!(written.concat(), [batch(b"one"), batch(b"two")].concat());
            assert_eq!(
                written.len(),
                if gathers { 1 } else { 2 },
                "one write for both frames where the stream gathers"
            );
        }
    }

    /// Hand `link` a frame of `bytes` it lends ([`lend`]) as a batch a window filled, which may
    /// wait in the ring for the batches behind it.
    #[cfg(all(wz_many_records, not(any(feature = "quic", feature = "posted-writes"))))]
    fn park_lent(link: &StreamFlow, bytes: &[u8]) -> LinkSendOutcome {
        let grant = lend(link, bytes);
        link.tx_slot_park(
            grant.slot,
            grant.headroom,
            bytes.len(),
            Reliability::Reliable,
            Priority::DEFAULT,
            Carried::NONE,
        )
    }

    /// A batch a window filled waits in the ring, unwritten and owing no write, so neither the
    /// link's service nor the owner's wait on room writes it; the frame handed over behind it
    /// writes both in one write. Turned red by a park that writes while the ring has room
    /// (`TxRegion::park`), by a parked batch the service writes (`StreamFlow::owes_held` that
    /// counts it), or by a frame behind it written on its own.
    #[cfg(all(wz_many_records, not(any(feature = "quic", feature = "posted-writes"))))]
    #[test]
    fn a_batch_left_for_later_leaves_with_the_frame_behind_it() {
        let link = trying();
        link.pipe().gathers.set(true);
        assert_eq!(park_lent(&link, b"one"), LinkSendOutcome::Sent);
        assert!(link.pipe().writes.borrow().is_empty(), "left for later");
        #[cfg(feature = "keeps-rest")]
        assert!(
            !link.owes_write(),
            "nothing asks the owner to wait for room"
        );
        link.service();
        assert!(
            link.pipe().writes.borrow().is_empty(),
            "nor does the service write it"
        );
        assert_eq!(send_lent(&link, b"two", None), LinkSendOutcome::Sent);
        assert_eq!(
            *link.pipe().writes.borrow(),
            [[batch(b"one"), batch(b"two")].concat()],
            "both in one write"
        );
        assert!(ring_is_free(&link));
    }

    /// Batches a window filled are left in the ring while it has room for another, and the one
    /// that leaves it none writes them all, in the order they were lent, in one write. Turned red
    /// by a park that answers room where the ring has none, which leaves the window's next batch
    /// no room to be lent, or by a write of the last batch alone.
    #[cfg(all(wz_many_records, not(any(feature = "quic", feature = "posted-writes"))))]
    #[test]
    fn a_ring_full_of_batches_left_for_later_writes_them_in_one_write() {
        let link = trying();
        link.pipe().gathers.set(true);
        let mut parked = Vec::new();
        while link.pipe().writes.borrow().is_empty() {
            let byte = b'a' + u8::try_from(parked.len()).expect("a few batches");
            assert_eq!(park_lent(&link, &[byte; 3]), LinkSendOutcome::Sent);
            parked.push(batch(&[byte; 3]));
            assert!(
                parked.len() <= wz_session_core::tx_ring::RING_RECORDS,
                "the ring fills"
            );
        }
        assert_eq!(*link.pipe().writes.borrow(), [parked.concat()]);
        assert!(parked.len() > 1, "several batches together");
        assert!(ring_is_free(&link));
    }

    /// A KeepAlive behind parked batches is let go and they are written in its place: a
    /// stream that sent nothing for a lease's quarter speaks the line with them. Turned red by a
    /// KeepAlive let go with the batches still waiting.
    #[cfg(all(wz_many_records, not(any(feature = "quic", feature = "posted-writes"))))]
    #[test]
    fn a_keep_alive_behind_a_batch_left_for_later_writes_the_batch() {
        let link = trying();
        let keep = wz_session_core::wire_const::T_MID_KEEP_ALIVE;
        assert_eq!(park_lent(&link, b"one"), LinkSendOutcome::Sent);
        assert_eq!(send_lent(&link, &[keep], None), LinkSendOutcome::Sent);
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            batch(b"one"),
            "the batch, and no KeepAlive behind it"
        );
        assert!(ring_is_free(&link));
    }

    /// A frame `link` lends of 16 bytes behind its headroom, with `bytes` written there.
    fn lend(link: &StreamFlow, bytes: &[u8]) -> wz_session_core::link::TxSlotGrant {
        let lent = link
            .tx_lend(16, Priority::DEFAULT)
            .expect("room in the ring");
        let base = lent.base;
        // SAFETY: the frame was just lent to this test, 18 bytes long, and `bytes` past its
        // headroom are inside it.
        unsafe {
            core::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                base.add(lent.grant.headroom),
                bytes.len(),
            )
        };
        lent.grant
    }

    /// Hand `link` a frame of `bytes` it lends ([`lend`]), the stream taking `takes` of it.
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

    /// Links of a session's tables of `count` transmit rings of 64 bytes, frames of up to 32, and
    /// as many receive buffers, and the tables.
    fn table_links(count: usize) -> (crate::link_storage::LinkTables, Vec<StreamFlow>) {
        let tables = crate::link_storage::tests::tables(count, 34, count, 2, 32);
        let links = (0..count)
            .map(|_| {
                let (rx, tx) = tables.claim().expect("a link's buffers");
                StreamFlow::over(Pipe::<true>::default(), rx, tx)
                    .expect("the place holds the socket's type")
            })
            .collect();
        (tables, links)
    }

    /// The links of a build that writes each frame whole in the call that sends it
    /// (`super::super::in_call`).
    #[cfg(not(feature = "keeps-rest"))]
    mod written_in_the_call {
        use super::*;

        /// The session's `wait_before_close` of these links, in microseconds.
        const WAIT_US: u64 = 40_000;

        /// A link as [`trying`] makes one, told a session's waits.
        fn shaped(write_wait_us: u64) -> StreamFlow {
            shaped_to_close(write_wait_us, wz_session_core::link::DEFAULT_KEEP_ALIVE_US)
        }

        /// [`shaped`], its close waiting `close_wait_us`.
        fn shaped_to_close(write_wait_us: u64, close_wait_us: u64) -> StreamFlow {
            let link = trying();
            link.stream()
                .expect("a stream link")
                .keep_waits(&wz_session_core::link::TxPipeline {
                    write_wait_us,
                    close_wait_us,
                    ..wz_session_core::link::TxPipeline::DEFAULT
                });
            link
        }

        /// A frame its stream began waits as long as one it did not, and its link's close waits what
        /// it was told, whatever a write does. A wait past what the word holds is the longest it
        /// holds. Turned red by one wait read for both, or by a wait cut to its low bits.
        #[test]
        fn a_write_waits_its_own_wait_and_the_close_another() {
            let most = u64::from(u32::MAX) - 1;
            for (write, close) in [(WAIT_US, WAIT_US / 4), (WAIT_US / 4, WAIT_US), (0, WAIT_US)] {
                for taken in [0, 3] {
                    let link = shaped_to_close(write, close);
                    let _ = send_lent(&link, b"first", Some(taken));
                    assert_eq!(*link.pipe().room_waits.borrow(), [write], "{taken} taken");
                    let state = link.stream().expect("a stream link");
                    assert_eq!(state.close_wait_us(), close);
                }
            }
            let state = shaped_to_close(u64::MAX, u64::MAX);
            let state = state.stream().expect("a stream link");
            assert_eq!([state.write_wait_us(), state.close_wait_us()], [most; 2]);
        }

        /// A frame its stream takes in part is whole on the wire when its send returns, the rest
        /// written in the same call once the stream has room, and its ring is free. CONTROL: one
        /// wait was made, of the session's whole wait. Turned red by a send that returns with a
        /// tail in the ring.
        #[test]
        fn a_frame_taken_in_part_is_whole_when_its_send_returns() {
            let link = shaped(WAIT_US);
            link.pipe().room_after_wait.set(Some(64));
            assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
            assert_eq!(*link.pipe().room_waits.borrow(), [WAIT_US], "CONTROL");
            assert_eq!(
                *link.pipe().writes.borrow(),
                [batch(b"first")[..3].to_vec(), batch(b"first")[3..].to_vec()]
            );
            assert!(ring_is_free(&link));
        }

        /// A stream that takes a few bytes after each wait is waited for as long as it takes: the
        /// whole wait is given again with each byte it takes. Turned red by a write whose waits add
        /// up over the frame.
        #[test]
        fn a_stream_that_takes_a_little_at_a_time_is_given_the_whole_wait_again() {
            let link = shaped(WAIT_US);
            link.pipe().trickle.set(Some(1));
            assert_eq!(send_lent(&link, b"slow!", Some(1)), LinkSendOutcome::Sent);
            assert_eq!(link.pipe().writes.borrow().concat(), batch(b"slow!"));
            assert_eq!(
                *link.pipe().room_waits.borrow(),
                [WAIT_US; 6],
                "each wait is the whole one"
            );
        }

        /// A frame its stream began and took no more of for the link's whole wait ends no link: the
        /// send answers sent, and its rest stands first in the ring. A frame behind it finds no room,
        /// the stream asked for none of the wait, and once the stream takes bytes again the rest goes
        /// before that frame, so the peer reads both whole. CONTROL: the wait was made, or for a link
        /// told a wait of nothing asked once. Turned red by a link that ends for the time its stream
        /// took nothing, by a rest let go, or by a frame written into it.
        #[test]
        fn a_frame_begun_stands_past_the_wait_and_its_rest_goes_first() {
            for wait_us in [WAIT_US, 0] {
                let link = shaped(wait_us);
                assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
                assert_eq!(*link.pipe().room_waits.borrow(), [wait_us], "CONTROL");
                assert!(!ring_is_free(&link), "the rest is kept");
                let ask = || {
                    link.room_for(
                        false,
                        TxLane::of(Priority::DEFAULT),
                        RoomWait::Block { wait_us },
                    )
                };
                assert_eq!(ask().0.room, LinkRoom::Congested);
                assert_eq!(link.pipe().room_waits.borrow().last(), Some(&0), "no wait");
                assert_eq!(received(&link), None);
                assert_eq!((link.unwritable(), link.lost()), (false, None), "it stands");
                assert_eq!(link.pipe().writes.borrow().concat(), batch(b"first")[..3]);
                link.pipe().takes.set(None);
                assert_eq!(ask().0.room, LinkRoom::Free);
                assert_eq!(link.pipe().writes.borrow().concat(), batch(b"first"));
                assert_eq!(send_lent(&link, b"next", None), LinkSendOutcome::Sent);
                assert_eq!(
                    link.pipe().writes.borrow().concat(),
                    [batch(b"first"), batch(b"next")].concat()
                );
                assert!(ring_is_free(&link));
            }
        }

        /// The link's KeepAlive writes the rest of a frame on, so a peer that reads again has it with
        /// no other send of the link's, and answers no room while some of the rest is left, so its
        /// session owes it still. Turned red by a KeepAlive that leaves the rest to the next frame,
        /// that goes into it, or that says it was sent behind a rest its stream did not take.
        #[test]
        fn a_keep_alive_writes_the_rest_of_a_frame_on() {
            let link = shaped(WAIT_US);
            assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
            link.pipe().takes.set(Some(1));
            let keep_alive = [wz_session_core::wire_const::T_MID_KEEP_ALIVE];
            for _ in 0..2 {
                assert_eq!(
                    link.send_blocking(&keep_alive, Reliability::Reliable),
                    LinkSendOutcome::Dropped(LinkDropCause::NoRoom)
                );
            }
            let written = link.pipe().writes.borrow().concat();
            assert_eq!(written, batch(b"first")[..4], "CONTROL: one byte more");
            link.pipe().takes.set(None);
            let sent = link.send_blocking(&keep_alive, Reliability::Reliable);
            assert_eq!(sent, LinkSendOutcome::Sent);
            let written = link.pipe().writes.borrow().concat();
            assert!(written.starts_with(&batch(b"first")), "{written:?}");
            assert!(ring_is_free(&link));
        }

        /// A sender that may wait for the room a rest holds waits as long as the stream goes on taking
        /// it: each byte gives it its wait again. Turned red by a wait counted over the rest, or by a
        /// sender told there is no room while the peer reads.
        #[test]
        fn a_sender_waits_for_a_rest_as_long_as_its_stream_takes_it() {
            let link = shaped(WAIT_US);
            assert_eq!(send_lent(&link, b"slow!", Some(1)), LinkSendOutcome::Sent);
            // The peer reads again: the wait it had spent is given back with its first byte.
            link.pipe().takes.set(Some(1));
            link.pipe().trickle.set(Some(1));
            link.pipe().room_waits.borrow_mut().clear();
            let block = RoomWait::Block { wait_us: WAIT_US };
            let (answer, _) = link.room_for(false, TxLane::of(Priority::DEFAULT), block);
            assert_eq!(answer.room, LinkRoom::Free);
            assert_eq!(link.pipe().writes.borrow().concat(), batch(b"slow!"));
            let waits = link.pipe().room_waits.borrow();
            assert!(
                waits.len() >= 5 && waits.iter().all(|wait| *wait == WAIT_US),
                "{waits:?}"
            );
        }

        /// Lend `link` a frame of `bytes` a sender that may drop it asked within `wait_us`, and hand it
        /// over, the stream taking `takes` of it.
        fn send_droppable(
            link: &StreamFlow,
            bytes: &[u8],
            wait_us: u64,
            takes: Option<usize>,
        ) -> LinkSendOutcome {
            let wait = RoomWait::Drop { wait_us };
            let (answer, lent) = link.room_for(true, TxLane::of(Priority::DEFAULT), wait);
            assert_eq!(answer.room, LinkRoom::Free);
            let lent = lent.expect("a record");
            let start = lent.grant.headroom;
            assert!(start + bytes.len() <= lent.len);
            // SAFETY: the record was lent just now to this call alone, `lent.len` bytes from
            // `lent.base`, and the bytes behind its headroom are inside it.
            unsafe {
                core::ptr::copy_nonoverlapping(bytes.as_ptr(), lent.base.add(start), bytes.len());
            }
            link.pipe().takes.set(takes);
            link.tx_slot_send(
                lent.grant.slot,
                start,
                bytes.len(),
                Reliability::Reliable,
                Priority::DEFAULT,
            )
        }

        /// A frame that may be dropped waits for nothing in its write: its sender's wait was the ask
        /// its room was lent for. What its stream does not take, a part or all of it, is answered sent
        /// and stands first in the ring, and the frame behind it, one that may not be dropped, has its
        /// whole wait and goes behind it whole. CONTROL: the same frame lent with no ask waits. Turned
        /// red by a droppable frame that waits in its write, by one let go there, or by one that
        /// spends the next frame's wait.
        #[test]
        fn a_droppable_frame_waits_for_nothing_in_its_write() {
            for taken in [0, 3] {
                let link = shaped(WAIT_US);
                let sent = send_droppable(&link, b"first", 1_000, Some(taken));
                assert_eq!(sent, LinkSendOutcome::Sent, "{taken}");
                let waits = link.pipe().room_waits.borrow().clone();
                assert!(waits.iter().all(|wait| *wait == 0), "{taken}: {waits:?}");
                assert!(link.leaves_rest() && !ring_is_free(&link), "{taken}: kept");
                let lane = TxLane::of(Priority::DEFAULT);
                let block = RoomWait::Block { wait_us: WAIT_US };
                link.pipe().room_waits.borrow_mut().clear();
                link.pipe().room_after_wait.set(Some(usize::MAX));
                let (answer, _) = link.room_for(false, lane, block);
                assert_eq!(answer.room, LinkRoom::Free, "{taken}");
                assert_eq!(link.pipe().room_waits.borrow()[0], WAIT_US, "{taken}");
                assert_eq!(send_lent(&link, b"next", None), LinkSendOutcome::Sent);
                assert_eq!(
                    link.pipe().writes.borrow().concat(),
                    [batch(b"first"), batch(b"next")].concat(),
                    "{taken}"
                );
            }

            let link = shaped(WAIT_US);
            let _ = send_lent(&link, b"first", Some(3));
            assert_eq!(*link.pipe().room_waits.borrow(), [WAIT_US], "CONTROL");
        }

        /// A record lent for a frame that may be dropped is given back as any is. Turned red by an
        /// abort that reads the name of the slot without what it says of the frame.
        #[test]
        fn a_record_lent_for_a_droppable_frame_is_given_back() {
            let link = shaped(WAIT_US);
            let wait = RoomWait::Drop { wait_us: 0 };
            let (_, lent) = link.room_for(true, TxLane::of(Priority::DEFAULT), wait);
            let lent = lent.expect("a record");
            assert!(!ring_is_free(&link), "CONTROL: lent");
            link.tx_slot_abort(lent.grant.slot);
            assert!(ring_is_free(&link));
            assert_eq!(send_lent(&link, b"next", None), LinkSendOutcome::Sent);
        }

        /// A sender of a message that may be dropped waits for the room a rest holds no longer than its
        /// own wait in all, however the stream goes on taking the rest: what it did not write of it the
        /// next ask writes on. Turned red by a byte taken that gives such a sender its wait again.
        #[test]
        fn a_droppable_message_waits_for_a_rest_its_own_wait_in_all() {
            const DROP_US: u64 = 3 * SERVICE_WAIT_US;
            let link = shaped(WAIT_US);
            let long = [b'x'; 24];
            assert_eq!(
                send_droppable(&link, &long, 0, Some(1)),
                LinkSendOutcome::Sent
            );
            link.pipe().trickle.set(Some(1));
            link.pipe().trickle_us.set(Some(SERVICE_WAIT_US));
            link.pipe().room_waits.borrow_mut().clear();
            let wait = RoomWait::Drop { wait_us: DROP_US };
            let (answer, lent) = link.room_for(true, TxLane::of(Priority::DEFAULT), wait);
            assert_eq!(answer.room, LinkRoom::Congested);
            assert!(lent.is_none() && link.leaves_rest());
            let waits = link.pipe().room_waits.borrow().clone();
            assert!(waits.len() > 1, "CONTROL: the stream took some: {waits:?}");
            assert!(
                waits.windows(2).all(|two| two[1] < two[0]) && waits[0] == DROP_US,
                "one wait, less each time: {waits:?}"
            );
            assert_eq!(answer.waited_us, DROP_US);
        }

        /// `first` lent for a frame that may be dropped and `second` behind it, which is published: two
        /// records, the first still its session's. The first, with what hands it over.
        #[cfg(wz_many_records)]
        fn two_records(link: &StreamFlow) -> (TxSlot, usize) {
            let wait = RoomWait::Drop { wait_us: 0 };
            let (_, lent) = link.room_for(true, TxLane::of(Priority::DEFAULT), wait);
            let lent = lent.expect("a record");
            let start = lent.grant.headroom;
            // SAFETY: the record was lent just now to this call alone, and holds the five bytes
            // behind its headroom.
            unsafe { core::ptr::copy_nonoverlapping(b"first".as_ptr(), lent.base.add(start), 5) };
            link.pipe().takes.set(Some(0));
            assert_eq!(send_lent(link, b"second", Some(0)), LinkSendOutcome::Sent);
            assert!(link.pipe().writes.borrow().is_empty(), "CONTROL: behind it");
            link.pipe().room_waits.borrow_mut().clear();
            (lent.grant.slot, start)
        }

        /// What the ring holds behind a rest is waited for by whoever asks for its room, as the rest is:
        /// a sender that may drop its message waits its own wait in all, one that may not its whole wait
        /// again with each byte taken. The peer reads both frames whole. Turned red by a record behind
        /// the rest written within the link's wait (`StreamFlow::write_owed`).
        #[cfg(wz_many_records)]
        #[test]
        fn a_record_behind_a_rest_is_waited_for_as_its_asker_may_wait() {
            const DROP_US: u64 = 5 * SERVICE_WAIT_US;
            for wait in [
                RoomWait::Drop { wait_us: DROP_US },
                RoomWait::Block { wait_us: WAIT_US },
            ] {
                let link = shaped(WAIT_US);
                let (slot, start) = two_records(&link);
                link.pipe().takes.set(Some(1));
                let (lane, channel) = (Priority::DEFAULT, Reliability::Reliable);
                let sent = link.tx_slot_send(slot, start, 5, channel, lane);
                assert_eq!(sent, LinkSendOutcome::Sent);
                assert!(link.leaves_rest(), "CONTROL: the first is cut");
                link.pipe().room_waits.borrow_mut().clear();
                link.pipe().trickle.set(Some(6));
                link.pipe().trickle_us.set(Some(SERVICE_WAIT_US));
                let (answer, _) = link.room_for(false, TxLane::of(lane), wait);
                assert_eq!(answer.room, LinkRoom::Free, "{wait:?}");
                let waits = link.pipe().room_waits.borrow().clone();
                assert!(waits.len() > 1, "CONTROL: both were waited for: {waits:?}");
                for (at, waited) in (0u64..).zip(&waits) {
                    let left_us = match wait {
                        RoomWait::Drop { wait_us } => wait_us - at * SERVICE_WAIT_US,
                        RoomWait::Block { wait_us } => wait_us,
                    };
                    assert_eq!(*waited, left_us, "{wait:?}: {waits:?}");
                }
                assert_eq!(
                    link.pipe().writes.borrow().concat(),
                    [batch(b"first"), batch(b"second")].concat()
                );
            }
        }

        /// A frame given back unwritten lets the one published behind it lead, which the link offers its
        /// stream and waits for no more: what the stream does not take of it, all of it here, stands first
        /// for the link's next step, as it was answered sent. Turned red by a give-back that waits for
        /// the stream, or that lets go of what it did not take.
        #[cfg(wz_many_records)]
        #[test]
        fn a_frame_given_back_waits_for_nothing_and_keeps_the_one_behind_it() {
            let link = shaped(WAIT_US);
            let (slot, _) = two_records(&link);
            link.tx_slot_abort(slot);
            let waits = link.pipe().room_waits.borrow().clone();
            assert!(waits.iter().all(|wait| *wait == 0), "{waits:?}");
            assert!(link.leaves_rest() && !ring_is_free(&link), "it stands");
            assert_eq!(send_lent(&link, b"third", None), LinkSendOutcome::Sent);
            assert_eq!(
                link.pipe().writes.borrow().concat(),
                [batch(b"second"), batch(b"third")].concat()
            );
        }

        /// A batch its sender keeps is that sender's still where the stream takes nothing now, the link
        /// asked with no wait and nothing of it written, and goes as soon as it takes some, its rest left
        /// in the ring. Turned red by a batch taken from its sender for a stream that is full, or by one
        /// waited for in its write.
        #[test]
        fn a_batch_its_sender_keeps_is_handed_to_a_stream_that_takes_some_of_it() {
            let link = shaped(WAIT_US);
            let grant = lend(&link, b"batch");
            let offer = || {
                let (lane, channel) = (Priority::DEFAULT, Reliability::Reliable);
                let carried = wz_session_core::link::Carried::NONE;
                link.tx_offer(grant.slot, grant.headroom, 5, channel, lane, carried)
            };
            link.pipe().full.set(true);
            assert_eq!(offer(), None, "the sender's still");
            assert!(link.pipe().writes.borrow().is_empty() && !link.leaves_rest());
            link.pipe().full.set(false);
            link.pipe().takes.set(Some(3));
            assert_eq!(offer(), Some(LinkSendOutcome::Sent));
            assert!(link.leaves_rest(), "its rest stands");
            let waits = link.pipe().room_waits.borrow().clone();
            assert!(waits.iter().all(|wait| *wait == 0), "{waits:?}");
            assert_eq!(send_lent(&link, b"next", None), LinkSendOutcome::Sent);
            assert_eq!(
                link.pipe().writes.borrow().concat(),
                [batch(b"batch"), batch(b"next")].concat()
            );
        }

        /// A frame that may not be dropped and that its stream took nothing of for its whole wait goes
        /// alone: the one published behind it was answered sent, and the peer reads it once it reads again.
        /// Turned red by a let-go of every record the ring has published (`StreamFlow::not_handed`).
        #[cfg(wz_many_records)]
        #[test]
        fn a_frame_let_go_for_room_spares_the_one_behind_it() {
            let link = shaped(WAIT_US);
            let first = lend(&link, b"first");
            assert_eq!(
                send_lent(&link, b"second", Some(0)),
                LinkSendOutcome::Sent,
                "CONTROL: behind it"
            );
            let (lane, channel) = (Priority::DEFAULT, Reliability::Reliable);
            let sent = link.tx_slot_send(first.slot, first.headroom, 5, channel, lane);
            assert_eq!(sent, LinkSendOutcome::Dropped(LinkDropCause::NoRoom));
            assert_eq!(link.pipe().room_waits.borrow()[0], WAIT_US, "CONTROL");
            assert!(link.leaves_rest(), "the one behind it stands");
            assert_eq!(send_lent(&link, b"third", None), LinkSendOutcome::Sent);
            assert_eq!(
                link.pipe().writes.borrow().concat(),
                [batch(b"second"), batch(b"third")].concat()
            );
            assert!(ring_is_free(&link));
        }

        /// A batch left in the ring that takes the room past what the link promised is waited for as its
        /// asker may wait. CONTROL: the ring without it has that room. Turned red by an ask told there is
        /// no room at once, or by one that waits the link's own wait for the batch.
        #[cfg(all(
            wz_room_promises,
            wz_many_records,
            not(any(feature = "quic", feature = "posted-writes"))
        ))]
        #[test]
        fn a_batch_that_takes_the_room_past_a_promise_is_waited_for_as_its_asker_may() {
            const DROP_US: u64 = 5 * SERVICE_WAIT_US;
            for wait in [
                RoomWait::Drop { wait_us: DROP_US },
                RoomWait::Block { wait_us: WAIT_US },
            ] {
                let word = wz_session_core::promise_word::PromiseWord::new();
                let link = shaped(WAIT_US);
                // SAFETY: the word is declared before the link, so it stands for as long as the link
                // and the permit below.
                link.lend_promises(unsafe {
                    wz_session_core::promise_word::PromiseLend::new(&word)
                });
                let (lane, channel) = (Priority::DEFAULT, Reliability::Reliable);
                let permit = link.try_reserve_rooms_for(channel, lane, 1).expect("room");
                let asked = || link.room_for(false, TxLane::of(lane), wait).0;
                assert_eq!(asked().room, LinkRoom::Free, "CONTROL");
                assert_eq!(park_lent(&link, b"left"), LinkSendOutcome::Sent);
                assert!(link.pipe().writes.borrow().is_empty(), "CONTROL: left");
                link.pipe().takes.set(Some(0));
                link.pipe().room_waits.borrow_mut().clear();
                link.pipe().room_after_wait.set(Some(usize::MAX));
                assert_eq!(asked().room, LinkRoom::Free, "{wait:?}");
                let waits = link.pipe().room_waits.borrow().clone();
                assert!(waits.contains(&wait.wait_us()), "{wait:?}: {waits:?}");
                assert!(waits.iter().all(|us| *us <= wait.wait_us()), "{waits:?}");
                assert_eq!(link.pipe().writes.borrow().concat(), batch(b"left"));
                drop(permit);
            }
        }

        /// The Close of a link goes behind the rest of a frame, and never into it: written once the
        /// stream takes the rest, and not at all while it takes none. Turned red by a Close whose
        /// bytes the peer reads as the frame's.
        #[test]
        fn a_close_goes_behind_the_rest_of_a_frame() {
            let close = [wz_session_core::wire_const::T_MID_CLOSE | 0x20, 0x07];
            for reads in [false, true] {
                let link = shaped(0);
                assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
                if reads {
                    link.pipe().takes.set(None);
                }
                let _ = link.tx_last(&close);
                let written = link.pipe().writes.borrow().concat();
                if reads {
                    assert_eq!(written, [batch(b"first"), batch(&close)].concat());
                } else {
                    assert_eq!(written, batch(b"first")[..3]);
                }
            }
        }

        /// The Close of a link its stream has no room for waits for none where it is handed over: it
        /// stands first in the ring, whole or behind the byte the stream took, and the turns of the
        /// link's close write it once the stream takes it. To a peer told gone it is let go, the link
        /// standing. CONTROL: a frame waits the whole wait. Turned red by a Close that waits in its
        /// hand-over, or by one let go there.
        #[test]
        fn a_close_waits_for_no_room_and_stands_for_the_turns_of_the_close() {
            let close = [wz_session_core::wire_const::T_MID_CLOSE | 0x20, 0x07];
            for taken in [0, 1] {
                let link = shaped(WAIT_US);
                link.pipe().takes.set(Some(taken));
                assert_eq!(link.tx_last(&close), LinkSendOutcome::Sent);
                let waits = link.pipe().room_waits.borrow().clone();
                assert!(waits.iter().all(|wait| *wait == 0), "{taken}: {waits:?}");
                assert!(!ring_is_free(&link), "{taken}: the Close is kept");
                assert!(matches!(link.close_turn(0), CloseTurn::Owes { .. }));
                link.pipe().takes.set(None);
                assert!(!matches!(link.close_turn(1), CloseTurn::Owes { .. }));
                assert_eq!(link.pipe().writes.borrow().concat(), batch(&close));
            }

            let link = shaped(WAIT_US);
            link.peer_gone();
            link.pipe().takes.set(Some(0));
            assert_ne!(link.tx_last(&close), LinkSendOutcome::Sent);
            assert!(ring_is_free(&link));
            assert_eq!(link.lost(), None);

            let link = shaped(WAIT_US);
            let _ = send_lent(&link, b"first", Some(0));
            assert_eq!(*link.pipe().room_waits.borrow(), [WAIT_US], "CONTROL");
        }

        /// A frame its stream takes no byte of for the link's whole wait is let go, its send answers
        /// no room, and the link stands: a frame behind it asks the stream for no wait,
        /// and the next the stream takes leaves whole and gives the wait back. CONTROL: the first
        /// frame waited the whole wait. Turned red by a link that ends for a frame it never began, by
        /// a frame let go that still lies in the ring, by a second wait on a stream that took nothing
        /// since, or by a wait that stays spent.
        #[test]
        fn a_frame_its_stream_takes_nothing_of_is_let_go_and_its_link_stands() {
            let link = shaped(WAIT_US);
            assert_eq!(
                send_lent(&link, b"first", Some(0)),
                LinkSendOutcome::Dropped(LinkDropCause::NoRoom)
            );
            assert_eq!(*link.pipe().room_waits.borrow(), [WAIT_US], "CONTROL");
            assert!(ring_is_free(&link), "the frame's bytes are free");
            assert!(!link.unwritable(), "the link stands");
            let no_room = LinkSendOutcome::Dropped(LinkDropCause::NoRoom);
            assert_eq!(send_lent(&link, b"behind", Some(0)), no_room);
            assert_eq!(*link.pipe().room_waits.borrow(), [WAIT_US, 0], "no wait");
            assert_eq!(send_lent(&link, b"next", None), LinkSendOutcome::Sent);
            assert_eq!(link.pipe().writes.borrow().concat(), batch(b"next"));
            assert_eq!(send_lent(&link, b"late", Some(0)), no_room);
            let given_back = [WAIT_US, 0, WAIT_US];
            assert_eq!(*link.pipe().room_waits.borrow(), given_back);
        }

        /// A question of room that waits for nothing is answered by the stream itself, though no frame
        /// found it full yet, so a sender that may not wait is told before it writes. CONTROL: a send
        /// that lends its room asks nothing, and the link stands after either answer. Turned red by a
        /// question answered by the last frame alone (`StreamFlow::room_for`).
        #[test]
        fn a_question_that_waits_for_nothing_asks_a_stream_no_frame_found_full() {
            let link = shaped(WAIT_US);
            let now = RoomWait::Drop { wait_us: 0 };
            let ask = |room| {
                assert_eq!(
                    link.wait_for_room(Priority::Control, now),
                    RoomAnswer::at_once(room)
                );
            };
            link.pipe().full.set(true);
            ask(LinkRoom::Congested);
            assert_eq!(*link.pipe().room_waits.borrow(), [0], "asked for no wait");
            link.pipe().full.set(false);
            ask(LinkRoom::Free);
            assert_eq!(*link.pipe().room_waits.borrow(), [0, 0]);
            assert_eq!(send_lent(&link, b"first", None), LinkSendOutcome::Sent);
            assert_eq!(*link.pipe().room_waits.borrow(), [0, 0], "CONTROL");
        }

        /// A send that waits for its stream's room when the link's peer is told gone ends there, its
        /// stream's sending half ended: the send answers the writer gone. CONTROL: one wait was made,
        /// of the whole wait. A peer told gone with no send waiting leaves the stream its sending
        /// half, for the link's Close. Turned red by a `peer_gone` that leaves the wait to its
        /// bound, or that ends the stream of a link no send waits on.
        #[test]
        fn a_send_waiting_for_room_ends_as_its_peer_is_told_gone() {
            let link = std::rc::Rc::new(shaped(WAIT_US));
            let told = std::rc::Rc::clone(&link);
            *link.pipe().beside_wait.borrow_mut() =
                Some(std::boxed::Box::new(move || told.peer_gone()));
            assert_eq!(
                send_lent(&link, b"first", Some(0)),
                LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
            );
            assert_eq!(*link.pipe().room_waits.borrow(), [WAIT_US], "CONTROL");
            assert_eq!(link.pipe().shutdowns.get(), 1);

            let link = shaped(WAIT_US);
            link.pipe().room_after_wait.set(Some(64));
            assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
            link.peer_gone();
            assert_eq!(link.pipe().shutdowns.get(), 0, "no send waits");
            assert_eq!(send_lent(&link, b"close", None), LinkSendOutcome::Sent);
        }

        /// A send that waits in its link as a close of its session begins gives up once nothing is
        /// left of the close, the turn the close began in taken off it whole, and the link ends as
        /// one whose close gave up on its peer. CONTROL: beside no close it waits its whole wait, a
        /// look at a time, and the link stands. Turned red by a wait made in one turn, or by one the
        /// close is not told of.
        #[cfg(wz_close_time)]
        #[test]
        fn a_send_that_waits_in_its_link_ends_with_the_time_of_the_close_beside_it() {
            use wz_session_core::close_time::{CloseTime, CloseTimeLend};
            const LOOK_US: u64 = CloseTime::LOOK_US;
            for closes in [false, true] {
                let word = std::rc::Rc::new(CloseTime::new());
                let link = shaped(5 * LOOK_US / 2);
                // SAFETY: the word is dropped after the link's last wait.
                link.lend_close_time(unsafe { CloseTimeLend::new(&word) });
                if closes {
                    let begun = std::rc::Rc::clone(&word);
                    *link.pipe().beside_wait.borrow_mut() =
                        Some(std::boxed::Box::new(move || begun.begin(LOOK_US + 7)));
                }
                let sent = send_lent(&link, b"first", Some(0));
                let waits = link.pipe().room_waits.borrow().clone();
                if !closes {
                    assert_eq!(waits, [LOOK_US, LOOK_US, LOOK_US / 2], "CONTROL");
                    assert_eq!(sent, LinkSendOutcome::Dropped(LinkDropCause::NoRoom));
                    assert!(!link.unwritable(), "CONTROL: the link stands");
                    continue;
                }
                assert_eq!(waits, [LOOK_US, 7]);
                assert_eq!(word.left_us(), Some(0));
                assert_eq!(sent, LinkSendOutcome::Dropped(LinkDropCause::WriterGone));
                let why = link.error.get().map(SocketFault::cause);
                assert_eq!(why, Some(LostCause::CloseExpired));
            }
        }

        /// A send that waits on the thread that reads its link reads it ahead: input that is no
        /// Close leaves it waiting out its bound, and the link then hands that input over. Turned
        /// red by a wait for room alone.
        #[test]
        fn a_send_that_waits_reads_its_link_ahead_and_the_input_is_handed_over_after() {
            let link = std::rc::Rc::new(shaped(WAIT_US));
            let read = std::rc::Rc::clone(&link);
            *link.pipe().beside_wait.borrow_mut() =
                Some(std::boxed::Box::new(move || queue(&read, &batch(b"data"))));
            assert_eq!(
                send_lent(&link, b"first", Some(0)),
                LinkSendOutcome::Dropped(LinkDropCause::NoRoom)
            );
            assert_eq!(*link.pipe().room_waits.borrow(), [WAIT_US, WAIT_US]);
            assert!(link.pipe().pieces.borrow().is_empty(), "read ahead");
            assert_eq!(received(&link).as_deref(), Some(&b"data"[..]));
        }

        /// A send that waits for room ends as its link's peer leaves: by a Close read ahead, behind
        /// a batch of data, or by its end of the stream. The send answers the writer gone, and the
        /// link ends for its peer, what came before the Close handed over first. CONTROL: one wait
        /// was made. Turned red by a wait for room alone.
        #[test]
        fn a_send_that_waits_ends_as_the_peers_close_or_end_comes() {
            for ends in [false, true] {
                let link = std::rc::Rc::new(shaped(WAIT_US));
                let left = std::rc::Rc::clone(&link);
                *link.pipe().beside_wait.borrow_mut() = Some(std::boxed::Box::new(move || {
                    if ends {
                        left.pipe().ends.set(true);
                    } else {
                        let close = batch(&[wz_session_core::wire_const::T_MID_CLOSE, 0]);
                        queue(&left, &[batch(b"data"), close].concat());
                    }
                }));
                assert_eq!(
                    send_lent(&link, b"first", Some(0)),
                    LinkSendOutcome::Dropped(LinkDropCause::WriterGone),
                    "ends {ends}"
                );
                assert_eq!(*link.pipe().room_waits.borrow(), [WAIT_US], "CONTROL");
                if !ends {
                    assert_eq!(received(&link).as_deref(), Some(&b"data"[..]));
                    assert!(received(&link).is_some(), "the Close itself");
                }
                assert_eq!(received(&link), None);
                assert_eq!(link.lost(), Some(LostCause::PeerClosed));
            }
        }

        /// A frame its stream takes nothing of on a link whose peer was told gone before the send
        /// waited is answered the writer gone, as one told so inside its wait is: nothing makes room
        /// for it again. The link's next frame, its Close, is still handed to the stream. CONTROL:
        /// the send waited for nothing, and the same send on a link told a wait of nothing whose peer
        /// is there answers no room. Turned red by a send that answers no room for a peer told gone.
        #[test]
        fn a_send_that_finds_no_room_once_its_peer_was_told_gone_is_answered_the_writer_gone() {
            for (gone, cause) in [
                (true, LinkDropCause::WriterGone),
                (false, LinkDropCause::NoRoom),
            ] {
                let link = shaped(if gone { WAIT_US } else { 0 });
                if gone {
                    link.peer_gone();
                }
                assert_eq!(
                    send_lent(&link, b"first", Some(0)),
                    LinkSendOutcome::Dropped(cause)
                );
                assert_eq!(*link.pipe().room_waits.borrow(), [0], "CONTROL");
                assert_eq!(send_lent(&link, b"close", None), LinkSendOutcome::Sent);
            }
        }

        /// A failure of the stream ends the link with the stream's own cause. Turned red by a write
        /// that reads a failure as a stream with no room.
        #[test]
        fn a_failed_write_ends_its_link_for_the_streams_cause() {
            let link = shaped(WAIT_US);
            link.pipe().write_fails.set(true);
            assert_eq!(
                send_lent(&link, b"first", None),
                LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
            );
            assert!(link.pipe().room_waits.borrow().is_empty(), "nothing waited");
            assert_eq!(received(&link), None);
            assert_eq!(link.lost(), Some(LostCause::OsError(BROKEN_NUMBER)));
        }

        /// A message that may be dropped is asked of the stream where the last frame found it full,
        /// for no wait, and is refused with no byte of it written; a frame whose sender waits is lent
        /// its room unasked, its write being where it waits. Once the stream has room the question is
        /// answered free, and not asked again. CONTROL: a link whose last frame went whole asks
        /// nothing. Turned red by a droppable frame lent on a full stream.
        #[test]
        fn a_droppable_frame_on_a_full_stream_is_refused_before_a_byte_of_it() {
            let lane = TxLane::of(Priority::DEFAULT);
            let no_wait = RoomWait::Drop { wait_us: 0 };
            let link = shaped(WAIT_US);
            let free = |link: &StreamFlow| {
                let (answer, lent) = link.room_for(true, lane, no_wait);
                assert_eq!(answer.room, LinkRoom::Free);
                link.tx_slot_abort(lent.expect("a record").grant.slot);
            };
            free(&link);
            assert!(link.pipe().room_waits.borrow().is_empty(), "CONTROL");
            link.pipe().room_after_wait.set(Some(4));
            assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
            let written = link.pipe().writes.borrow().concat();
            link.pipe().room_waits.borrow_mut().clear();
            let (answer, lent) = link.room_for(true, lane, no_wait);
            assert_eq!(answer.room, LinkRoom::Congested);
            assert!(lent.is_none());
            assert_eq!(*link.pipe().room_waits.borrow(), [0], "asked for no wait");
            assert_eq!(link.pipe().writes.borrow().concat(), written);
            let (answer, lent) = link.room_for(true, lane, RoomWait::Block { wait_us: WAIT_US });
            assert_eq!(answer.room, LinkRoom::Free);
            link.tx_slot_abort(lent.expect("a record").grant.slot);
            assert_eq!(link.pipe().room_waits.borrow().len(), 1, "unasked");
            link.pipe().takes.set(None);
            for _ in 0..2 {
                free(&link);
            }
            assert_eq!(*link.pipe().room_waits.borrow(), [0, 0], "asked once more");
        }

        /// A question of room waits no longer than a write would, and one that waited so long in vain
        /// spends the wait: the question and the frame behind it ask for none. CONTROL: a question
        /// made for a shorter wait spends nothing. Turned red by a question that waits its sender's whole
        /// wait, or by one whose wait the write behind it makes again.
        #[test]
        fn a_question_that_waited_the_whole_wait_spends_it() {
            let lane = TxLane::of(Priority::DEFAULT);
            let link = shaped(WAIT_US);
            let ask = |wait| link.room_for(false, lane, wait).0.room;
            link.pipe().room_after_wait.set(Some(64));
            assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
            link.pipe().room_waits.borrow_mut().clear();
            link.pipe().takes.set(Some(0));
            let shorter = RoomWait::Drop { wait_us: 1_000 };
            let longer = RoomWait::Block {
                wait_us: 2 * WAIT_US,
            };
            for wait in [shorter, longer, longer] {
                assert_eq!(ask(wait), LinkRoom::Congested);
            }
            assert_eq!(
                send_lent(&link, b"late", Some(0)),
                LinkSendOutcome::Dropped(LinkDropCause::NoRoom)
            );
            assert_eq!(*link.pipe().room_waits.borrow(), [1_000, WAIT_US, 0, 0]);
        }

        /// A stream whose write waits is asked for its room before each write, and written once it
        /// says it has it. Where its channel may have begun a frame it counts no byte of, as a secure
        /// one's, a frame it finds no room for is kept whole and handed over again, and its link
        /// stands. Turned red by a write made without asking, or by a record let go that its channel
        /// may have begun.
        #[test]
        fn a_stream_whose_write_waits_is_asked_before_it_is_written() {
            let link = link();
            assert_eq!(send_lent(&link, b"first", None), LinkSendOutcome::Sent);
            assert_eq!(link.pipe().room_waits.borrow().len(), 1);
            assert_eq!(link.pipe().waited_writes.get(), 1);
            link.pipe().full.set(true);
            let begun = cfg!(feature = "secure-stream");
            assert_eq!(
                send_lent(&link, b"late", None),
                match begun {
                    true => LinkSendOutcome::Sent,
                    false => LinkSendOutcome::Dropped(LinkDropCause::NoRoom),
                },
                "no room within the wait"
            );
            assert!(!link.unwritable(), "the link stands");
            assert_eq!(link.pipe().waited_writes.get(), 1, "nothing written");
            assert_eq!(ring_is_free(&link), !begun);
            link.pipe().full.set(false);
            let block = RoomWait::Block { wait_us: WAIT_US };
            let (answer, _) = link.room_for(false, TxLane::of(Priority::DEFAULT), block);
            assert_eq!(answer.room, LinkRoom::Free);
            let kept = if begun { batch(b"late") } else { Vec::new() };
            assert_eq!(
                link.pipe().writes.borrow().concat(),
                [batch(b"first"), kept].concat()
            );
        }

        /// What is published behind a frame the session still writes leaves with that frame, in the
        /// same call, each whole: a frame behind a reservation, then the link's Close. CONTROL:
        /// nothing is written while the reservation leads. Turned red by a send that leaves what
        /// stands behind its frame unwritten (`settle` skipped).
        #[test]
        fn what_stands_behind_a_frame_leaves_in_the_call_that_sends_it() {
            let link = shaped(WAIT_US);
            let kept = lend(&link, b"kept");
            let close = [wz_session_core::wire_const::T_MID_CLOSE | 0x20, 0x07];
            assert_eq!(link.tx_last(&close), LinkSendOutcome::Sent, "published");
            assert!(link.pipe().writes.borrow().is_empty(), "CONTROL");
            link.pipe().takes.set(Some(3));
            link.pipe().room_after_wait.set(Some(64));
            assert_eq!(
                link.tx_slot_send(
                    kept.slot,
                    kept.headroom,
                    4,
                    Reliability::Reliable,
                    Priority::DEFAULT
                ),
                LinkSendOutcome::Sent
            );
            assert_eq!(
                link.pipe().writes.borrow().concat(),
                [batch(b"kept"), batch(&close)].concat()
            );
            assert!(ring_is_free(&link));
        }

        /// A link whose stream takes nothing stops no other, nor its own reads: while its send waits,
        /// it hears its peer, and the other link of the session's tables hears its own and sends,
        /// whole. Turned red by links that share a ring, or by a wait that holds what another link's
        /// send or any link's read steps under.
        #[test]
        fn a_send_that_waits_stops_no_other_link_and_no_read() {
            let (_tables, links) = table_links(2);
            let mut links = links.into_iter().map(std::rc::Rc::new);
            let stalled = links.next().expect("two links");
            let other = links.next().expect("two links");
            let (own, beside) = (stalled.clone(), other.clone());
            let ran = std::rc::Rc::new(Cell::new(false));
            let runs = ran.clone();
            *stalled.pipe().beside_wait.borrow_mut() = Some(std::boxed::Box::new(move || {
                queue(&own, &batch(b"own"));
                assert_eq!(received(&own), Some(b"own".to_vec()));
                queue(&beside, &batch(b"in"));
                assert_eq!(received(&beside), Some(b"in".to_vec()));
                assert_eq!(send_lent(&beside, b"out", None), LinkSendOutcome::Sent);
                own.pipe().takes.set(None);
                runs.set(true);
            }));
            assert_eq!(
                send_lent(&stalled, b"slow!", Some(3)),
                LinkSendOutcome::Sent
            );
            assert!(ran.get(), "CONTROL: the send waited");
            assert_eq!(stalled.pipe().writes.borrow().concat(), batch(b"slow!"));
            assert_eq!(*other.pipe().writes.borrow(), [batch(b"out")]);
        }
    }

    /// What a send that waits for its links' room reads of them ahead (`super::super::ahead`), in a
    /// build whose links keep what their streams had no room for.
    #[cfg(feature = "keeps-rest")]
    mod read_ahead {
        use super::*;
        use crate::session_drive::{KeptInput, ReadBy};

        /// The peer's leaving as the link's input tells it: its Close behind a batch of data, or the
        /// end of its stream.
        fn leaves(link: &StreamFlow, ends: bool) {
            if ends {
                link.pipe().ends.set(true);
            } else {
                let close = batch(&[wz_session_core::wire_const::T_MID_CLOSE, 0]);
                queue(link, &[batch(b"data"), close].concat());
            }
        }

        /// A link its peer left so hands over what came before the leaving, and is then gone for its
        /// peer.
        fn ends_for_its_peer(link: &StreamFlow, ends: bool) {
            if !ends {
                assert_eq!(received(link).as_deref(), Some(&b"data"[..]));
                assert!(received(link).is_some(), "the Close itself");
            }
            assert_eq!(received(link), None);
            assert_eq!(link.lost(), Some(LostCause::PeerClosed), "ends {ends}");
        }

        /// A link read ahead is read until its buffer is full, its input worth a wait until then and
        /// no longer, and hands over each batch whole and in order after. Turned red by a wait for
        /// the input of a link that has no room for it, which ends at once and for ever, or by a read
        /// that writes over what the link holds.
        #[test]
        fn a_link_read_ahead_is_waited_on_for_input_until_its_buffer_is_full() {
            // Led by a byte that is no Close's header.
            let numbered = |one: u8| [wz_session_core::wire_const::T_MID_FRAME, one];
            let link = trying();
            let mut sent = 0u8;
            while link.read_ahead(ReadBy::Sender) == Some(true) {
                assert!(link.pipe().pieces.borrow().is_empty(), "all of it read");
                assert!(sent < u8::MAX, "the buffer fills");
                queue(&link, &batch(&numbered(sent)));
                sent += 1;
            }
            assert!(sent > 1, "CONTROL: the buffer holds a batch and more");
            assert_eq!(link.read_ahead(ReadBy::Sender), Some(false), "full yet");
            for one in 0..sent {
                assert_eq!(
                    received(&link).as_deref(),
                    Some(&numbered(one)[..]),
                    "batch {one} of {sent}"
                );
            }
            assert_eq!(link.read_ahead(ReadBy::Sender), Some(true), "room again");
        }

        /// A link whose full buffer is moved up to read it ahead hands over each batch it still holds,
        /// whole and in order, where that read finds the stream's end or a failure. The CONTROL is that
        /// the read ended the link. Turned red by a move whose new place is told only once a read
        /// brought more (`StreamFlow::look_ahead`).
        #[test]
        fn a_link_read_ahead_as_its_stream_ends_hands_over_what_it_moved_up() {
            let numbered = |one: u8| [wz_session_core::wire_const::T_MID_FRAME, one];
            for fails in [false, true] {
                let link = trying();
                // To the buffer's last byte, so a move is all that makes room.
                let whole = link.rx.len() / batch(&numbered(0)).len();
                let sent = u8::try_from(whole).expect("a batch's number is a byte");
                for one in 0..sent {
                    queue(&link, &batch(&numbered(one)));
                }
                let left = link.rx.len() - whole * batch(&numbered(0)).len();
                queue(&link, &batch(&[0; 8])[..left]);
                while link.read_ahead(ReadBy::Sender) == Some(true) {}
                assert_eq!(link.rx.held.get(), link.rx.len(), "CONTROL: it is full");
                assert_eq!(received(&link).as_deref(), Some(&numbered(0)[..]));
                match fails {
                    true => link.pipe().fails.set(true),
                    false => link.pipe().ends.set(true),
                }
                assert_eq!(link.read_ahead(ReadBy::Sender), None, "fails {fails}");
                for one in 1..sent {
                    assert_eq!(
                        received(&link).as_deref(),
                        Some(&numbered(one)[..]),
                        "batch {one} of {sent}, fails {fails}"
                    );
                }
            }
        }

        /// A link read ahead tells that its peer left, by its Close or the end of its stream, and is
        /// asked no more; what came before is handed over first. Turned red by a leaving read as input.
        #[test]
        fn a_link_read_ahead_tells_that_its_peer_left() {
            for ends in [false, true] {
                let link = trying();
                leaves(&link, ends);
                assert_eq!(link.read_ahead(ReadBy::Sender), None, "ends {ends}");
                assert_eq!(
                    link.read_ahead(ReadBy::Sender),
                    None,
                    "ends {ends}: it stays so"
                );
                assert!(link.unwritable(), "nothing more is written");
                ends_for_its_peer(&link, ends);
            }
        }

        /// A link read ahead while the session holds a unit of it reads on behind that unit until its
        /// buffer is full: the unit stays as it was handed, and what came behind it is handed over
        /// after it, whole and in order. Turned red by a link that reads nothing while a unit of it is
        /// handed out, by a read that moves or writes over that unit, or by one lost behind it.
        #[test]
        fn a_link_read_ahead_behind_a_unit_it_handed_out_keeps_both() {
            let numbered = |one: u8| [wz_session_core::wire_const::T_MID_FRAME, one];
            let link = trying();
            queue(&link, &[batch(b"lent"), batch(&numbered(0))].concat());
            let unit = link.next_unit().expect("CONTROL: a unit is handed out");
            let mut sent = 1u8;
            while link.read_ahead(ReadBy::Reader(&KeptInput::of(0))) == Some(true) {
                assert!(link.pipe().pieces.borrow().is_empty(), "all of it read");
                assert!(sent < u8::MAX, "the buffer fills");
                queue(&link, &batch(&numbered(sent)));
                sent += 1;
            }
            assert!(sent > 2, "CONTROL: some came behind the unit");
            // SAFETY: the link is told below that the session is done with the unit.
            assert_eq!(unsafe { unit.bytes() }, b"lent");
            assert!(link.unit_over(unit, AfterUnit::Passed), "it holds more");
            for one in 0..sent {
                assert_eq!(
                    received(&link).as_deref(),
                    Some(&numbered(one)[..]),
                    "batch {one} of {sent}"
                );
            }
        }

        /// A link whose peer left behind the unit the session holds tells it at once, and hands over
        /// what came before the leaving once the session is done with the unit. Turned red by a look
        /// that takes the unit handed out for the first of those behind it, or none of them.
        #[test]
        fn a_link_read_ahead_behind_a_unit_tells_that_its_peer_left() {
            for ends in [false, true] {
                let link = trying();
                queue(&link, &batch(b"lent"));
                let unit = link.next_unit().expect("CONTROL: a unit is handed out");
                assert_eq!(
                    link.read_ahead(ReadBy::Reader(&KeptInput::of(0))),
                    Some(true),
                    "CONTROL: it stands"
                );
                leaves(&link, ends);
                let ahead = link.read_ahead(ReadBy::Reader(&KeptInput::of(0)));
                assert_eq!(ahead, None, "ends {ends}");
                link.unit_over(unit, AfterUnit::Passed);
                ends_for_its_peer(&link, ends);
            }
        }

        /// A link whose buffer is full, a unit of it handed out, is read on into the store: until the
        /// store is full where it is small, its input worth a wait no longer, and all of it where it is
        /// not. What the store took is taken back a part at a time, and each batch is handed over whole
        /// and in the order its peer sent it, one it sent after the last read among them last. The
        /// CONTROLS are that the store took some, and that the small one left some in the stream.
        /// Turned red by a link that reads its stream while the store keeps input of it, or by a part
        /// taken back in front of what the buffer holds.
        #[cfg(feature = "keeps-rest")]
        #[test]
        fn a_link_read_on_into_a_store_hands_over_all_of_it_in_order() {
            const SENT: u8 = 60;
            let numbered = |one: u8| [wz_session_core::wire_const::T_MID_FRAME, one];
            for (most, whole) in [(1 << 12, true), (32, false)] {
                let (link, store) = (trying(), KeptInput::of(most));
                let by = ReadBy::Reader(&store);
                queue(&link, &batch(b"lent"));
                let unit = link.next_unit().expect("CONTROL: a unit is handed out");
                let mut looks = Vec::new();
                for one in 0..SENT {
                    queue(&link, &batch(&numbered(one)));
                    looks.push(link.read_ahead(by));
                }
                assert!(store.units() != 0, "CONTROL: past the buffer");
                assert_eq!(link.pipe().pieces.borrow().is_empty(), whole, "CONTROL");
                assert_eq!(looks.iter().all(|look| *look == Some(true)), whole);
                assert_eq!(looks.last(), Some(&Some(whole)));
                assert_eq!(link.read_ahead(by), Some(whole));
                assert_eq!(link.read_ahead(ReadBy::Sender), Some(false), "not a send's");
                assert!(!link.take_back(&store), "the session holds a unit");
                link.unit_over(unit, AfterUnit::Passed);
                queue(&link, &batch(&numbered(SENT)));
                for one in 0..=SENT {
                    assert!(link.take_back(&store), "batch {one}, {most} bytes");
                    assert_eq!(
                        received(&link).as_deref(),
                        Some(&numbered(one)[..]),
                        "batch {one}, {most} bytes"
                    );
                }
                assert_eq!(received(&link), None);
                assert!(!link.gone());
            }
        }

        /// A link whose peer ends its stream behind what the store took hands all of that over and is
        /// then gone for its peer. Turned red by an end told as the read into the store finds it.
        #[cfg(feature = "keeps-rest")]
        #[test]
        fn a_link_read_on_into_a_store_ends_behind_what_the_store_took() {
            const SENT: u8 = 30;
            let (link, store) = (trying(), KeptInput::of(1 << 12));
            queue(&link, &batch(b"lent"));
            let unit = link.next_unit().expect("CONTROL: a unit is handed out");
            for _ in 0..SENT {
                queue(&link, &batch(b"data"));
            }
            link.pipe().ends.set(true);
            assert_eq!(link.read_ahead(ReadBy::Reader(&store)), None);
            assert!(store.units() != 0, "CONTROL: past the buffer");
            link.unit_over(unit, AfterUnit::Passed);
            for one in 0..SENT {
                assert!(link.take_back(&store));
                assert_eq!(
                    received(&link).as_deref(),
                    Some(&b"data"[..]),
                    "batch {one}"
                );
            }
            assert_eq!(received(&link), None);
            assert_eq!(link.lost(), Some(LostCause::PeerClosed));
        }

        /// A receive reads none of the socket while the store keeps input, as a walk that goes on past
        /// the callback which waited does: the batches of the buffer are handed over, then none, though
        /// the socket holds more or its peer ended the stream, and the link is told neither lost nor
        /// holding input. What was kept comes once it is taken back, and what the socket holds behind it.
        /// The CONTROL is that a batch of the socket's lies there meanwhile. Turned red by a receive that
        /// reads past what the store keeps, or one that ends the link for the failure found behind it.
        #[cfg(feature = "keeps-rest")]
        #[test]
        fn a_receive_reads_no_socket_before_what_a_store_keeps() {
            const SENT: u8 = 60;
            let numbered = |one: u8| [wz_session_core::wire_const::T_MID_FRAME, one];
            for ends in [false, true] {
                let (link, store) = (trying(), KeptInput::of(32));
                queue(&link, &batch(b"lent"));
                let unit = link.next_unit().expect("CONTROL: a unit is handed out");
                for one in 0..SENT {
                    queue(&link, &batch(&numbered(one)));
                }
                link.pipe().ends.set(ends);
                let store_took = link.read_ahead(ReadBy::Reader(&store));
                assert_eq!(store_took, Some(false), "CONTROL: the store is full");
                assert!(!link.pipe().pieces.borrow().is_empty(), "CONTROL");
                link.unit_over(unit, AfterUnit::Passed);
                let mut next = 0;
                while let Some(got) = received(&link) {
                    assert_eq!(got, numbered(next), "ends {ends}");
                    next += 1;
                }
                assert!(next < SENT, "none of the socket's");
                assert!(!link.gone() && !link.holds_input(), "ends {ends}");
                while next < SENT {
                    assert!(link.take_back(&store));
                    assert_eq!(received(&link).as_deref(), Some(&numbered(next)[..]));
                    next += 1;
                }
                assert!(link.take_back(&store));
                assert_eq!(received(&link), None);
                assert_eq!(link.gone(), ends, "behind all of it");
            }
        }

        /// The wait a session of one link makes in the link.
        #[cfg(wz_waits_in_call)]
        const WAIT: RoomWait = RoomWait::Block { wait_us: 40_000 };

        /// A link whose ring is full of what its stream takes nothing of.
        #[cfg(wz_waits_in_call)]
        fn full() -> std::rc::Rc<StreamFlow> {
            let link = trying();
            let (lane, at_once) = (TxLane::of(Priority::DEFAULT), RoomWait::Drop { wait_us: 0 });
            for _ in 0..64 {
                if link.room_for(false, lane, at_once).0.room != LinkRoom::Free {
                    break;
                }
                assert_eq!(send_lent(&link, b"held", Some(0)), LinkSendOutcome::Sent);
            }
            assert!(link.pipe().room_waits.borrow().is_empty(), "none waited");
            std::rc::Rc::new(link)
        }

        /// A send that waits in its link for room ends as the link's peer leaves, and the link says
        /// so once: the send is one its link failed. CONTROL: one wait was made, of the whole time.
        /// Turned red by a wait for room alone, or by a link that says nothing of the wait it ended
        /// in, whose send is then answered as one made after the end.
        #[cfg(wz_waits_in_call)]
        #[test]
        fn a_send_that_waits_in_its_link_ends_as_the_peer_leaves_and_the_link_says_so() {
            for ends in [false, true] {
                let link = full();
                let left = std::rc::Rc::clone(&link);
                *link.pipe().beside_wait.borrow_mut() =
                    Some(std::boxed::Box::new(move || leaves(&left, ends)));
                let (_, lent) = link.room_for(true, TxLane::of(Priority::DEFAULT), WAIT);
                assert!(lent.is_none(), "ends {ends}: nothing is lent");
                assert_eq!(*link.pipe().room_waits.borrow(), [40_000], "CONTROL");
                assert!(link.unwritable(), "ends {ends}");
                assert!(link.ended_a_wait(), "ends {ends}");
                assert!(!link.ended_a_wait(), "ends {ends}: said once");
                ends_for_its_peer(&link, ends);
            }
        }

        /// A send that waits in its link waits on past input that is no leaving, out to its bound, and
        /// the link hands that input over after and says nothing of a wait. So does a link that ended
        /// with no send in it. Turned red by a wait that ends on input, or by a link that says of
        /// every wait that it ended in it.
        #[cfg(wz_waits_in_call)]
        #[test]
        fn a_send_that_waits_in_its_link_waits_on_past_what_the_peer_sends() {
            let link = full();
            let read = std::rc::Rc::clone(&link);
            *link.pipe().beside_wait.borrow_mut() =
                Some(std::boxed::Box::new(move || queue(&read, &batch(b"data"))));
            let (answer, lent) = link.room_for(true, TxLane::of(Priority::DEFAULT), WAIT);
            assert_eq!(answer.room, LinkRoom::Congested);
            assert_eq!(answer.waited_us, 40_000);
            assert!(lent.is_none());
            assert_eq!(*link.pipe().room_waits.borrow(), [40_000, 40_000]);
            assert!(!link.ended_a_wait(), "the link stands");
            assert_eq!(received(&link).as_deref(), Some(&b"data"[..]));

            let link = full();
            leaves(&link, true);
            assert_eq!(link.read_ahead(ReadBy::Sender), None);
            assert!(!link.ended_a_wait(), "no send waited");
        }
    }

    /// Each link of a session's tables writes from a ring of its own: a link whose stream takes a
    /// frame only in part keeps its rest in its own ring and writes nothing more until the stream
    /// has room, and the other link sends meanwhile, each frame written whole. Turned red by links
    /// that share a ring (`LinkTables::claim`), whose other link finds the slow one's rest in
    /// front of its frames.
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_slow_stream_fills_its_own_ring_and_the_other_links_go_on() {
        let (tables, links) = table_links(2);
        assert_eq!(tables.in_use(), 2);
        assert_eq!(
            send_lent(&links[0], b"slow!", Some(3)),
            LinkSendOutcome::Sent
        );
        assert!(links[0].owes(), "the rest is owed");
        for round in 0..3u8 {
            assert_eq!(
                send_lent(&links[1], &[b'a' + round; 4], None),
                LinkSendOutcome::Sent
            );
        }
        assert_eq!(
            links[1].pipe().writes.borrow().concat(),
            [batch(b"aaaa"), batch(b"bbbb"), batch(b"cccc")].concat(),
            "every frame, whole"
        );
        assert!(links[0].owes(), "the slow stream still owes");
        links[0].pipe().takes.set(None);
        links[0].service();
        assert!(!links[0].owes());
        assert_eq!(links[0].pipe().writes.borrow().concat(), batch(b"slow!"));
    }

    /// A link that has ended refuses a frame of either kind as gone, writes nothing, and lets go
    /// of the frame a lent one lay in. Turned red by a send on an ended link that keeps the frame
    /// (the abort skipped before the refusal) or that writes.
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

    /// A stream that fails a write while the link owes it the rest of a frame ends what the link
    /// writes with the failure kept, and what the ring held is dropped; the link is lost for that
    /// failure once its receive meets the stream's end, the failure and not the end being its
    /// cause. Turned red by a failed write that leaves
    /// the owed frame in the ring (`TxRegion::discard` not reached from `fail`), or a link lost
    /// for the end its receive met rather than the failure first reported.
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_failed_write_ends_the_link_and_drops_what_it_owed() {
        let link = trying();
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        link.pipe().write_fails.set(true);
        link.service();
        assert_eq!(
            link.lost(),
            None,
            "the receive has not met the stream's end"
        );
        assert_eq!(
            link.send_blocking(b"late", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::WriterGone),
            "nothing more is written"
        );
        link.pipe().ends.set(true);
        assert_eq!(received(&link), None);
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
        assert!(ring_is_free(&link), "the owed frame's bytes are free");
    }

    /// A link no established session shaped, whose close therefore has no wait for the stream,
    /// closed while it owes the stream the rest of a frame tries it once more without waiting,
    /// writes as much as the stream takes then, and gives back the frame's slot whatever the
    /// stream did not take. Turned red by a close that waits for the stream with no wait told it,
    /// or keeps the slot.
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_link_closed_while_it_owes_writes_what_the_stream_takes_and_gives_back_the_rest() {
        let link = trying();
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        link.pipe().takes.set(Some(2));
        link.close(wz_session_core::link::CloseWait::Room);
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            batch(b"first")[..5].to_vec()
        );
        assert_eq!(link.pipe().waited_writes.get(), 0, "nothing waited");
        assert!(
            link.pipe().room_waits.borrow().is_empty(),
            "no wait for the stream's room"
        );
        assert!(link.pipe().shut.get());
        assert_eq!(link.lost(), Some(LostCause::ClosedHere));
        assert!(!link.owes());
        let one = link.tx_lend(16, Priority::DEFAULT).expect("a slot is back");
        let two = link.tx_lend(16, Priority::DEFAULT).expect("and the other");
        link.tx_slot_abort(one.grant.slot);
        link.tx_slot_abort(two.grant.slot);
    }

    /// A link that owes says once of each write that its stream took bytes of what is owed, however
    /// few, and says none of a write the stream took none of. Turned red by a write that keeps no
    /// note of what was taken (`TxHold::note_took`), a let-go that drops the note, or an answer
    /// that stands past its ask (`TxHalf::take_took`).
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_link_that_owes_says_once_that_its_stream_took_bytes() {
        let link = trying();
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        let _ = link.took_owed();
        for (takes, took) in [(0, false), (1, true), (0, false)] {
            link.pipe().takes.set(Some(takes));
            link.service();
            assert!(link.owes(), "CONTROL: a rest is owed");
            assert_eq!(link.took_owed(), took, "{takes} taken");
            assert!(!link.took_owed(), "said once");
        }
    }

    /// A link says how long its stream took nothing of what it is owed, from the first look that found
    /// it so: naught once a byte is taken, and while nothing is owed, and beside the other asker of
    /// what was taken, whose question leaves it its answer. Turned red by a look that keeps its start
    /// past a byte taken, that starts while nothing is owed, or that shares the mark
    /// (`TxHalf::take_took`).
    #[cfg(feature = "reader-never-waits")]
    #[test]
    fn a_link_says_how_long_its_stream_took_nothing_of_what_it_is_owed() {
        let link = trying();
        assert_eq!(link.takes_nothing_ms(500), 0, "nothing owed");
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        assert!(link.owes(), "CONTROL: a rest is owed");
        link.pipe().takes.set(Some(0));
        assert_eq!(link.takes_nothing_ms(1_000), 0, "the first look");
        link.service();
        assert_eq!(link.takes_nothing_ms(1_700), 700);
        link.pipe().takes.set(Some(1));
        link.service();
        assert!(link.took_owed(), "CONTROL: a byte was taken");
        link.pipe().takes.set(Some(0));
        assert_eq!(link.takes_nothing_ms(2_000), 0, "a byte taken since");
        assert_eq!(link.takes_nothing_ms(2_100), 0, "the first look after it");
        assert_eq!(link.takes_nothing_ms(2_350), 250);
        link.pipe().takes.set(None);
        link.service();
        assert!(!link.owes(), "CONTROL: the rest is written");
        assert_eq!(link.takes_nothing_ms(3_000), 0);
        assert_eq!(link.takes_nothing_ms(9_000), 0, "nothing owed");
    }

    /// A frame the session hands over as bytes is copied into the ring and sent from there: while
    /// the ring is full (the rest of a frame the stream took in part, and a frame the session holds
    /// lent) it is refused as a frame the link has no room for, nothing of it written, and the link
    /// goes on. Once the stream takes what is owed, the bytes that frees are lent to the next frame
    /// of bytes, which waits behind the frame the session still holds lent and is written once
    /// that one is let go. Turned red by a frame of bytes kept anywhere but the ring, written ahead
    /// of a frame lent before it, or refused in a way that ends the link.
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_frame_handed_as_bytes_is_sent_from_the_ring_or_refused_when_it_is_full() {
        let link = trying();
        let owed = [b'o'; 30];
        let first = link
            .tx_lend(30, Priority::DEFAULT)
            .expect("a frame of the longest");
        // SAFETY: the frame was just lent to this test, 32 bytes long, and its 30 bytes past the
        // headroom are inside it.
        unsafe {
            core::ptr::copy_nonoverlapping(owed.as_ptr(), first.base.add(first.grant.headroom), 30)
        };
        link.pipe().takes.set(Some(3));
        assert_eq!(
            link.tx_slot_send(
                first.grant.slot,
                first.grant.headroom,
                30,
                Reliability::Reliable,
                Priority::DEFAULT
            ),
            LinkSendOutcome::Sent
        );
        let held = link
            .tx_lend(30, Priority::DEFAULT)
            .expect("the session holds the ring's other half");
        assert_eq!(
            link.send_blocking(b"next", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot),
            "nowhere to copy it"
        );
        assert_eq!(link.lost(), None);
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            batch(&owed)[..3].to_vec()
        );
        link.pipe().takes.set(None);
        assert_eq!(
            link.send_blocking(b"next", Reliability::Reliable),
            LinkSendOutcome::Sent,
            "the rest owed is written first, and its bytes lent"
        );
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            batch(&owed),
            "the frame of bytes waits behind the frame the session holds lent"
        );
        link.tx_slot_abort(held.grant.slot);
        link.service();
        assert!(!link.owes());
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            [batch(&owed), batch(b"next")].concat()
        );
        assert!(ring_is_free(&link));
    }

    /// A frame of another conduit never cuts into one the stream took in part: offered while the
    /// rest is owed, it is published behind the rest, and each step writes as much of the rest as
    /// the stream takes and nothing of it; once the rest is written it follows, behind the whole
    /// frame. Turned red by a link that writes a frame behind an unpaid rest, which puts the
    /// second frame's bytes inside the first on the wire.
    #[cfg(feature = "keeps-rest")]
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
                Priority::Data,
                Carried::NONE,
            ),
            Some(LinkSendOutcome::Sent),
            "begun, its rest the link's"
        );
        let urgent = lend(&link, b"urgent");
        assert_eq!(
            link.tx_offer(
                urgent.slot,
                urgent.headroom,
                6,
                Reliability::Reliable,
                Priority::RealTime,
                Carried::NONE,
            ),
            Some(LinkSendOutcome::Sent),
            "published behind the rest"
        );
        assert_eq!(link.pipe().writes.borrow().concat(), first[..4].to_vec());
        link.pipe().takes.set(Some(3));
        link.service();
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            first[..7].to_vec(),
            "a step writes more of the rest, and nothing of the other frame"
        );
        link.pipe().takes.set(None);
        link.service();
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            [first, batch(b"urgent")].concat(),
            "the whole first frame, then the other conduit's"
        );
        assert!(!link.owes());
    }

    /// Frames handed over behind one the stream took in part, a handshake's message among them,
    /// are each published behind it and sent at once, none waiting for the stream: the link has no
    /// wait of its own, and the frames leave once the stream takes the rest, in the order they were
    /// lent. Turned red by a send that waits for the stream (a lease of the stream's waits), or by
    /// a frame lost or begun ahead of one published before it.
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn frames_behind_one_taken_in_part_are_published_without_a_wait() {
        let link = trying();
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        let hs = lend(&link, b"hs");
        assert_eq!(
            link.tx_slot_send(
                hs.slot,
                hs.headroom,
                2,
                Reliability::Reliable,
                Priority::Control
            ),
            LinkSendOutcome::Sent,
            "published behind the owed one"
        );
        assert_eq!(send_lent(&link, b"third", Some(0)), LinkSendOutcome::Sent);
        assert_eq!(link.lost(), None, "the link stands");
        assert!(
            link.pipe().room_waits.borrow().is_empty(),
            "nothing waited for the stream"
        );
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            batch(b"first")[..3].to_vec(),
            "nothing of them written yet"
        );
        link.pipe().takes.set(None);
        link.service();
        assert!(!link.owes());
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            [batch(b"first"), batch(b"hs"), batch(b"third")].concat(),
            "the whole owed frame, then the others in the order they were lent"
        );
        assert!(ring_is_free(&link));
    }

    /// A KeepAlive behind a frame published before it is answered sent and let go: that frame
    /// speaks the line once written. A KeepAlive that leads is written as any frame. Turned red by
    /// a KeepAlive written behind another frame, or one lost while it leads.
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_keep_alive_behind_another_frame_is_answered_sent_and_not_written() {
        let link = trying();
        let keep = wz_session_core::wire_const::T_MID_KEEP_ALIVE;
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        assert_eq!(
            send_lent(&link, &[keep], Some(0)),
            LinkSendOutcome::Sent,
            "the owed frame speaks for the KeepAlive"
        );
        assert_eq!(
            send_lent(&link, b"other", Some(0)),
            LinkSendOutcome::Sent,
            "CONTROL: a frame of another kind is published behind it"
        );
        link.pipe().takes.set(None);
        link.service();
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            [batch(b"first"), batch(b"other")].concat(),
            "the owed frame, then the frame behind it, and no KeepAlive"
        );
        assert_eq!(send_lent(&link, &[keep], None), LinkSendOutcome::Sent);
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            [batch(b"first"), batch(b"other"), batch(&[keep])].concat(),
            "a KeepAlive that leads is written"
        );
        assert!(ring_is_free(&link));
    }

    /// A Close is published behind every frame lent or published before it, so closing the link
    /// writes the owed frame, a frame a sender held lent meanwhile, and then the Close. A Close is
    /// two bytes. Turned red by a Close written ahead of a frame lent before it.
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_close_is_written_behind_every_frame_before_it() {
        let link = trying();
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        let kept = lend(&link, b"kept");
        let close = [wz_session_core::wire_const::T_MID_CLOSE | 0x20, 0x07];
        assert_eq!(link.tx_last(&close), LinkSendOutcome::Sent, "published");
        assert_eq!(
            link.tx_last(&[0; CLOSE_MOST + CloseQuestion::MAX_BYTES + 1]),
            LinkSendOutcome::Dropped(LinkDropCause::Oversize),
            "longer than a Close and what goes ahead of one"
        );
        assert_eq!(
            link.tx_slot_send(
                kept.slot,
                kept.headroom,
                4,
                Reliability::Reliable,
                Priority::DataHigh
            ),
            LinkSendOutcome::Sent
        );
        link.pipe().takes.set(None);
        link.close(wz_session_core::link::CloseWait::Room);
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            [batch(b"first"), batch(b"kept"), batch(&close)].concat(),
            "the owed frame, the one lent before the Close, then the Close"
        );

        let clear = trying();
        assert_eq!(clear.tx_last(&close), LinkSendOutcome::Sent);
        assert_eq!(clear.pipe().writes.borrow().concat(), batch(&close));
    }

    /// A Close as each link of the build writes it: bare, and behind the header of its batch on one
    /// that compresses.
    #[cfg(feature = "keeps-rest")]
    fn closes() -> Vec<Vec<u8>> {
        let close = [wz_session_core::wire_const::T_MID_CLOSE | 0x20, 0x07];
        Vec::from([
            close.to_vec(),
            #[cfg(feature = "transport-compression")]
            wz_session_core::compression::compress_batch(&close),
        ])
    }

    /// A Close sent while the stream holds part of a frame leaves behind it, whole, once the stream
    /// takes the rest within the close's wait, in a ring with room for it (`RING_RECORDS`) and in
    /// one of one record whose build tells each session's end (`close-tells-peers`). One record
    /// without it has no place for the Close, which is refused, and the stream ends behind the
    /// frame. CONTROL: the stream took the frame's first bytes alone before the close. Turned red
    /// by a link that keeps no Close its ring has no room for (`StreamFlow::tx_last`), or ends its
    /// stream with the Close still kept (`StreamFlow::write_kept_close`).
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_close_behind_a_frame_taken_in_part_is_written_once_the_frame_is() {
        let told =
            wz_session_core::tx_ring::RING_RECORDS > 1 || cfg!(feature = "close-tells-peers");
        for close in closes() {
            let link = trying();
            assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
            let sent = if told {
                LinkSendOutcome::Sent
            } else {
                LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot)
            };
            assert_eq!(link.tx_last(&close), sent);
            assert_eq!(
                link.pipe().writes.borrow().concat(),
                batch(b"first")[..3],
                "CONTROL: the frame's first bytes alone"
            );
            link.pipe().takes.set(None);
            link.close(wz_session_core::link::CloseWait::Room);
            let mut written = batch(b"first");
            if told {
                written.extend(batch(&close));
            }
            assert_eq!(
                link.pipe().writes.borrow().concat(),
                written,
                "the rest of the frame, then the Close where the link has a place for it"
            );
        }
    }

    /// A Close sent while every record of the ring holds a frame the stream has yet to take is kept
    /// by a build whose sessions tell their end (`close-tells-peers`), whatever the ring holds, and
    /// written behind them all once the stream takes them; a build without it refuses the Close, so
    /// its session says that the peer reads none. CONTROL: the ring lends no room for a Close, and
    /// a link that ended keeps none. Turned red by a ring of several records that refuses a Close
    /// the build tells.
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_close_a_full_ring_has_no_room_for_is_written_once_its_frames_are() {
        let told = cfg!(feature = "close-tells-peers");
        let refused = LinkSendOutcome::Dropped(LinkDropCause::NoTxSlot);
        let full = || {
            let link = trying();
            let mut written = Vec::new();
            link.pipe().takes.set(Some(0));
            while let Some(lent) = link.tx_lend(CLOSE_BYTES, Priority::DEFAULT) {
                link.tx_slot_abort(lent.grant.slot);
                assert_eq!(send_lent(&link, b"fr", Some(0)), LinkSendOutcome::Sent);
                written.extend(batch(b"fr"));
            }
            (link, written)
        };
        for close in closes() {
            let (link, mut written) = full();
            let sent = if told { LinkSendOutcome::Sent } else { refused };
            assert_eq!(link.tx_last(&close), sent);
            assert!(link.pipe().writes.borrow().concat().is_empty(), "CONTROL");
            link.pipe().takes.set(None);
            link.close(wz_session_core::link::CloseWait::Room);
            if told {
                written.extend(batch(&close));
            }
            assert_eq!(link.pipe().writes.borrow().concat(), written);

            let (ended, _) = full();
            ended.end(LostCause::ReliableGap);
            assert_ne!(ended.tx_last(&close), LinkSendOutcome::Sent, "CONTROL");
        }
    }

    /// What a session asks the peer of a link, its bytes, and what it is answered by.
    #[cfg(wz_close_asks)]
    fn question() -> (CloseQuestion, Vec<u8>, CloseAnswer) {
        let answer = CloseAnswer::of(&[0xa1; 16]).expect("a build that asks is answered");
        let question = CloseQuestion::of(answer, 0);
        let mut room = [0; CloseQuestion::MAX_BYTES];
        let bytes = question
            .write(&mut room)
            .expect("the room holds it")
            .to_vec();
        (question, bytes, answer)
    }

    /// [`trying`] of an established session: its close waits, and listens to its peer for a lease.
    #[cfg(wz_close_asks)]
    fn waiting() -> Trying {
        waiting_over(buffer())
    }

    /// [`waiting`], its receive buffer `rx`.
    #[cfg(wz_close_asks)]
    fn waiting_over(rx: RxRegion<Cell<bool>>) -> Trying {
        let link: Trying = StreamFlow::over(Pipe::<true>::default(), rx, slots())
            .expect("the place holds the socket's type");
        link.stream()
            .expect("a link of a stream")
            .keep_waits(&wz_session_core::link::TxPipeline::DEFAULT);
        link.set_lease(10_000);
        link
    }

    #[cfg(wz_close_asks)]
    const CLOSE: [u8; CLOSE_BYTES] = [wz_session_core::wire_const::T_MID_CLOSE | 0x20, 0x07];

    /// A link asked and told its end reads its peer until the peer answers, past what the peer sent
    /// before it, and ends then as at the peer's end of the stream, with the peer still sending. The
    /// CONTROLs are the turns before the answer, among them one that read the answer to another's
    /// question. Turned red by a reader's turn that hears no answer (`StreamFlow::read_answer`), or
    /// takes any for its own (`AnswerScan::reads`).
    #[cfg(wz_close_asks)]
    #[test]
    fn a_question_answered_ends_the_close() {
        let (question, asked, hears) = question();
        let answer = hears.bytes().to_vec();
        let hears = CloseAsks::Hears(&hears);
        let link = waiting();
        assert_eq!(link.tx_last(&asked), LinkSendOutcome::Sent);
        assert_eq!(link.tx_last(&CLOSE), LinkSendOutcome::Sent);
        assert_eq!(
            link.pipe().writes.borrow().concat(),
            [batch(&asked), batch(&CLOSE)].concat()
        );
        let reads = |turn| matches!(turn, CloseTurn::Reads { .. });
        let writes = CloseAsks::Writes(&question);
        assert!(reads(link.asking_turn(writes, 5)), "CONTROL");
        assert!(reads(link.asking_turn(hears, 5)), "CONTROL");
        let mut others = answer.clone();
        others[4] ^= 1;
        queue(
            &link,
            &batch(&[wz_session_core::wire_const::T_MID_KEEP_ALIVE]),
        );
        queue(&link, &batch(&others));
        assert!(reads(link.asking_turn(hears, 6)), "CONTROL");
        // In two reads, so a turn finds the first part alone.
        let (first, rest) = answer.split_at(4);
        queue(&link, &[&batch(&answer)[..2], first].concat());
        assert!(reads(link.asking_turn(hears, 7)), "CONTROL");
        queue(&link, &[rest, &batch(&others)].concat());
        assert_eq!(link.asking_turn(hears, 8), CloseTurn::Ended);
        assert_eq!(link.lost(), Some(LostCause::ClosedHere));
    }

    /// A close hears the answer whose first bytes the link holds as it begins, in the pool's one buffer,
    /// which a payload keeps: it lets go of the buffer and reads the rest in none. The CONTROLs are the
    /// turn that read the part, and the payload's bytes. Turned red by a close that reads its answer in a
    /// buffer of the pool alone, one that forgets the part (`StreamFlow::scan_held`), or one that keeps
    /// the buffer between two turns.
    #[cfg(all(wz_close_asks, feature = "session-unicast-accept"))]
    #[test]
    fn a_question_is_answered_beside_a_pool_with_no_buffer_free() {
        use wz_session_core::byte_cells::CountCell;
        let (question, asked, hears) = question();
        let answer = batch(&hears.bytes());
        let hears = CloseAsks::Hears(&hears);
        for cut in 0..answer.len() {
            let pool = pool(1);
            let link = waiting_over(RxRegion::pooled(pool));
            let (part, rest) = answer.split_at(cut);
            queue(&link, &[batch(b"first").as_slice(), part].concat());
            let (_, kept_at, head) = received_and_shared(&link, pool);
            assert_eq!(link.tx_last(&asked), LinkSendOutcome::Sent);
            assert_eq!(link.tx_last(&CLOSE), LinkSendOutcome::Sent);
            let reads = |turn| matches!(turn, CloseTurn::Reads { .. });
            let writes = CloseAsks::Writes(&question);
            assert!(reads(link.asking_turn(writes, 5)), "CONTROL");
            assert!(reads(link.asking_turn(hears, 5)), "CONTROL: cut at {cut}");
            assert_eq!(pool.in_use(), 1, "cut at {cut}: the payload's");
            // SAFETY: the head lies in the test's leaked arena, which outlives every holder.
            let head = unsafe { head.as_ref() };
            let holders = CountCell::get(&head.refs, core::sync::atomic::Ordering::Relaxed);
            assert_eq!(holders, 1, "cut at {cut}");
            queue(&link, rest);
            assert_eq!(link.asking_turn(hears, 6), CloseTurn::Ended, "cut at {cut}");
            assert_eq!(link.lost(), Some(LostCause::ClosedHere));
            // SAFETY: the share keeps the buffer the kept bytes lie in, in the leaked arena.
            let kept = unsafe { core::slice::from_raw_parts(kept_at, 5) };
            assert_eq!(kept, b"first", "CONTROL");
            head.refs.sub();
        }
    }

    /// A turn that says nothing of what the session asked is told that it needs it, and does nothing: the
    /// reader's, once the question went through the link, so the answer is there for the turn that says
    /// what it is. The writer's needs nothing of a question that left. The CONTROL is a link asked
    /// nothing, whose turns read the same bytes and name none. Turned red by a reader's turn that passes
    /// over what the peer sends once it was asked (`StreamFlow::close_turn_by`), or a link that forgets
    /// it was (`StreamFlow::tx_last`).
    #[cfg(wz_close_asks)]
    #[test]
    fn a_readers_turn_says_that_it_needs_what_was_asked() {
        let (_, asked, answer) = question();
        let reads = |turn| matches!(turn, CloseTurn::Reads { .. });
        for asks in [false, true] {
            let link = waiting();
            if asks {
                assert_eq!(link.tx_last(&asked), LinkSendOutcome::Sent);
            }
            assert_eq!(link.tx_last(&CLOSE), LinkSendOutcome::Sent);
            assert_eq!(link.read_out_turn(4), CloseTurn::Ended, "none under way");
            assert!(reads(link.close_turn(5)), "asked {asks}");
            queue(&link, &batch(&answer.bytes()));
            if !asks {
                assert!(reads(link.read_out_turn(6)), "CONTROL");
                assert!(link.pipe().pieces.borrow().is_empty(), "CONTROL: read");
                continue;
            }
            assert_eq!(link.read_out_turn(6), CloseTurn::Asks);
            let hears = CloseAsks::Hears(&answer);
            assert_eq!(link.asking_turn(hears, 6), CloseTurn::Ended, "heard");
        }
    }

    /// A peer that answers nothing ends the close with its end of the stream as one asked nothing does,
    /// behind bytes that are no unit of the session's too, which end nothing themselves. The CONTROL is
    /// the turn that reads them. Turned red by a link that ends on what its closer reads and is no unit
    /// (`StreamFlow::read_answer`), with the peer still to read what it was sent.
    #[cfg(wz_close_asks)]
    #[test]
    fn a_question_unanswered_ends_with_the_peers_stream() {
        let (question, asked, answer) = question();
        let hears = CloseAsks::Hears(&answer);
        for unreadable in [false, true] {
            let link = waiting();
            assert_eq!(link.tx_last(&asked), LinkSendOutcome::Sent);
            assert_eq!(link.tx_last(&CLOSE), LinkSendOutcome::Sent);
            let turn = link.asking_turn(CloseAsks::Writes(&question), 5);
            assert!(matches!(turn, CloseTurn::Reads { .. }), "CONTROL: {turn:?}");
            if unreadable {
                queue(&link, &[0xff; 8]);
                for now_us in [6, 7] {
                    let turn = link.asking_turn(hears, now_us);
                    assert!(matches!(turn, CloseTurn::Reads { .. }), "CONTROL: {turn:?}");
                }
            }
            link.pipe().ends.set(true);
            assert_eq!(link.asking_turn(hears, 8), CloseTurn::Ended);
            assert_eq!(link.lost(), Some(LostCause::ClosedHere), "{unreadable}");
        }
    }

    /// A question sent while every record of the ring holds a frame the stream has yet to take is kept
    /// with the Close, and the turns of the close write both, in that order, once the stream takes the
    /// frames; a turn of the reader between them writes neither, and reads the peer on. The CONTROL is
    /// the stream before, which took nothing. Turned red by a link that keeps no question
    /// (`StreamFlow::tx_last`), writes the Close ahead of it, lets the Close go while the question
    /// holds a ring of one record, or lets go of the question in a reader's turn, which has none to
    /// write (`StreamFlow::write_kept_close`).
    #[cfg(all(wz_close_asks, feature = "keeps-rest"))]
    #[test]
    fn a_question_a_full_ring_has_no_room_for_is_written_ahead_of_the_close() {
        let (question, asked, answer) = question();
        let forms = closes()
            .into_iter()
            .flat_map(|close| [(close.clone(), None), (close, Some(3))]);
        for (close, takes_question) in forms {
            let link = waiting();
            let mut written = Vec::new();
            link.pipe().takes.set(Some(0));
            while let Some(lent) = link.tx_lend(CLOSE_BYTES, Priority::DEFAULT) {
                link.tx_slot_abort(lent.grant.slot);
                assert_eq!(send_lent(&link, b"fr", Some(0)), LinkSendOutcome::Sent);
                written.extend(batch(b"fr"));
            }
            assert_eq!(link.tx_last(&asked), LinkSendOutcome::Sent);
            assert_eq!(link.tx_last(&close), LinkSendOutcome::Sent);
            // The close is under way: a reader's turn ahead of its first has nothing to read out.
            let begun = link.asking_turn(CloseAsks::Writes(&question), 4);
            assert!(
                matches!(begun, CloseTurn::Owes { .. }),
                "CONTROL: {begun:?}"
            );
            assert!(link.pipe().writes.borrow().concat().is_empty(), "CONTROL");
            // The stream takes the frames and, in one form, a part of the question behind them.
            let takes = takes_question.map(|part| written.len() + part);
            link.pipe().takes.set(takes);
            // Neither half has said what it asked: each is told so, and nothing leaves.
            assert_eq!(link.close_turn(5), CloseTurn::Asks);
            assert_eq!(link.read_out_turn(5), CloseTurn::Asks);
            assert!(link.pipe().writes.borrow().concat().is_empty(), "nothing");
            let heard = link.asking_turn(CloseAsks::Hears(&answer), 5);
            assert!(matches!(heard, CloseTurn::Owes { .. }), "{heard:?}");
            assert_eq!(link.pipe().writes.borrow().concat(), written, "the frames");
            let _ = link.asking_turn(CloseAsks::Writes(&question), 5);
            link.pipe().takes.set(None);
            for now_us in 6..9 {
                let _ = link.asking_turn(CloseAsks::Writes(&question), now_us);
            }
            written.extend([batch(&asked), batch(&close)].concat());
            assert_eq!(link.pipe().writes.borrow().concat(), written);
        }
    }

    /// A link that ends itself, with no session to say what it asked, waits for none to: it writes the
    /// frames before the question it kept and the Close behind it, and no question. The CONTROL is the
    /// turn that names it. Turned red by an end of the link's own that takes a session's turn
    /// (`StreamFlow::close`).
    #[cfg(all(wz_close_asks, feature = "keeps-rest"))]
    #[test]
    fn a_link_that_ends_itself_waits_for_no_question() {
        let (_, asked, _) = question();
        let link = waiting();
        let mut written = Vec::new();
        link.pipe().takes.set(Some(0));
        while let Some(lent) = link.tx_lend(CLOSE_BYTES, Priority::DEFAULT) {
            link.tx_slot_abort(lent.grant.slot);
            assert_eq!(send_lent(&link, b"fr", Some(0)), LinkSendOutcome::Sent);
            written.extend(batch(b"fr"));
        }
        assert_eq!(link.tx_last(&asked), LinkSendOutcome::Sent);
        assert_eq!(link.tx_last(&CLOSE), LinkSendOutcome::Sent);
        assert_eq!(link.close_turn(5), CloseTurn::Asks, "CONTROL");
        link.pipe().takes.set(None);
        link.close(wz_session_core::link::CloseWait::Room);
        written.extend(batch(&CLOSE));
        assert_eq!(link.pipe().writes.borrow().concat(), written);
    }

    /// A link whose close waits for nothing of its peer, its stream resetting nothing, writes no
    /// question: its peer is told the Close alone. The CONTROL is the Close. Turned red by a question
    /// written whatever the stream (`StreamFlow::close_waits_for_peer`).
    #[cfg(wz_close_asks)]
    #[test]
    fn a_question_is_asked_over_no_stream_that_keeps_what_is_unread() {
        let (_, asked, _) = question();
        let link: Trying = StreamFlow::over(Pipe::<true, false>::default(), buffer(), slots())
            .expect("the place holds the socket's type");
        assert_eq!(link.tx_last(&asked), LinkSendOutcome::Sent);
        assert_eq!(link.tx_last(&CLOSE), LinkSendOutcome::Sent);
        assert_eq!(link.pipe().writes.borrow().concat(), batch(&CLOSE));
    }

    /// A link closed while a frame waits behind the owed one writes both as far as the stream
    /// takes them, owed first, and gives back both slots. Turned red by a close that keeps the
    /// waiting frame's slot or writes it ahead of the owed one.
    #[cfg(feature = "keeps-rest")]
    #[test]
    fn a_link_closed_with_a_frame_waiting_writes_it_behind_the_owed_one() {
        let link = trying();
        assert_eq!(send_lent(&link, b"first", Some(3)), LinkSendOutcome::Sent);
        assert_eq!(send_lent(&link, b"close", Some(0)), LinkSendOutcome::Sent);
        link.pipe().takes.set(None);
        link.close(wz_session_core::link::CloseWait::Room);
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

    /// A link that owes nothing has room at once however full its stream is, also while the frames
    /// its session holds lent fill its ring, whose open batches take the message or are sent first
    /// and their room lent again, and is gone once it has ended, for whom no frame is built. A frame that asks for bytes of its own has none there until one is back, told so with
    /// no wait, as no stream gives them. Turned red by a question of room that waits for the stream,
    /// one that counts the frames the session holds lent (`has_room` alone), which answers congested
    /// below, or an ask for bytes answered room and lent none.
    #[test]
    fn a_link_that_owes_nothing_has_room_whatever_its_session_holds_lent() {
        let link = trying();
        link.pipe().full.set(true);
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, RoomWait::Drop { wait_us: 1_000 }),
            RoomAnswer::at_once(LinkRoom::Free)
        );
        let one = link.tx_lend(30, Priority::DEFAULT).expect("a frame");
        let two = link.tx_lend(30, Priority::DEFAULT).expect("the other");
        assert!(
            link.tx_lend(30, Priority::DEFAULT).is_none(),
            "CONTROL: the session's frames fill the ring"
        );
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, RoomWait::Block { wait_us: 5_000_000 }),
            RoomAnswer::at_once(LinkRoom::Free),
            "the ring is with the session, which settles its own"
        );
        let (answer, lent) = link.wait_for_room_lent(
            Reliability::Reliable,
            Priority::DEFAULT,
            RoomWait::Block { wait_us: 5_000_000 },
        );
        assert_eq!(answer, RoomAnswer::at_once(LinkRoom::Congested));
        assert!(
            lent.is_none(),
            "nothing to lend until the session settles its own"
        );
        link.end(LostCause::PeerClosed);
        let (answer, _) = link.wait_for_room_lent(
            Reliability::Reliable,
            Priority::DEFAULT,
            RoomWait::Drop { wait_us: 1_000 },
        );
        assert_eq!(
            answer,
            RoomAnswer::at_once(LinkRoom::Gone),
            "an ended link, asked for bytes, is gone too"
        );
        assert_eq!(
            link.wait_for_room(Priority::DEFAULT, RoomWait::Drop { wait_us: 1_000 }),
            RoomAnswer::at_once(LinkRoom::Gone),
            "an ended link has no room to tell of"
        );
        assert!(
            link.pipe().room_waits.borrow().is_empty(),
            "the stream was never asked"
        );
        link.tx_slot_abort(one.grant.slot);
        link.tx_slot_abort(two.grant.slot);
    }

    /// A link whose ring is one frame long, as the pico ABI lends each link one buffer
    /// (`LINK_TX_SLOTS`), has room while its session's open batch holds that frame: the message
    /// joins the batch, or sends it and is lent its room again, as zenoh-pico appends to the batch
    /// its one write buffer holds or flushes it first. Turned red by a question that counts the
    /// frame the session holds lent (`has_room` alone), which answers congested and has the
    /// session drop a blocking message and settle its expiry.
    #[test]
    fn a_link_whose_one_frame_holds_its_sessions_open_batch_has_room() {
        let link: StreamFlow = StreamFlow::over(Pipe::<true>::default(), buffer(), slotted(1, 32))
            .expect("the place holds the socket's type");
        let open = link
            .tx_lend(16, Priority::DEFAULT)
            .expect("the one frame, for the session's open batch");
        assert!(
            link.tx_lend(16, Priority::DEFAULT).is_none(),
            "CONTROL: the open batch holds the link's ring"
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
        let ask = || {
            link.wait_for_room_lent(
                Reliability::Reliable,
                Priority::DEFAULT,
                RoomWait::Drop { wait_us: 1_000 },
            )
        };
        assert_eq!(
            ask().0,
            RoomAnswer::at_once(LinkRoom::Congested),
            "no bytes for a frame of its own while the batch holds them"
        );
        link.tx_slot_abort(open.grant.slot);
        let (answer, lent) = ask();
        assert_eq!(answer, RoomAnswer::at_once(LinkRoom::Free));
        link.tx_slot_abort(lent.expect("lent once the batch is back").grant.slot);
    }

    /// What a link answered sent and drops unwritten as its stream fails is the link's to count,
    /// each frame once with what it carried, and only once the link writes nothing more; a frame it
    /// answers dropped is its sender's. Turned red by a discard that counts nothing, by a frame
    /// counted by both, or by an ask that counts what a live link still writes.
    #[cfg(feature = "link-loss-count")]
    #[test]
    fn a_link_that_failed_counts_what_it_answered_sent_and_never_wrote() {
        use wz_session_core::link::LostFrames;

        let link = trying();
        let first = lend(&link, b"first");
        let behind = lend(&link, b"behind");
        let send = |lent: wz_session_core::link::TxSlotGrant, len, messages| {
            link.tx_slot_send_carrying(
                lent.slot,
                lent.headroom,
                len,
                Reliability::Reliable,
                Priority::DEFAULT,
                Carried::messages(messages),
            )
        };
        assert_eq!(send(behind, 6, 3), LinkSendOutcome::Sent, "waits its turn");
        assert_eq!(
            link.take_unwritten(),
            LostFrames::NONE,
            "it may leave still"
        );
        link.pipe().fails_behind.set(true);
        assert_eq!(send(first, 5, 5), LinkSendOutcome::Sent, "taken whole");
        assert!(link.error().is_some(), "CONTROL: the link failed");
        let lost = link.take_unwritten();
        assert_eq!((lost.frames, lost.messages), (1, 3), "the one behind it");
        assert_eq!(link.take_unwritten(), LostFrames::NONE, "counted once");

        let link = trying();
        let refused = lend(&link, b"lost");
        link.pipe().write_fails.set(true);
        let told = link.tx_slot_send_carrying(
            refused.slot,
            refused.headroom,
            4,
            Reliability::Reliable,
            Priority::DEFAULT,
            Carried::messages(7),
        );
        assert_eq!(told, LinkSendOutcome::Dropped(LinkDropCause::WriterGone));
        assert_eq!(link.take_unwritten(), LostFrames::NONE, "its sender's");
    }

    /// A frame the stream took whole is answered sent though the frame published behind it fails
    /// the stream in the same call: the failure is the link's, and the send behind it answers it.
    /// Turned red by a send answered by whether the link still writes once its own frame left,
    /// which tells a caller that nothing went of what the peer reads.
    #[test]
    fn a_frame_its_stream_took_whole_is_sent_whatever_fails_behind_it() {
        let link = trying();
        let first = lend(&link, b"first");
        let behind = lend(&link, b"behind");
        let send = |lent: wz_session_core::link::TxSlotGrant, len| {
            link.tx_slot_send(
                lent.slot,
                lent.headroom,
                len,
                Reliability::Reliable,
                Priority::DEFAULT,
            )
        };
        assert_eq!(
            send(behind, 6),
            LinkSendOutcome::Sent,
            "it waits behind the first"
        );
        link.pipe().fails_behind.set(true);
        assert_eq!(send(first, 5), LinkSendOutcome::Sent);
        assert_eq!(*link.pipe().writes.borrow(), [batch(b"first")]);
        assert!(link.error().is_some(), "CONTROL: the link failed");
        assert_eq!(
            link.send_blocking(b"late", Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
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
        assert_eq!(
            link.lost(),
            None,
            "the receive has not met the stream's end"
        );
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

        // The tests put a pipe of either kind in one place, so the place composes both and its
        // links read their stream as the type at the rank each was held with.
        type Heap = LinkBody<
            crate::erased_socket::OneOf<
                crate::erased_socket::OneOf<
                    crate::erased_socket::OneStream<Pipe<false>>,
                    crate::erased_socket::OneStream<Pipe<true>>,
                >,
                crate::erased_socket::OneStream<Pipe<true, false>>,
            >,
        >;

        /// What the test's pipe under `link`, made as a stream, recorded.
        fn pipe(link: &Heap) -> &super::PipeState {
            match link {
                LinkBody::Flow(flow) => flow.pipe(),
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
            crate::link_cells::CellRc::try_boxed(Heap::from(
                StreamFlow::with_buffers(
                    Pipe::<true>::default(),
                    STREAM_RX_CAPACITY,
                    TxRegion::heap(slots, 2048),
                )
                .expect("the place holds the socket's type"),
            ))
            .expect("the heap has room")
        }

        /// A link over a stream that cannot write without waiting.
        fn link() -> crate::link_cells::CellRc<Heap> {
            crate::link_cells::CellRc::try_boxed(Heap::from(
                StreamFlow::with_buffers(
                    Pipe::<false>::default(),
                    STREAM_RX_CAPACITY,
                    TxRegion::heap(4, 2048),
                )
                .expect("the place holds the socket's type"),
            ))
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

        /// [`established`], whose link carried a message of its program's: what its close waits for the
        /// peer to read. One that carried none is let go of with its peer unread
        /// (`SessionLinkActions::tell_link_end`).
        #[cfg(feature = "codec-close")]
        fn carried(link: crate::link_cells::CellRc<Heap>, runtime: &CoopRuntime<Stopped>) -> Owned {
            let (actions, held) = established(link, runtime);
            actions
                .send_push_literal_qos("home/carried", b"C", true, Priority::Data)
                .expect("a stream with room takes it");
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

        /// Droppable messages on a stream that takes no more bytes are each owed whole behind the
        /// one before, nothing written and nothing waited for, until the frames owed fill the
        /// link's ring; those behind are handed back to their caller at once, closing nothing, as
        /// this link is asked for room once (`SessionRuntime::LINKS_WAIT_FOR_ROOM`), and one whose
        /// caller has spent its wait is dropped. Once the stream takes bytes again the messages
        /// taken, and no other, are written in the order they were sent, then the next. Turned red
        /// by a question of room that waits for the stream within the message's wait, a send that
        /// writes a stream with no room, a ring that drops a frame it had room for, or a message
        /// told taken that is not written.
        #[test]
        fn droppable_messages_on_a_full_stream_fill_the_ring_and_the_rest_come_back_at_once() {
            use wz_session_core::send_wire_error::SendWireError;
            use wz_session_core::session_actions::RoomAsk;

            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = established(link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            pipe(&link).full.set(true);
            let keys: std::vec::Vec<std::string::String> =
                (0..16).map(|n| std::format!("home/d{n:02}")).collect();
            let answers: std::vec::Vec<Result<(), SendWireError>> = keys
                .iter()
                .map(|key| actions.send_push_literal_qos(key, b"D", true, Priority::DEFAULT))
                .collect();
            let taken = answers.iter().take_while(|sent| sent.is_ok()).count();
            assert!(
                answers[taken..]
                    .iter()
                    .all(|sent| *sent == Err(SendWireError::NoRoom)),
                "every message behind a full ring is handed back: {answers:?}"
            );
            let asked = actions.set_room_ask(RoomAsk::Spent);
            assert_eq!(
                actions.send_push_literal_qos("home/spent", b"S", true, Priority::DEFAULT),
                Ok(()),
                "past its wait, a congestion drop is not the caller's error"
            );
            actions.set_room_ask(asked);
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
            let wire = pipe(&link).writes.borrow().concat();
            let has = |key: &str| wire.windows(key.len()).any(|bytes| bytes == key.as_bytes());
            let owed = keys.iter().take_while(|key| has(key)).count();
            assert_eq!(owed, taken, "the messages told taken are written: {wire:?}");
            assert!(!has("home/spent"), "the one past its wait was dropped");
            assert!(
                owed >= 2,
                "a message behind the owed one is owed while the ring has room: {wire:?}"
            );
            assert!(owed < keys.len(), "the ring filled: {wire:?}");
            assert!(
                keys[owed..].iter().all(|key| !has(key)),
                "a message handed back is not written: {wire:?}"
            );
            let at = |key: &str| {
                wire.windows(key.len())
                    .position(|bytes| bytes == key.as_bytes())
            };
            assert!(
                keys[..owed]
                    .windows(2)
                    .all(|pair| at(&pair[0]) < at(&pair[1])),
                "written in the order they were sent: {wire:?}"
            );
            assert!(at(&keys[owed - 1]) < at("home/next"), "then the next");
        }

        /// A KeepAlive takes none of the room a promise holds: on a stream that takes nothing, the
        /// session promises every frame its link's ring holds, and its KeepAlive, lent with no
        /// promise, finds no room past them and is owed; each Push sent under its promise is lent
        /// the room promised and reaches the stream once it takes bytes. The CONTROL is the ring's
        /// promise, held. Turned red by a KeepAlive lent the room a promise holds (the link's plain
        /// lend not answered past the promises), which leaves the last Push promised without it.
        #[cfg(all(wz_room_promises, feature = "transport-keepalive"))]
        #[test]
        fn a_keep_alive_takes_none_of_the_room_a_promise_holds() {
            use wz_session_core::network_message::NetworkMessage;
            use wz_session_core::send_wire_error::SendWireError;

            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let word = wz_session_core::promise_word::PromiseWord::new();
            let made = link();
            // SAFETY: the word outlives the link and every permit of this test.
            wz_session_core::link::BoxedLinkDriver::lend_promises(&*made, unsafe {
                wz_session_core::promise_word::PromiseLend::new(&word)
            });
            let (actions, held) = established(made, &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            pipe(&link).full.set(true);
            let mut promises = std::vec::Vec::new();
            for _ in 0..16 {
                match actions.try_reserve_wire_frames(true, Priority::DEFAULT, 1) {
                    Ok(Some(room)) => promises.push(room),
                    Ok(None) => break,
                    Err(error) => panic!("an established session promises: {error:?}"),
                }
            }
            assert!(
                !promises.is_empty() && promises.iter().all(|room| room.is_held()),
                "CONTROL: the ring promises its room, held"
            );
            let keep_alive = actions.send_keep_alive(&mut wz_session_core::driver_loop::Unread);
            let keys: std::vec::Vec<std::string::String> = (0..promises.len())
                .map(|n| std::format!("home/p{n:02}"))
                .collect();
            for (key, room) in keys.iter().zip(promises) {
                let push = wz_session_core::push_build::build_push_literal(key, b"P")
                    .expect("a push of a literal key");
                assert_eq!(
                    actions.send_network_message_reserved_chain(
                        NetworkMessage::Push(std::boxed::Box::new(push)),
                        true,
                        false,
                        Priority::DEFAULT,
                        room,
                    ),
                    Ok(()),
                    "{key} is sent under its promise"
                );
            }
            pipe(&link).full.set(false);
            actions
                .send_push_literal_qos("home/next", b"N", true, Priority::DEFAULT)
                .expect("a stream that takes bytes is written");
            let wire = pipe(&link).writes.borrow().concat();
            let has = |key: &str| wire.windows(key.len()).any(|bytes| bytes == key.as_bytes());
            assert!(
                keys.iter().all(|key| has(key)),
                "every Push promised reached the stream: {wire:?}"
            );
            assert_eq!(
                keep_alive,
                Err(SendWireError::NoRoom),
                "the KeepAlive found no room past the promises"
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
                crate::link_cells::CellRc::try_boxed(Heap::from(
                    StreamFlow::with_buffers(
                        Pipe::<false>::default(),
                        STREAM_RX_CAPACITY,
                        TxRegion::for_link(0, 0, 1024 + STREAM_BATCH_LENGTH_BYTES),
                    )
                    .expect("the place holds the socket's type"),
                ))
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
            wait_behind_a_frame_taken_in_part(
                |actions| {
                    let _ = actions.send_keep_alive(&mut wz_session_core::driver_loop::Unread);
                },
                &[],
            );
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
        /// lost: the Close is published behind the frame as the link's last write and leaves
        /// behind it, with no KeepAlive between them. Turned red by a KeepAlive written behind the owed
        /// frame, or a Close lost behind it.
        #[cfg(all(feature = "transport-keepalive", feature = "codec-close"))]
        #[test]
        fn a_close_sent_behind_an_answered_keep_alive_leaves_behind_the_frame() {
            wait_behind_a_frame_taken_in_part(
                |actions| {
                    let _ = actions.send_keep_alive(&mut wz_session_core::driver_loop::Unread);
                    actions
                        .send_close_with_reason(wz_session_core::close_reason::CloseReason::Generic)
                },
                &[wz_session_core::wire_const::T_MID_CLOSE],
            );
        }

        /// A Close sent while its link's ring has no room for it, once the stream took what it would
        /// of a data frame and the test holds the rest of the ring lent, is not written: a stream
        /// that takes nothing is the unresponsive link upstream writes no Close on, and the peer
        /// reads the stream's end. What the ring held before it still leaves, the data frame whole.
        /// The CONTROL is a lend of the link before the Close, which finds no room. Turned red by a
        /// Close kept anywhere but the ring (two bytes the link keeps apart), which leaves behind
        /// the frame.
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_its_ring_has_no_room_for_is_not_written() {
            use wz_session_core::link::BoxedLinkDriver;

            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = established(trying_link_of(2), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            pipe(&link).takes.set(Some(3));
            actions
                .send_push_literal_qos("home/first", b"F", true, Priority::Data)
                .expect("begun: the stream takes a part");
            let lent: std::vec::Vec<_> =
                core::iter::from_fn(|| BoxedLinkDriver::tx_lend(&*link, 1, Priority::DEFAULT))
                    .take(64)
                    .collect();
            assert!(
                !lent.is_empty() && lent.len() < 64,
                "CONTROL: the ring fills ({} lent)",
                lent.len()
            );
            assert!(
                BoxedLinkDriver::tx_lend(&*link, 1, Priority::DEFAULT).is_none(),
                "CONTROL: no room left"
            );
            actions.send_close_with_reason(wz_session_core::close_reason::CloseReason::Generic);
            for frame in &lent {
                BoxedLinkDriver::tx_slot_abort(&*link, frame.grant.slot);
            }
            pipe(&link).takes.set(None);
            crate::session_drive::SessionDatagramLink::service(&*link);
            actions.offer_kept();
            let wire = pipe(&link).writes.borrow().concat();
            let frames = frames_of(&wire);
            assert_eq!(frames.len(), 1, "the data frame alone: {wire:?}");
            assert!(frames[0].windows(10).any(|bytes| bytes == b"home/first"));
        }

        /// A Close of a link taken down at once (`close_for_capacity`), sent behind a KeepAlive
        /// that a data frame the stream took in part answers, is not lost: the link publishes its
        /// two bytes behind the frame as its last write, and they leave once the stream takes the
        /// rest. Turned red by a link that drops a Close behind an owed frame (`NoRoom`), or
        /// writes the KeepAlive.
        #[cfg(all(feature = "transport-keepalive", feature = "codec-close"))]
        #[test]
        fn a_close_at_once_behind_an_answered_keep_alive_is_the_links_last_write() {
            wait_behind_a_frame_taken_in_part(
                |actions| {
                    let _ = actions.send_keep_alive(&mut wz_session_core::driver_loop::Unread);
                    actions.close_for_capacity();
                },
                &[wz_session_core::wire_const::T_MID_CLOSE],
            );
        }

        /// A Close leaves behind the data staged before it: a message of another conduit sent
        /// behind a frame the stream took in part goes first, then the Close, as upstream's Close
        /// waits in the Background queue behind what was queued before it. The CONTROL is the
        /// wire before the stream takes more: the frame's first bytes alone. Turned red by a Close
        /// written ahead of a frame published before it.
        #[cfg(all(feature = "codec-close", feature = "transport-qos"))]
        #[test]
        fn a_close_leaves_behind_the_data_staged_before_it() {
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
            assert_eq!(
                pipe(&link).writes.borrow().concat().len(),
                3,
                "CONTROL: the frame's first bytes alone"
            );
            pipe(&link).takes.set(None);
            crate::session_drive::SessionDatagramLink::service(&*link);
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

        /// The wait an established session tells its link's close: its keep-alive interval
        /// (`TxPipeline::close_wait_us`).
        #[cfg(feature = "codec-close")]
        fn close_wait_us(actions: &SessionHandle<Stopped, Heap, Shared>) -> u64 {
            actions.keepalive_interval_ms() * 1_000
        }

        /// How long an established session's link waits for its peer once all is written: the
        /// build's linger (`LINK_CLOSE_LINGER_US`), past the keep-alive interval.
        #[cfg(feature = "codec-close")]
        fn close_linger_us(actions: &SessionHandle<Stopped, Heap, Shared>) -> u64 {
            let linger_us = wz_session_core::caps::LINK_CLOSE_LINGER_US as u64;
            assert!(
                linger_us > close_wait_us(actions),
                "PRECONDITION: the build's linger outlasts the keep-alive interval"
            );
            linger_us
        }

        /// A link ended from outside the session machine (`SessionLinkActions::end_link`) while
        /// its stream has taken part of a data frame writes the rest of the frame and the Close
        /// behind it once the stream takes bytes again within the close's linger, and only then ends
        /// the stream's sending
        /// half, as upstream's link drains its pipeline before it goes. The CONTROL is the wire
        /// before the close: the frame's first bytes alone. Turned red by a close that writes what
        /// the stream takes without waiting and ends the stream (`StreamFlow::close`),
        /// by a link not told the wait (`StreamFlow::shape_tx_queue`), or by a stream ended
        /// before its last write, which a stream shut for writing refuses.
        #[cfg(feature = "codec-close")]
        #[test]
        fn an_ended_link_writes_what_it_holds_and_its_close_before_its_stream_ends() {
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = established(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            pipe(&link).takes.set(Some(3));
            actions
                .send_push_literal_qos("home/first", b"F", true, Priority::Data)
                .expect("begun: the stream takes a part");
            assert_eq!(
                pipe(&link).writes.borrow().concat().len(),
                3,
                "CONTROL: the frame's first bytes alone"
            );
            pipe(&link).room_after_wait.set(Some(usize::MAX));
            actions.end_link(wz_session_core::close_reason::CloseReason::Generic);
            assert_eq!(
                *pipe(&link).room_waits.borrow(),
                [close_linger_us(&actions)],
                "the close waited for the stream's room within its linger"
            );
            let wire = pipe(&link).writes.borrow().concat();
            let frames = frames_of(&wire);
            assert_eq!(frames.len(), 2, "the data frame and the Close: {wire:?}");
            assert!(frames[0].windows(10).any(|bytes| bytes == b"home/first"));
            assert_eq!(
                frames[1].first().map(|header| header & 0x1f),
                Some(wz_session_core::wire_const::T_MID_CLOSE),
                "the Close last: {wire:?}"
            );
            assert!(pipe(&link).shut.get(), "the stream's sending half ended");
        }

        /// A link ended while its stream takes nothing more waits for room, once, for the close's
        /// linger, or, made on the thread that reads the session's other links, for its wait, one
        /// keep-alive interval, and then ends the stream's sending half with what the stream did not
        /// take unwritten. Turned red by a close that waits past either, or not at all, or by one
        /// that gives up on what is left to write before its linger (`StreamFlow::close_turn`).
        #[cfg(feature = "codec-close")]
        #[test]
        fn an_ended_link_whose_stream_takes_nothing_ends_after_its_close_wait() {
            use crate::session_drive::SessionDatagramLink;
            for beside in [false, true] {
                let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
                let (actions, held) = established(trying_link(), &runtime);
                // SAFETY: the copy is read while the link's parts, which hold its sink, live.
                let link = unsafe { held.pump().reference() };
                pipe(&link).takes.set(Some(3));
                actions
                    .send_push_literal_qos("home/first", b"F", true, Priority::Data)
                    .expect("begun: the stream takes a part");
                let whole_us = if beside {
                    actions.end_link_beside_others(
                        wz_session_core::close_reason::CloseReason::Generic,
                    );
                    close_wait_us(&actions)
                } else {
                    actions.end_link(wz_session_core::close_reason::CloseReason::Generic);
                    close_linger_us(&actions)
                };
                assert_eq!(
                    *pipe(&link).room_waits.borrow(),
                    [whole_us],
                    "beside others {beside}: one wait, the close's whole wait"
                );
                assert_eq!(
                    pipe(&link).writes.borrow().concat().len(),
                    3,
                    "beside others {beside}: nothing more written"
                );
                assert!(
                    pipe(&link).shut.get(),
                    "beside others {beside}: the stream's sending half ended"
                );
                assert_eq!(
                    link.lost(),
                    Some(wz_session_core::link::LostCause::CloseExpired),
                    "beside others {beside}: a rest given up on is told as the link's loss"
                );
            }
        }

        /// A close whose peer said a lease shorter than the linger gives up on it once it took
        /// nothing and sent nothing for that lease, as its stack counts, with bytes left to write;
        /// a take, or bytes that came from the peer, read or not, begin the lease anew. Where the
        /// stack counts nothing of the peer, its silence is not known and the linger alone ends the
        /// close. Turned red by a close that hears a peer with bytes owed to it by its reads alone,
        /// or not at all (`StreamFlow::done_by_us`).
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_that_owes_bytes_gives_up_on_a_peer_silent_for_its_lease() {
            use crate::session_drive::{CloseTurn, PeerCounts, SessionDatagramLink};
            const LEASE_MS: u64 = 1_000;
            const LEASE_US: u64 = LEASE_MS * 1_000;
            for counted in [false, true] {
                let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
                let (actions, held) = carried(trying_link(), &runtime);
                // SAFETY: the copy is read while the link's parts, which hold its sink, live.
                let link = unsafe { held.pump().reference() };
                wz_session_core::link::BoxedLinkDriver::set_lease(&*link, LEASE_MS);
                let counts = |acked, came| {
                    pipe(&link).counts.set(counted.then_some(PeerCounts {
                        acked,
                        came,
                        held: 0,
                    }));
                };
                counts(1, 1);
                pipe(&link).takes.set(Some(0));
                actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
                let due_us = 5 + close_linger_us(&actions);
                let owes = |quiet_us| CloseTurn::Owes {
                    due_us: if counted { quiet_us } else { due_us },
                };
                assert_eq!(link.close_turn(5), owes(5 + LEASE_US), "{counted}");
                assert_eq!(link.close_turn(1_000), owes(5 + LEASE_US), "{counted}");
                // The peer sends, and later its stack takes some of what the link's holds.
                counts(1, 2);
                assert_eq!(link.close_turn(2_000), owes(2_000 + LEASE_US), "{counted}");
                counts(2, 2);
                assert_eq!(link.close_turn(3_000), owes(3_000 + LEASE_US), "{counted}");
                let at_us = 2_999 + LEASE_US;
                assert_eq!(link.close_turn(at_us), owes(3_000 + LEASE_US), "{counted}");
                let last = link.close_turn(at_us + 1);
                assert_eq!(last == CloseTurn::Ended, counted, "{last:?}");
                assert_eq!(pipe(&link).shut.get(), counted);
            }
        }

        /// A close made on the thread that reads the session's other links is given its whole wait
        /// again at each take of a stream that takes a few bytes at each wait, within the linger,
        /// and one of a session's own its linger once: each wait here spends its whole bound.
        /// Turned red by a close whose linger begins again on a take, or by one beside others that
        /// does not give the wait again on a take (`StreamFlow::close`).
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_whose_stream_keeps_taking_is_given_its_wait_again_at_each_take() {
            for beside in [false, true] {
                let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
                let (actions, held) = established(trying_link(), &runtime);
                // SAFETY: the copy is read while the link's parts, which hold its sink, live.
                let link = unsafe { held.pump().reference() };
                pipe(&link).takes.set(Some(3));
                actions
                    .send_push_literal_qos("home/first", b"F", true, Priority::Data)
                    .expect("begun: the stream takes a part");
                pipe(&link).trickle.set(Some(1));
                let (wait_us, linger_us) = (close_wait_us(&actions), close_linger_us(&actions));
                let reason = wz_session_core::close_reason::CloseReason::Generic;
                if beside {
                    actions.end_link_beside_others(reason);
                } else {
                    actions.end_link(reason);
                }
                let waits = pipe(&link).room_waits.borrow().clone();
                if beside {
                    assert!(waits.len() > 2, "a wait for each take: {waits:?}");
                    assert_eq!(waits[..2], [wait_us; 2], "each the whole wait: {waits:?}");
                }
                assert_eq!(waits.iter().sum::<u64>(), linger_us, "{beside}: {waits:?}");
                assert!(pipe(&link).shut.get(), "{beside}: the sending half ended");
            }
        }

        /// What a close whose peer reads writes behind a frame taken in part: the rest of the frame,
        /// then the Close.
        /// Turned red by a stream ended before its last write.
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_whose_stream_takes_it_all_writes_the_close_last() {
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = established(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            pipe(&link).takes.set(Some(3));
            actions
                .send_push_literal_qos("home/first", b"F", true, Priority::Data)
                .expect("begun: the stream takes a part");
            pipe(&link).room_after_wait.set(Some(usize::MAX));
            actions.end_link(wz_session_core::close_reason::CloseReason::Generic);
            let wire = pipe(&link).writes.borrow().concat();
            let frames = frames_of(&wire);
            assert_eq!(frames.len(), 2, "the data frame and the Close: {wire:?}");
            assert_eq!(
                frames[1].first().map(|header| header & 0x1f),
                Some(wz_session_core::wire_const::T_MID_CLOSE),
                "the Close last: {wire:?}"
            );
            assert!(pipe(&link).shut.get(), "the stream's sending half ended");
        }

        /// A close's turns are taken on their closer's clock and wait for nothing: a stream that
        /// takes nothing leaves the close owing, due one linger after its first turn, until a turn
        /// at that due ends the stream's sending half; the end that follows (`end_link`) tells
        /// the peer nothing again and waits for nothing. Turned red by a turn that waits, by a due
        /// moved by a turn the stream took nothing in, by an end that closes an ended link again
        /// (`StreamFlow::close`), or by a close that gave up told as its peer's end.
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_turned_to_its_end_is_not_closed_again() {
            use crate::session_drive::{CloseTurn, SessionDatagramLink};
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = established(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            pipe(&link).takes.set(Some(0));
            actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
            let due_us = 5 + close_linger_us(&actions);
            assert_eq!(link.close_turn(5), CloseTurn::Owes { due_us });
            assert_eq!(link.close_turn(due_us - 1), CloseTurn::Owes { due_us });
            assert!(!pipe(&link).shut.get(), "CONTROL: owing, the stream stands");
            assert_eq!(link.close_turn(due_us), CloseTurn::Ended);
            assert!(
                pipe(&link).shut.get(),
                "the stream's sending half ended at the due"
            );
            assert_eq!(
                link.lost(),
                Some(wz_session_core::link::LostCause::CloseExpired),
                "a close that gave up is told as one"
            );
            assert_eq!(link.close_turn(due_us + 1), CloseTurn::Ended);
            pipe(&link).takes.set(None);
            actions.end_link(wz_session_core::close_reason::CloseReason::Generic);
            assert!(
                pipe(&link).room_waits.borrow().is_empty(),
                "no turn waited, nor the end"
            );
            assert!(
                pipe(&link).writes.borrow().is_empty(),
                "nothing written past the end"
            );
        }

        /// A close whose stream fails a write before it took the last byte keeps the due it had: the
        /// failure ends the stream's sending half, and the link's loss is told as the failure. The
        /// CONTROL is the turn that took nothing, which owes. Turned red by a close that begins its
        /// linger again over a stream that failed (`StreamFlow::close_turn`).
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_whose_stream_fails_starts_no_linger() {
            use crate::session_drive::{CloseTurn, SessionDatagramLink};
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = established(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            pipe(&link).takes.set(Some(0));
            actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
            let due_us = 5 + close_linger_us(&actions);
            assert_eq!(
                link.close_turn(5),
                CloseTurn::Owes { due_us },
                "CONTROL: nothing taken, the close owes"
            );
            pipe(&link).write_fails.set(true);
            assert_eq!(link.close_turn(6), CloseTurn::Reads { due_us });
            assert!(pipe(&link).shut.get(), "the failure ended the sending half");
            assert_eq!(link.close_turn(due_us), CloseTurn::Ended);
            assert_eq!(
                link.lost(),
                Some(wz_session_core::link::LostCause::OsError(
                    super::BROKEN_NUMBER
                ))
            );
        }

        /// A close over a stream that failed a write before the close began starts no linger
        /// either: its first turn reads the peer for the close's wait alone, the stream
        /// delivering nothing more, and the close lets go there. The CONTROL is the send whose
        /// write failed, which leaves the link standing. Turned red by a first turn that lingers
        /// over a stream that failed (`StreamFlow::close_turn`), whose due is then the linger.
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_over_a_stream_that_failed_before_it_starts_no_linger() {
            use crate::session_drive::{CloseTurn, SessionDatagramLink};
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = established(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            pipe(&link).write_fails.set(true);
            let _ = actions.send_push_literal_qos("home/first", b"F", true, Priority::Data);
            assert_eq!(
                link.lost(),
                None,
                "CONTROL: the failed write leaves the link standing"
            );
            actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
            let due_us = 5 + close_wait_us(&actions);
            assert!(
                due_us < 5 + close_linger_us(&actions),
                "PRECONDITION: the close's wait is shorter than its linger"
            );
            assert_eq!(link.close_turn(5), CloseTurn::Reads { due_us });
            assert_eq!(link.close_turn(due_us), CloseTurn::Ended);
            assert_eq!(
                link.lost(),
                Some(wz_session_core::link::LostCause::OsError(
                    super::BROKEN_NUMBER
                ))
            );
        }

        /// A close whose stream took everything, the Close last, ends the stream's sending half at
        /// once and then owes until the stream says its peer has every byte: the link is not let
        /// go of, and its connection closed, while the peer may still be without the last of it.
        /// The turns that wait for the delivery keep the due the last take set, and the sending
        /// half ends once. The CONTROL is the turn that wrote all, which owes. Turned red by a
        /// close that ends at its last write whatever the peer has (`StreamFlow::close_turn`),
        /// by one that asks before the sending half ended (the pipe asserts it), by a shutdown
        /// made at each turn, or by a due that is not the linger from the turn that ended it.
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_written_whole_owes_until_its_peer_has_every_byte() {
            use crate::session_drive::{CloseTurn, SessionDatagramLink};
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = established(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            pipe(&link).undelivered.set(2);
            actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
            // The peer ends its stream as it reads the Close.
            pipe(&link).ends.set(true);
            let due_us = 5 + close_linger_us(&actions);
            assert_eq!(
                link.close_turn(5),
                CloseTurn::Owes { due_us },
                "CONTROL: written whole, not delivered"
            );
            let wire = pipe(&link).writes.borrow().concat();
            assert_eq!(
                frames_of(&wire)
                    .last()
                    .and_then(|frame| frame.first())
                    .map(|header| header & 0x1f),
                Some(wz_session_core::wire_const::T_MID_CLOSE),
                "the Close written: {wire:?}"
            );
            assert!(pipe(&link).shut.get(), "the sending half ended behind it");
            assert_eq!(link.close_turn(6), CloseTurn::Owes { due_us });
            assert_eq!(link.close_turn(7), CloseTurn::Reads { due_us });
            assert_eq!(*pipe(&link).delivery_asks.borrow(), [false, false, true]);
            assert_eq!(link.read_out_turn(7), CloseTurn::Ended);
            assert_eq!(
                pipe(&link).shutdowns.get(),
                1,
                "the sending half ended once"
            );
            assert_eq!(link.close_turn(8), CloseTurn::Ended);
            assert_eq!(
                pipe(&link).delivery_asks.borrow().len(),
                4,
                "nothing asked past the end"
            );
        }

        /// A close whose peer never says it has every byte gives up at its linger from the turn
        /// that ended its sending half, which it ended once, and tells the link's loss as a close
        /// that gave up. Turned red by a close that waits for the delivery past its linger, gives
        /// up at the keep-alive interval before it, or tells its loss as its peer's end
        /// (`StreamFlow::close_turn`).
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_whose_peer_never_has_every_byte_ends_at_its_due() {
            use crate::session_drive::{CloseTurn, SessionDatagramLink};
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = established(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            pipe(&link).undelivered.set(u32::MAX);
            actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
            let due_us = 5 + close_linger_us(&actions);
            assert_eq!(link.close_turn(5), CloseTurn::Owes { due_us });
            assert_eq!(link.close_turn(due_us - 1), CloseTurn::Owes { due_us });
            assert_eq!(link.lost(), None, "CONTROL: the link stands while it owes");
            assert_eq!(link.close_turn(due_us), CloseTurn::Ended);
            assert_eq!(
                link.lost(),
                Some(wz_session_core::link::LostCause::CloseExpired)
            );
            assert_eq!(
                pipe(&link).shutdowns.get(),
                1,
                "the sending half ended once"
            );
        }

        /// A close whose peer still sends once the link wrote all and ended its sending half reads
        /// nothing itself: the link's reader reads what the peer sends and lets it go, and lets go
        /// of the link only at the peer's end of the stream, since a connection closed over unread
        /// input is reset by its stack, which throws away what it had not yet delivered of the
        /// link's own. Turned red by a close's turn that reads the socket
        /// (`StreamFlow::close_turn`), by a link that ends once its peer has every byte whatever
        /// the peer still sends, or by a reader that ends it without reading the peer to its end
        /// (`StreamFlow::read_out_turn`).
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_reads_its_peer_to_its_end_before_it_lets_go() {
            use crate::session_drive::{CloseTurn, SessionDatagramLink};
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = carried(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
            pipe(&link)
                .pieces
                .borrow_mut()
                .extend([std::vec![7u8; 40], std::vec![9u8; 300]]);
            let due_us = 5 + close_linger_us(&actions);
            let reads = pipe(&link).reads.get();
            assert_eq!(
                link.close_turn(5),
                CloseTurn::Reads { due_us },
                "the peer has not ended its stream"
            );
            assert!(pipe(&link).shut.get(), "the sending half ended first");
            assert_eq!(pipe(&link).reads.get(), reads, "the close reads nothing");
            assert_eq!(link.read_out_turn(5), CloseTurn::Reads { due_us });
            assert!(
                pipe(&link).pieces.borrow().is_empty(),
                "all the peer sent was read"
            );
            assert_eq!(link.lost(), None, "the link held while its peer may send");
            pipe(&link)
                .pieces
                .borrow_mut()
                .push_back(std::vec![1u8; 20]);
            pipe(&link).ends.set(true);
            assert!(6 < due_us, "the peer ends within the close's linger");
            assert_eq!(link.read_out_turn(6), CloseTurn::Ended);
            assert!(
                pipe(&link).pieces.borrow().is_empty(),
                "read to the peer's end"
            );
            assert_eq!(
                link.lost(),
                Some(wz_session_core::link::LostCause::ClosedHere)
            );
            assert_eq!(
                pipe(&link).shutdowns.get(),
                1,
                "the sending half ended once"
            );
        }

        /// A close whose peer never ends its stream, sending on meanwhile, lets go of the link at
        /// its linger from the turn that ended its sending half: what the peer sends does not give
        /// the close its wait again, and no peer holds it longer; the link's loss is told as a close
        /// that gave up. Turned red by a close that ends before its linger with its peer not ended,
        /// by one that waits past it for the peer's end, or by one that tells its loss as the
        /// peer's end (`StreamFlow::close_turn`).
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_whose_peer_never_ends_lets_go_at_its_linger() {
            use crate::session_drive::{CloseTurn, SessionDatagramLink};
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = carried(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
            let due_us = 5 + close_linger_us(&actions);
            assert_eq!(link.close_turn(5), CloseTurn::Reads { due_us });
            pipe(&link)
                .pieces
                .borrow_mut()
                .push_back(std::vec![3u8; 64]);
            assert_eq!(link.read_out_turn(due_us - 1), CloseTurn::Reads { due_us });
            assert!(
                pipe(&link).pieces.borrow().is_empty(),
                "what the peer sent was read"
            );
            assert_eq!(link.lost(), None);
            pipe(&link)
                .pieces
                .borrow_mut()
                .push_back(std::vec![4u8; 64]);
            assert_eq!(link.read_out_turn(due_us), CloseTurn::Ended);
            assert_eq!(
                link.lost(),
                Some(wz_session_core::link::LostCause::CloseExpired)
            );
            assert_eq!(
                pipe(&link).shutdowns.get(),
                1,
                "the sending half ended once"
            );
        }

        /// A close whose peer reads slowly, so that it ends its stream past the keep-alive interval
        /// the close waits for a stream that takes nothing, is read to that end within its
        /// linger: the link stands while its stack may still hold bytes for that peer, and the
        /// peer's end, not the interval, lets it go. The CONTROL is the turn at the interval,
        /// which still reads. Turned red by a close that lets go of its peer at the keep-alive
        /// interval once all is written, as one with no linger does, or by a session's link whose
        /// close does not linger (`StreamFlow::close_turn`).
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_reads_a_slow_peer_to_its_end_past_the_keep_alive_interval() {
            use crate::session_drive::{CloseTurn, SessionDatagramLink};
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = carried(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
            let due_us = 5 + close_linger_us(&actions);
            assert_eq!(link.close_turn(5), CloseTurn::Reads { due_us });
            assert!(
                pipe(&link).shut.get(),
                "the sending half ended behind the Close"
            );
            let interval_end_us = 5 + close_wait_us(&actions);
            assert_eq!(
                link.read_out_turn(interval_end_us),
                CloseTurn::Reads { due_us },
                "CONTROL: at the keep-alive interval the peer is still read"
            );
            assert_eq!(link.lost(), None, "the link stands while its peer reads");
            // The peer, having read everything and the Close, sends once more and ends its stream.
            pipe(&link)
                .pieces
                .borrow_mut()
                .push_back(std::vec![5u8; 24]);
            pipe(&link).ends.set(true);
            assert_eq!(link.read_out_turn(interval_end_us + 1), CloseTurn::Ended);
            assert!(
                pipe(&link).pieces.borrow().is_empty(),
                "read to the peer's end"
            );
            assert_eq!(
                link.lost(),
                Some(wz_session_core::link::LostCause::ClosedHere)
            );
            assert_eq!(
                pipe(&link).shutdowns.get(),
                1,
                "the sending half ended once"
            );
        }

        /// A link ended from outside the session machine whose peer never ends its stream returns
        /// once all is written, its socket unread, and the link's drop, which no reader is beside,
        /// waits for the peer's input a tick of its service at a time, for the linger and no
        /// longer. Turned red by a blocking close that reads its peer or waits for it
        /// (`StreamFlow::close`), by a drop that lets go of the socket with its peer unread, at the
        /// keep-alive interval, or that waits for the peer past the linger (`StreamFlow::read_out`).
        #[cfg(feature = "codec-close")]
        #[test]
        fn an_ended_links_drop_waits_for_its_peers_end_for_its_linger() {
            use crate::session_drive::SessionDatagramLink;
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = carried(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            let (waits, reads) = (pipe(&link).waits.clone(), pipe(&link).reads.clone());
            let (waited, read) = (waits.get(), reads.get());
            actions.end_link(wz_session_core::close_reason::CloseReason::Generic);
            assert_eq!(
                (waits.get(), reads.get()),
                (waited, read),
                "the close neither reads the peer nor waits for it"
            );
            assert!(
                pipe(&link).room_waits.borrow().is_empty(),
                "no wait for room"
            );
            assert_eq!(link.lost(), None, "the peer's end is its reader's to read");
            let ticks = close_linger_us(&actions) / crate::stream_link::SERVICE_WAIT_US;
            drop((actions, held));
            assert_eq!(
                u64::from(waits.get() - waited),
                ticks,
                "a wait for the peer's input at each tick of the close's linger"
            );
            assert!(reads.get() > read, "the drop read the peer");
        }

        /// Tells `link` a lease its peer said, and answers how long its close listens to that peer
        /// once the peer's stack has every byte: the whole of it.
        #[cfg(feature = "codec-close")]
        fn leased_us(link: &Heap, actions: &SessionHandle<Stopped, Heap, Shared>) -> u64 {
            const LEASE_MS: u64 = 4_000;
            wz_session_core::link::BoxedLinkDriver::set_lease(link, LEASE_MS);
            let quiet_us = LEASE_MS * 1_000;
            assert!(
                (close_wait_us(actions) + 1..close_linger_us(actions)).contains(&quiet_us),
                "PRECONDITION: past the interval of a KeepAlive and within the linger"
            );
            quiet_us
        }

        /// A link told that its close listens for nothing of its peer ends once the peer's stack has every
        /// byte, whatever lease the peer said. CONTROL: one told nothing listens for the lease. Turned red
        /// by a close that listens to either alike (`StreamState::listen_no_more`).
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_told_to_listen_no_more_ends_once_its_peers_stack_has_every_byte() {
            use crate::session_drive::{CloseTurn, SessionDatagramLink};
            for listens in [true, false] {
                let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
                let (actions, held) = carried(trying_link(), &runtime);
                // SAFETY: the copy is read while the link's parts, which hold its sink, live.
                let link = unsafe { held.pump().reference() };
                let leased_us = leased_us(&link, &actions);
                if !listens {
                    wz_session_core::link::BoxedLinkDriver::listen_no_more(&*link);
                }
                pipe(&link).acknowledged.set(true);
                actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
                let _ = link.close_turn(5);
                let turn = if listens {
                    CloseTurn::Reads {
                        due_us: 5 + leased_us,
                    }
                } else {
                    CloseTurn::Ended
                };
                assert_eq!(link.read_out_turn(5), turn, "listens: {listens}");
            }
        }

        /// A link told that its close listens for nothing of its peer waits for that peer as any other while
        /// it owes it something: a Close the stream had no room for is written once it has some, and
        /// while the peer's stack has yet to take it the link stands, each within the lease the peer said.
        /// The CONTROLs are the same close of a link told nothing, and the end once every byte is taken.
        /// Turned red by a link that is through with its peer before the peer's stack has every byte
        /// (`StreamFlow::done_by_us`), or by one that forgets the lease as it is told
        /// (`StreamState::listen_no_more`).
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_told_to_listen_no_more_gives_its_peer_what_it_owes_first() {
            use crate::session_drive::{CloseTurn, PeerCounts, SessionDatagramLink};
            use wz_session_core::link::LostCause;
            for (listens, room_comes) in
                [(true, true), (false, true), (true, false), (false, false)]
            {
                let case = std::format!("listens: {listens}, room comes: {room_comes}");
                let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
                let (actions, held) = carried(trying_link(), &runtime);
                // SAFETY: the copy is read while the link's parts, which hold its sink, live.
                let link = unsafe { held.pump().reference() };
                let due_us = 5 + leased_us(&link, &actions);
                if !listens {
                    wz_session_core::link::BoxedLinkDriver::listen_no_more(&*link);
                }
                pipe(&link).counts.set(Some(PeerCounts {
                    acked: 1,
                    came: 1,
                    held: 0,
                }));
                pipe(&link).takes.set(Some(0));
                actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
                assert_eq!(link.close_turn(5), CloseTurn::Owes { due_us }, "{case}");
                if !room_comes {
                    assert_eq!(
                        link.close_turn(due_us - 1),
                        CloseTurn::Owes { due_us },
                        "{case}"
                    );
                    assert_eq!(link.close_turn(due_us), CloseTurn::Ended, "{case}");
                    assert_eq!(link.lost(), Some(LostCause::CloseExpired), "{case}");
                    continue;
                }
                pipe(&link).takes.set(None);
                let _ = link.close_turn(5);
                let wire = pipe(&link).writes.borrow().concat();
                assert_eq!(
                    frames_of(&wire)
                        .last()
                        .and_then(|frame| frame.first())
                        .map(|head| head & 0x1f),
                    Some(wz_session_core::wire_const::T_MID_CLOSE),
                    "{case}: {wire:?}"
                );
                assert_eq!(link.read_out_turn(5), CloseTurn::Reads { due_us }, "{case}");
                assert_eq!(link.lost(), None, "{case}");
                pipe(&link).acknowledged.set(true);
                let through = match listens {
                    true => CloseTurn::Reads { due_us },
                    false => CloseTurn::Ended,
                };
                assert_eq!(link.read_out_turn(5), through, "{case}");
            }
        }

        /// A peer that never ends its stream holds the close, once its stack has every byte, for the
        /// lease it said and no longer: the reader's turn at that length lets go,
        /// the link ended in order. While the stack holds bytes for it the length does not begin, and
        /// the turn answers when it ends. The CONTROL is the turn a microsecond before, which waits.
        /// Turned red by a close that lets go of a peer once its stack has every byte, or waits for
        /// its end past its silence (`StreamFlow::done_by_us`), or counts the silence from
        /// before the acknowledgement.
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_lets_go_of_a_peer_that_was_silent_for_its_lease() {
            use crate::session_drive::{CloseTurn, SessionDatagramLink};
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = carried(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            let leased_us = leased_us(&link, &actions);
            actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
            let due_us = 5 + close_linger_us(&actions);
            assert_eq!(link.close_turn(5), CloseTurn::Reads { due_us });
            assert_eq!(link.read_out_turn(5), CloseTurn::Reads { due_us });
            assert_eq!(
                link.read_out_turn(1_005),
                CloseTurn::Reads { due_us },
                "the stack holds bytes for the peer"
            );
            pipe(&link).acknowledged.set(true);
            let quiet_from_us = 1_005 + leased_us;
            assert_eq!(
                link.read_out_turn(quiet_from_us - 1),
                CloseTurn::Reads {
                    due_us: quiet_from_us
                },
                "CONTROL: a live peer may speak still"
            );
            assert_eq!(link.lost(), None);
            assert_eq!(link.read_out_turn(quiet_from_us), CloseTurn::Ended);
            assert_eq!(
                link.lost(),
                Some(wz_session_core::link::LostCause::ClosedHere)
            );
        }

        /// A peer silent for a while as its close begins is waited for the rest of its lease alone, and
        /// one of which none is left is let go of at the reader's first turn. The CONTROLs are the peer
        /// that had said something unread, whose lease begins with the close, and the turn a
        /// microsecond before the rest is over, which waits.
        /// Turned red by a close that counts the silence from its first turn
        /// (`StreamState::silent_for`), or by one that leaves what the peer said unread unheard
        /// (`StreamFlow::silent_for`).
        #[cfg(all(feature = "codec-close", feature = "keeps-rest"))]
        #[test]
        fn a_close_waits_what_the_silence_before_it_left_of_the_lease() {
            use crate::session_drive::{CloseTurn, PeerCounts, SessionDatagramLink};
            for (silent_us, said, left_us) in [
                (1_000_000, false, 3_000_000),
                (4_000_000, false, 0),
                (9_000_000, false, 0),
                (1_000_000, true, 4_000_000),
            ] {
                let case = std::format!("silent for {silent_us}, said {said}");
                let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
                let (actions, held) = carried(trying_link(), &runtime);
                // SAFETY: the copy is read while the link's parts, which hold its sink, live.
                let link = unsafe { held.pump().reference() };
                assert_eq!(leased_us(&link, &actions), 4_000_000, "CONTROL");
                pipe(&link).counts.set(Some(PeerCounts {
                    acked: 1,
                    came: 1,
                    held: 0,
                }));
                pipe(&link).acknowledged.set(true);
                actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
                if said {
                    pipe(&link)
                        .pieces
                        .borrow_mut()
                        .push_back(std::vec![3u8; 64]);
                }
                SessionDatagramLink::silent_for(&*link, silent_us);
                let due_us = close_linger_us(&actions);
                assert_eq!(link.close_turn(0), CloseTurn::Reads { due_us }, "{case}");
                if left_us != 0 {
                    assert_eq!(
                        link.read_out_turn(0),
                        CloseTurn::Reads { due_us: left_us },
                        "{case}"
                    );
                    assert_eq!(
                        link.read_out_turn(left_us - 1),
                        CloseTurn::Reads { due_us: left_us },
                        "CONTROL {case}"
                    );
                }
                assert_eq!(link.read_out_turn(left_us), CloseTurn::Ended, "{case}");
            }
        }

        /// How long the stream took nothing as the session last looked is no count of the peer to the
        /// close that begins then, though the two numbers are equal: a peer the close is told nothing
        /// of has its lease from the first turn, and one told silent before it what that left of it.
        /// CONTROL: the look did leave its start, which the next look counts from. Turned red by a
        /// first turn that takes the number kept for the peer's last count, or by a close that
        /// begins by forgetting the count the silence was told with (`StreamState::begin_close`).
        #[cfg(all(feature = "codec-close", feature = "reader-never-waits"))]
        #[test]
        fn a_close_reads_no_look_at_what_the_stream_took_as_a_count_of_its_peer() {
            use crate::session_drive::{CloseTurn, PeerCounts, SessionDatagramLink};
            const LOOKED_MS: u32 = 1_000;
            for (silent_us, left_us) in [(None, 4_000_000), (Some(1_000_000), 3_000_000)] {
                let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
                let (actions, held) = carried(trying_link(), &runtime);
                // SAFETY: the copy is read while the link's parts, which hold its sink, live.
                let link = unsafe { held.pump().reference() };
                assert_eq!(leased_us(&link, &actions), 4_000_000, "CONTROL");
                pipe(&link).counts.set(Some(PeerCounts {
                    acked: LOOKED_MS - 1,
                    came: 1,
                    held: 0,
                }));
                pipe(&link).takes.set(Some(0));
                actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
                let looks = |now_ms| {
                    wz_session_core::link::BoxedLinkDriver::takes_nothing_ms(&*link, now_ms)
                };
                assert_eq!(looks(u64::from(LOOKED_MS)), 0, "the first look");
                assert_eq!(looks(u64::from(LOOKED_MS) + 700), 700, "CONTROL");
                if let Some(silent_us) = silent_us {
                    SessionDatagramLink::silent_for(&*link, silent_us);
                }
                let owes = CloseTurn::Owes { due_us: left_us };
                assert_eq!(link.close_turn(0), owes, "silent for {silent_us:?}");
                assert_eq!(link.close_turn(1_000), owes, "silent for {silent_us:?}");
            }
        }

        /// The silence of a peer that said no lease lets go of nothing: its close holds what the stack
        /// has for it, and a peer that has it all, to the linger, as nothing tells how long a live one
        /// is silent. The CONTROL is the turn a microsecond before the linger's end, which waits.
        /// Turned red by a lease never said read as one of no length (`StreamState::quiet_from_us`).
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_of_a_peer_that_said_no_lease_holds_to_its_linger() {
            use crate::session_drive::{CloseTurn, PeerCounts, SessionDatagramLink};
            for acknowledged in [false, true] {
                let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
                let (actions, held) = carried(trying_link(), &runtime);
                // SAFETY: the copy is read while the link's parts, which hold its sink, live.
                let link = unsafe { held.pump().reference() };
                wz_session_core::link::BoxedLinkDriver::set_lease(&*link, 0);
                pipe(&link).counts.set(Some(PeerCounts {
                    acked: 1,
                    came: 1,
                    held: 0,
                }));
                pipe(&link).acknowledged.set(acknowledged);
                actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
                let due_us = 5 + close_linger_us(&actions);
                assert_eq!(link.close_turn(5), CloseTurn::Reads { due_us });
                for now_us in [5, 1_000, due_us - 1] {
                    assert_eq!(
                        link.read_out_turn(now_us),
                        CloseTurn::Reads { due_us },
                        "acknowledged {acknowledged}, at {now_us}"
                    );
                }
                assert_eq!(link.read_out_turn(due_us), CloseTurn::Ended);
            }
        }

        /// A close that came to its linger with a living peer tells once what that peer's host had not
        /// acknowledged: how many bytes its stack counts, that nothing tells where the stack counts
        /// none or the stream holds them itself, and nothing where the host has every byte, though they
        /// were counted held a moment before. Turned red by a close that tells of a peer that did not
        /// end its stream whatever its host has, or by one told of twice
        /// (`StreamState::take_unacknowledged`).
        #[cfg(all(feature = "codec-close", feature = "link-loss-count"))]
        #[test]
        fn a_close_at_its_linger_tells_once_what_its_peers_host_did_not_acknowledge() {
            use crate::session_drive::{CloseTurn, PeerCounts, SessionDatagramLink};
            use wz_session_core::link::{BoxedLinkDriver, Unacknowledged};
            let held = |held| {
                Some(PeerCounts {
                    acked: 1,
                    came: 1,
                    held,
                })
            };
            let untold = Unacknowledged {
                bytes: 0,
                untold: true,
            };
            let counted = Unacknowledged {
                bytes: 7,
                untold: false,
            };
            for (undelivered, acknowledged, counts, left) in [
                (0, true, held(0), Unacknowledged::NONE),
                (0, true, held(7), Unacknowledged::NONE),
                (0, false, held(7), counted),
                (0, false, None, untold),
                (u32::MAX, true, None, untold),
            ] {
                let case = std::format!("{undelivered}, {acknowledged}, {counts:?}");
                let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
                let (actions, parts) = carried(trying_link(), &runtime);
                // SAFETY: the copy is read while the link's parts, which hold its sink, live.
                let link = unsafe { parts.pump().reference() };
                BoxedLinkDriver::set_lease(&*link, 0);
                pipe(&link).counts.set(counts);
                pipe(&link).acknowledged.set(acknowledged);
                pipe(&link).undelivered.set(undelivered);
                actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
                let due_us = 5 + close_linger_us(&actions);
                assert_ne!(link.close_turn(5), CloseTurn::Ended, "CONTROL {case}");
                let take = || BoxedLinkDriver::take_unacknowledged(&*link);
                assert_eq!(take(), Unacknowledged::NONE, "before its end: {case}");
                assert_eq!(link.read_out_turn(due_us), CloseTurn::Ended, "{case}");
                assert_eq!(take(), left, "{case}");
                assert_eq!(take(), Unacknowledged::NONE, "told once: {case}");
            }
        }

        /// A peer whose stack has every byte and which still speaks is a live one that has not read
        /// the Close: each byte of it has the close listen anew, so one that speaks within its lease
        /// each time holds it to its linger, and one that ends its stream meanwhile lets it go
        /// at once. Turned red by a close that lets go of a peer once its stack has every byte, or
        /// that counts its silence from its first turn (`StreamState::quiet_from_us`), whose next
        /// byte is answered with a reset that takes from a Windows program what it had not read.
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_reads_on_a_peer_that_speaks_with_every_byte_in_its_stack() {
            use crate::session_drive::{CloseTurn, SessionDatagramLink};
            use wz_session_core::link::LostCause;

            for ends in [true, false] {
                let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
                let (actions, held) = carried(trying_link(), &runtime);
                // SAFETY: the copy is read while the link's parts, which hold its sink, live.
                let link = unsafe { held.pump().reference() };
                let step_us = leased_us(&link, &actions) - 1;
                actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
                let due_us = 5 + close_linger_us(&actions);
                assert_eq!(link.close_turn(5), CloseTurn::Reads { due_us });
                pipe(&link).acknowledged.set(true);
                let mut now_us = 5;
                while now_us < due_us {
                    pipe(&link)
                        .pieces
                        .borrow_mut()
                        .push_back(std::vec![3u8; 64]);
                    assert_eq!(
                        link.read_out_turn(now_us),
                        CloseTurn::Reads {
                            due_us: due_us.min(now_us + step_us + 1)
                        },
                        "ends {ends}, at {now_us}"
                    );
                    assert!(
                        pipe(&link).pieces.borrow().is_empty(),
                        "what the peer sent was read"
                    );
                    now_us += step_us;
                }
                pipe(&link).ends.set(ends);
                let (last_us, lost) = if ends {
                    (due_us - 1, LostCause::ClosedHere)
                } else {
                    (due_us, LostCause::CloseExpired)
                };
                pipe(&link)
                    .pieces
                    .borrow_mut()
                    .push_back(std::vec![4u8; 64]);
                assert_eq!(link.read_out_turn(last_us), CloseTurn::Ended, "ends {ends}");
                assert_eq!(link.lost(), Some(lost), "ends {ends}");
            }
        }

        /// The drop of an ended link whose peer has every byte and never ends its stream waits for
        /// it for the lease the peer said, a tick of its service at a time. Turned red by a
        /// drop that lets go of such a peer at once, or waits for its end past its silence
        /// (`StreamFlow::read_out`).
        #[cfg(feature = "codec-close")]
        #[test]
        fn an_ended_links_drop_listens_to_a_peer_that_has_every_byte_for_its_lease() {
            use crate::session_drive::SessionDatagramLink;
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = carried(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            let (waits, reads) = (pipe(&link).waits.clone(), pipe(&link).reads.clone());
            let ticks = leased_us(&link, &actions) / crate::stream_link::SERVICE_WAIT_US;
            actions.end_link(wz_session_core::close_reason::CloseReason::Generic);
            assert_eq!(link.lost(), None, "CONTROL: the peer is left to the drop");
            pipe(&link).acknowledged.set(true);
            let (waited, read) = (waits.get(), reads.get());
            drop((actions, held));
            assert_eq!(
                u64::from(waits.get() - waited),
                ticks,
                "a wait for the peer's input at each tick of its silence"
            );
            assert!(reads.get() > read, "the drop read what had arrived");
        }

        /// A close made while the link's own receive runs, which holds the right to read its
        /// socket, reads nothing of the socket and leaves the peer's end to that receive's caller,
        /// whose turn reads it out once the receive returned. The CONTROL is the receive, which
        /// hands its batch over. Turned red by a close that reads the socket beside the receive
        /// (`StreamFlow::close_turn`), or by a reader's turn that reads it with the right lent
        /// (`StreamFlow::read_out_turn`).
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_beside_a_receive_reads_nothing_of_the_socket() {
            use crate::session_drive::{CloseTurn, SessionDatagramLink};
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = established(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            pipe(&link)
                .pieces
                .borrow_mut()
                .extend([super::batch(b"batch"), std::vec![9u8; 30]]);
            let due_us = 5 + close_linger_us(&actions);
            let mut handed = 0;
            link.recv_with(&mut |_| {
                handed += 1;
                let reads = pipe(&link).reads.get();
                actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
                assert_eq!(link.close_turn(5), CloseTurn::Reads { due_us });
                assert_eq!(link.read_out_turn(5), CloseTurn::Held);
                assert_eq!(pipe(&link).reads.get(), reads, "no read beside the receive");
                assert_eq!(pipe(&link).pieces.borrow().len(), 1, "nor a piece taken");
            });
            assert_eq!(handed, 1, "CONTROL: the receive handed its batch over");
            pipe(&link).ends.set(true);
            assert_eq!(link.read_out_turn(6), CloseTurn::Ended);
            assert!(
                pipe(&link).pieces.borrow().is_empty(),
                "read to the peer's end"
            );
        }

        /// A link its session's machine lets go of, as it does once its lease of the peer ran out,
        /// is closed without a wait for the peer's end: the step is made on the thread that reads
        /// the session's other links, and a peer that fell silent never ends its stream. What the
        /// peer had sent by then is left to the link's drop, and the stream's sending half is
        /// ended. The CONTROL is the same link ended by its holder
        /// (`SessionLinkActions::end_link`), which leaves that end to the link's reader for the
        /// whole linger. A link ended beside the session's others
        /// (`SessionLinkActions::end_link_beside_others`) is closed as the machine closes it. Turned
        /// red by either close that lingers (`SessionLinkActions::carry_link_intents`,
        /// `StreamFlow::close`), that reads the socket, or that tells its loss as a close that
        /// gave up.
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_link_its_machine_lets_go_of_waits_for_no_end_of_its_peer() {
            use crate::session_drive::SessionDatagramLink;
            use crate::session_runtime::SessionEntropy;
            use wz_session_core::drive::{new_session_engine, step_session};
            use wz_session_core::session_fsm_unicast::SessionFsmUnicastEvent as E;

            struct Sevens;
            impl wz_session_core::entropy::EntropySource for Sevens {
                fn try_fill_bytes(
                    &mut self,
                    buf: &mut [u8],
                ) -> Result<(), wz_session_core::entropy::EntropyUnavailable> {
                    buf.fill(7);
                    Ok(())
                }
            }

            let held_open = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (control, control_held) = carried(trying_link(), &held_open);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let control_link = unsafe { control_held.pump().reference() };
            control.end_link(wz_session_core::close_reason::CloseReason::Generic);
            assert_eq!(
                control_link.lost(),
                None,
                "CONTROL: a link its holder ends is left to its reader for the linger"
            );

            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = carried(trying_link(), &runtime);
            // SAFETY: as above.
            let link = unsafe { held.pump().reference() };
            let mut engine = new_session_engine::<CoopRuntime<Stopped, Heap, Shared>, _>(
                &actions,
                SessionEntropy::try_new(Sevens).expect("the heap has room"),
            );
            engine.initialize().unwrap_or_else(|never| match never {});
            step_session(
                &mut engine,
                E::OutboundStart,
                &mut wz_session_core::driver_loop::Unread,
            );
            assert_eq!(link.lost(), None, "CONTROL: the link stands");
            pipe(&link)
                .pieces
                .borrow_mut()
                .push_back(std::vec![7u8; 40]);
            let waits = pipe(&link).waits.get();
            let reads = pipe(&link).reads.get();
            step_session(
                &mut engine,
                E::LinkLost,
                &mut wz_session_core::driver_loop::Unread,
            );
            assert!(engine.is_in_final_state(), "the machine let go of its link");
            assert_eq!(
                pipe(&link).waits.get(),
                waits,
                "no wait for the peer's input"
            );
            assert!(pipe(&link).shut.get(), "the sending half ended");
            assert_eq!(
                pipe(&link).reads.get(),
                reads,
                "what the peer had sent is the drop's to read"
            );
            assert_eq!(
                link.lost(),
                Some(wz_session_core::link::LostCause::ClosedHere),
                "a close that waits for no end gives up on none"
            );

            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (beside, held) = carried(trying_link(), &runtime);
            // SAFETY: as above.
            let link = unsafe { held.pump().reference() };
            let waits = pipe(&link).waits.get();
            beside.end_link_beside_others(wz_session_core::close_reason::CloseReason::Generic);
            assert_eq!(
                pipe(&link).waits.get(),
                waits,
                "nor is the peer waited for by the end of one link among others"
            );
            let wire = pipe(&link).writes.borrow().concat();
            assert_eq!(
                frames_of(&wire)
                    .last()
                    .and_then(|frame| frame.first())
                    .map(|header| header & 0x1f),
                Some(wz_session_core::wire_const::T_MID_CLOSE),
                "its Close was written: {wire:?}"
            );
            assert_eq!(
                link.lost(),
                Some(wz_session_core::link::LostCause::ClosedHere)
            );
        }

        /// A link closed beside the session's others whose stream says itself when its peer has
        /// every byte (`StreamSocket::delivered`) waits for that its close's wait and not its
        /// linger, and then gives up. The CONTROL is the same link ended by its holder, which waits
        /// for the linger. Turned red by a close that waits for the delivery as long as one that
        /// lingers (`StreamFlow::close`).
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_link_closed_beside_others_waits_for_its_delivery_one_close_wait() {
            use crate::session_drive::{CloseClock, SessionDatagramLink};
            use wz_session_core::close_reason::CloseReason;

            let lingering = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (control, control_held) = carried(trying_link(), &lingering);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let control_link = unsafe { control_held.pump().reference() };
            pipe(&control_link).undelivered.set(u32::MAX);
            control.end_link(CloseReason::Generic);
            assert_eq!(
                pipe(&control_link).room_waits.borrow().len() as u64,
                close_linger_us(&control) / CloseClock::TICK_US,
                "CONTROL: a link its holder ends waits for the delivery for the whole linger"
            );

            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = carried(trying_link(), &runtime);
            // SAFETY: as above.
            let link = unsafe { held.pump().reference() };
            pipe(&link).undelivered.set(u32::MAX);
            actions.end_link_beside_others(CloseReason::Generic);
            assert_eq!(
                pipe(&link).room_waits.borrow().len() as u64,
                close_wait_us(&actions) / CloseClock::TICK_US,
                "the delivery is waited for one close's wait"
            );
            assert_eq!(pipe(&link).shutdowns.get(), 1, "the sending half ended");
            assert_eq!(
                link.lost(),
                Some(wz_session_core::link::LostCause::CloseExpired),
                "the link gave up on its delivery"
            );
        }

        /// A link's own close goes by the time its stack says its waits took: one whose stack answers
        /// room after a tenth of a tick each time, its peer never told to have every byte, waits ten
        /// times as often, for its linger all the same. Turned red by a close that counts such a wait
        /// a tick (`StreamFlow::close`), which gives up on its peer in a tenth of its linger.
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_whose_waits_room_ends_early_lasts_its_linger() {
            use crate::session_drive::CloseClock;
            const TOOK_US: u64 = CloseClock::TICK_US / 10;
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = carried(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            pipe(&link).undelivered.set(u32::MAX);
            pipe(&link).room_took_us.set(TOOK_US);
            actions.end_link(wz_session_core::close_reason::CloseReason::Generic);
            assert_eq!(
                pipe(&link).room_waits.borrow().len() as u64 * TOOK_US,
                close_linger_us(&actions),
                "the time its waits took in all"
            );
        }

        /// A close over a stream whose stack resets nothing over unread input
        /// (`StreamSocket::CLOSE_WITH_UNREAD_RESETS`) lets go of the link once its peer has
        /// every byte: what the peer still sends is left unread, and neither the close's turn nor
        /// the end that drains the link waits for it. The CONTROL is the stream that resets, whose
        /// close holds on to read its peer. Turned red by a close that reads its peer, or waits
        /// for its input, whatever its stream says (`StreamFlow::close_turn`,
        /// `StreamFlow::close`).
        #[cfg(feature = "codec-close")]
        #[test]
        fn a_close_over_a_stream_that_resets_nothing_lets_go_with_its_peer_unread() {
            use crate::session_drive::{CloseTurn, SessionDatagramLink};
            let resetting = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (control, control_held) = carried(trying_link(), &resetting);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let control_link = unsafe { control_held.pump().reference() };
            control.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
            pipe(&control_link)
                .pieces
                .borrow_mut()
                .push_back(std::vec![7u8; 40]);
            assert_ne!(
                control_link.close_turn(5),
                CloseTurn::Ended,
                "CONTROL: a stream that resets is read to its peer's end"
            );

            let unresetting = |runtime: &CoopRuntime<Stopped>| {
                let link = crate::link_cells::CellRc::try_boxed(Heap::from(
                    StreamFlow::with_buffers(
                        Pipe::<true, false>::default(),
                        STREAM_RX_CAPACITY,
                        TxRegion::heap(4, 2048),
                    )
                    .expect("the place holds the socket's type"),
                ))
                .expect("the heap has room");
                carried(link, runtime)
            };
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = unresetting(&runtime);
            // SAFETY: as above.
            let link = unsafe { held.pump().reference() };
            actions.tell_link_end(wz_session_core::close_reason::CloseReason::Generic);
            pipe(&link)
                .pieces
                .borrow_mut()
                .push_back(std::vec![7u8; 40]);
            let reads = pipe(&link).reads.get();
            assert_eq!(link.close_turn(5), CloseTurn::Ended);
            assert!(pipe(&link).shut.get(), "the sending half ended");
            assert_eq!(
                pipe(&link).pieces.borrow().len(),
                1,
                "what the peer sends is left unread"
            );
            assert_eq!(pipe(&link).reads.get(), reads, "no read at the close");
            assert_eq!(
                link.lost(),
                Some(wz_session_core::link::LostCause::ClosedHere)
            );

            let drained = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = unresetting(&drained);
            // SAFETY: as above.
            let link = unsafe { held.pump().reference() };
            let waits = pipe(&link).waits.get();
            actions.end_link(wz_session_core::close_reason::CloseReason::Generic);
            assert_eq!(
                pipe(&link).waits.get(),
                waits,
                "no wait for the peer's input"
            );
            assert_eq!(
                link.lost(),
                Some(wz_session_core::link::LostCause::ClosedHere)
            );
        }

        /// A lean message sent while the stream owes the rest of an earlier one, behind a
        /// KeepAlive that owed message answers, is not lost: it is published behind the earlier
        /// one and leaves once the stream takes the rest, no KeepAlive written. The CONTROL is the
        /// wire before the stream takes more, which holds neither message whole. Turned red by a
        /// lean message lost behind the owed one, or a KeepAlive written behind it.
        #[cfg(all(feature = "transport-lowlatency", feature = "transport-keepalive"))]
        #[test]
        fn a_lean_message_behind_an_answered_keep_alive_is_not_lost() {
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
            let _ = actions.send_keep_alive(&mut wz_session_core::driver_loop::Unread);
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
            let has =
                |wire: &[u8], what: &[u8]| wire.windows(what.len()).any(|bytes| bytes == what);
            let control = pipe(&link).writes.borrow().concat();
            assert!(!has(&control, b"home/first"), "CONTROL: {control:?}");
            assert!(!has(&control, b"home/second"), "CONTROL: {control:?}");
            pipe(&link).takes.set(None);
            crate::session_drive::SessionDatagramLink::service(&*link);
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
        /// the first bytes of a data frame and no more since: behind the owed frame an express
        /// message of the more urgent DataHigh conduit (`home/express`), which waits in the link,
        /// and then a blocking message for each key of `window` in the Data conduit's open window.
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
            send_blocking(actions, "home/express", b"B", true, Priority::DataHigh);
            for key in window {
                send_blocking(actions, key, b"B", false, Priority::Data);
            }
        }

        /// A reliable message of `payload` on `key` that may not be dropped, sent on `priority`.
        #[cfg(all(
            feature = "transport-batching",
            feature = "transport-qos",
            feature = "transport-keepalive"
        ))]
        fn send_blocking(
            actions: &SessionHandle<Stopped, Heap, Shared>,
            key: &str,
            payload: &[u8],
            express: bool,
            priority: Priority,
        ) {
            let mut push = wz_session_core::push_build::build_push_literal(key, payload)
                .expect("a literal Put encodes");
            wz_session_core::declare_ext_qos::set_push_qos(
                &mut push,
                QosLevel::DEFAULT
                    .with_congestion(CongestionControl::Block)
                    .with_express(express),
            )
            .expect("a message's extension chain takes its QoS");
            actions
                .send_network_message_qos(
                    wz_session_core::network_message::NetworkMessage::Push(alloc::boxed::Box::new(
                        push,
                    )),
                    true,
                    express,
                    priority,
                )
                .expect("the message is handed over");
        }

        /// A window's batch flushed while the stream owes the rest of a frame and another frame
        /// waits behind it is not lost: the batch is published in the link's ring behind what is
        /// before it, and leaves behind the frame that waited. The CONTROL is the wire before the
        /// flush, which holds none of the window's message. Turned red by a link that answers the
        /// flushed batch with no room (`NoRoom`) and drops it.
        #[cfg(all(
            feature = "transport-batching",
            feature = "transport-qos",
            feature = "transport-keepalive"
        ))]
        #[test]
        fn a_window_flushed_behind_a_waiting_frame_waits_for_the_stream() {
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

        /// An express message behind an owed frame leaves once the stream takes bytes, whatever the
        /// window of a less urgent conduit holds open, and the window's message is not lost: it is on
        /// the wire once the window is flushed. The CONTROL is the wire before the stream takes more,
        /// which holds neither. Turned red by an express send that leaves the batch lent before its
        /// own open (`TxRoute::send_batches_before` left out), or a link that answers the
        /// flushed batch with no room and drops it.
        #[cfg(all(
            feature = "transport-batching",
            feature = "transport-qos",
            feature = "transport-keepalive"
        ))]
        #[test]
        fn an_express_message_waits_for_no_window_of_a_less_urgent_conduit() {
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = owned(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            window_behind_a_waiting_frame(&actions, &link, &["home/second"]);
            send_blocking(&actions, "home/urgent", b"B", true, Priority::DataHigh);
            assert!(
                !written(&link, b"home/second") && !written(&link, b"home/urgent"),
                "CONTROL: both behind the owed frame"
            );
            pipe(&link).takes.set(None);
            crate::session_drive::SessionDatagramLink::service(&*link);
            assert!(
                written(&link, b"home/urgent"),
                "the express message waits for the window"
            );
            actions.batch_flush().expect("the window is flushed");
            crate::session_drive::SessionDatagramLink::service(&*link);
            assert!(
                written(&link, b"home/second"),
                "the window's message is lost"
            );
            assert!(!actions.take_congestion_close(), "nothing closes");
        }

        /// Whether `bytes` are among what the stream of `link` took.
        #[cfg(all(
            feature = "transport-batching",
            feature = "transport-qos",
            feature = "transport-keepalive"
        ))]
        fn written(link: &Heap, bytes: &[u8]) -> bool {
            let wire = pipe(link).writes.borrow().concat();
            wire.windows(bytes.len()).any(|at| at == bytes)
        }

        /// A session with a conduit for each priority, its window open and holding a message of the
        /// Data conduit (`home/window`), over a stream that takes everything.
        #[cfg(all(
            feature = "transport-batching",
            feature = "transport-qos",
            feature = "transport-keepalive"
        ))]
        fn holding_a_data_window(actions: &SessionHandle<Stopped, Heap, Shared>) {
            assert!(
                actions.set_qos_offer(true),
                "the session carries a conduit for each priority"
            );
            actions.enter_established();
            actions.batch_start().expect("a window opens");
            send_blocking(actions, "home/window", b"B", false, Priority::Data);
        }

        /// A batch of the DataHigh conduit a window filled leaves as the message that did not fit it
        /// is sent, whatever the Data conduit's window holds open before it. The CONTROLs are the
        /// wire before the batch is full, which holds nothing of the window, and the message that did
        /// not fit, which the window holds. Turned red by an overflow that leaves the batch lent
        /// before its own open (`PlaceWire::filled` not told of the batch that left).
        #[cfg(all(
            feature = "transport-batching",
            feature = "transport-qos",
            feature = "transport-keepalive"
        ))]
        #[test]
        fn a_full_batch_waits_for_no_window_of_a_less_urgent_conduit() {
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let (actions, held) = owned(trying_link(), &runtime);
            // SAFETY: the copy is read while the link's parts, which hold its sink, live.
            let link = unsafe { held.pump().reference() };
            holding_a_data_window(&actions);
            // One such message fits the session's batch and two do not.
            let payload = [0x5a; 600];
            send_blocking(&actions, "home/high0", &payload, false, Priority::DataHigh);
            assert!(
                !written(&link, b"home/window") && !written(&link, b"home/high0"),
                "CONTROL: both in the window"
            );
            send_blocking(&actions, "home/high1", &payload, false, Priority::DataHigh);
            crate::session_drive::SessionDatagramLink::service(&*link);
            assert!(
                written(&link, b"home/high0"),
                "the full batch waits for the window"
            );
            assert!(
                !written(&link, b"home/high1"),
                "CONTROL: the window is still open"
            );
        }

        /// Two sessions on one thread, each over a stream its peer does not read while the other
        /// runs, so that neither reads what the other writes: each flushes a window behind a frame
        /// that waits, one after the other, and neither waits: each flush returns at once with its
        /// window published in its link's ring, nothing of it written, the stream asked for no
        /// wait, and the link standing. Turned red by a flush that waits for the stream, which on
        /// one thread waits out the other end's whole lease and ends its link.
        #[cfg(all(
            feature = "transport-batching",
            feature = "transport-qos",
            feature = "transport-keepalive"
        ))]
        #[test]
        fn two_ends_that_read_each_other_not_flush_without_waiting() {
            let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
            let ends = [
                owned(trying_link(), &runtime),
                owned(trying_link(), &runtime),
            ];
            let window = ["home/w0", "home/w1", "home/w2", "home/w3"];
            for (actions, held) in &ends {
                // SAFETY: the copy is read while the link's parts, which hold its sink, live.
                let link = unsafe { held.pump().reference() };
                window_behind_a_waiting_frame(actions, &link, &window);
            }
            for (actions, held) in &ends {
                // SAFETY: as above.
                let link = unsafe { held.pump().reference() };
                actions.batch_flush().expect("the flush returns");
                let LinkBody::Flow(flow) = &*link else {
                    panic!("the test's link is made over a stream");
                };
                assert_eq!(flow.lost(), None, "the link stands");
                assert!(
                    pipe(&link)
                        .room_waits
                        .borrow()
                        .iter()
                        .all(|&wait| wait == 0),
                    "nothing waited for the stream: {:?}",
                    pipe(&link).room_waits.borrow()
                );
                let wire = pipe(&link).writes.borrow().concat();
                assert!(
                    !wire.windows(7).any(|bytes| bytes == b"home/w0"),
                    "nothing of the window reached the stream: {wire:?}"
                );
                assert!(!actions.take_congestion_close(), "nothing closes");
            }
        }

        /// A blocking message of another conduit sent while the stream still owes a frame is
        /// published in the link's ring behind it, not begun: once the stream takes the owed frame,
        /// the link's own step writes the message whole behind it, the drive's offer of what the
        /// conduits keep adds nothing, and nothing closes. Turned red by a link that begins a frame
        /// behind one it owes, or one that refuses the message for the place to keep.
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
            assert_eq!(
                pipe(&link).writes.borrow().len(),
                2,
                "the owed frame, then the message"
            );
            assert!(has(&pipe(&link).writes.borrow()[0], b"home/first"));
            actions.offer_kept();
            let writes = pipe(&link).writes.borrow();
            assert_eq!(writes.len(), 2, "the message, once");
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

        type Heap = LinkBody<crate::erased_socket::OneStream<Pipe>>;

        /// What the test's pipe under `link`, made as a stream, recorded.
        fn pipe(link: &Heap) -> &super::PipeState {
            match link {
                LinkBody::Flow(flow) => flow.pipe(),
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
            let link = crate::link_cells::CellRc::try_boxed(Heap::from(
                StreamFlow::with_buffers(
                    Pipe::<false>::default(),
                    STREAM_RX_CAPACITY,
                    TxRegion::heap(4, 2048),
                )
                .expect("the place holds the socket's type"),
            ))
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

    /// The send half two threads reach, every schedule of them run by the model checker.
    #[cfg(feature = "model")]
    mod searches {
        use super::*;
        use wz_host_sync::model::{check, scope};

        /// A reader's turn beside the question, the Close and the close's first turn of another thread
        /// takes no byte of the answer as one it passes over: before that turn it finds no close under
        /// way, and from it on it is told what was asked. The CONTROL is the turn that says it, which
        /// hears the answer in every order. Turned red by a reader's turn that reads the link's mark
        /// ahead of the send half's hold and the close's due under it (`StreamFlow::close_turn_by`).
        #[cfg(wz_close_asks)]
        #[test]
        fn a_reader_beside_the_question_passes_over_no_answer() {
            /// The link, handed to the thread that reads it.
            struct Read<'a>(&'a Trying);

            // SAFETY: the two threads reach the link's words under the half's hold, which is atomic, and
            // the pipe's own between the points the search moves from one thread to the other at.
            unsafe impl Send for Read<'_> {}

            impl<'a> Read<'a> {
                fn link(self) -> &'a Trying {
                    self.0
                }
            }

            check(|| {
                let (_, asked, answer) = question();
                let link = waiting();
                let turn = scope(|threads| {
                    let read = Read(&link);
                    let reader = threads.spawn(move || read.link().read_out_turn(6));
                    assert_eq!(link.tx_last(&asked), LinkSendOutcome::Sent);
                    queue(&link, &batch(&answer.bytes()));
                    assert_eq!(link.tx_last(&CLOSE), LinkSendOutcome::Sent);
                    let _ = link.close_turn(5);
                    reader.join()
                });
                assert!(
                    matches!(turn, CloseTurn::Ended | CloseTurn::Asks),
                    "{turn:?}"
                );
                let hears = CloseAsks::Hears(&answer);
                assert_eq!(link.asking_turn(hears, 7), CloseTurn::Ended, "CONTROL");
            });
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
            /// The link, handed to the thread that asks it.
            struct Asked<'a>(&'a Trying);

            // SAFETY: while the asking thread runs, the scenario's thread reaches nothing of the link
            // but the half's hold, which is atomic, and it joins that thread before it reads the link.
            unsafe impl Send for Asked<'_> {}

            impl<'a> Asked<'a> {
                fn link(self) -> &'a Trying {
                    self.0
                }
            }

            check(|| {
                let drop_wait = RoomWait::Drop { wait_us: 1_000 };
                let link = trying();
                assert_eq!(
                    link.wait_for_room(Priority::DEFAULT, drop_wait),
                    RoomAnswer::at_once(LinkRoom::Free),
                    "CONTROL: the half free"
                );
                let service = link.tx.hold();
                let answer = scope(|threads| {
                    let asked = Asked(&link);
                    let asker = threads.spawn(move || {
                        let link = asked.link();
                        link.wait_for_room(Priority::DEFAULT, drop_wait)
                    });
                    drop(service);
                    asker.join()
                });
                assert_eq!(
                    answer,
                    RoomAnswer::at_once(LinkRoom::Free),
                    "room once let go, and no answer before"
                );
                assert!(
                    link.pipe().room_waits.borrow().is_empty(),
                    "the stream was never asked"
                );
            });
        }
    }
}
