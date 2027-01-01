// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A platform's socket with its type kept at the edge: the socket held by value in a place
//! beside the rank of its type among the place's, whose calls ([`SocketOps`]) are made from its
//! trait (`DatagramSocket` or `StreamSocket`). A link written over [`ErasedSocket`] is one body
//! for every socket of every platform, and each of its system calls is a match over the rank whose
//! arm calls the type's own method directly, where zenoh-pico's link reaches its platform through
//! the function pointers of its link value
//! (`vendor/zenoh-pico/include/zenoh-pico/link/link.h` @ `typedef struct _z_link_t {`): no table
//! of pointers is laid in the image, so a loader relocates none, and there is no box.
//!
//! The unsafe code of the erasure is this module's alone: the socket is written into its place
//! once, read as its own type only by the calls of the type at its rank, and dropped once, by
//! them. A socket larger than the place, or aligned past it, does not compile.
//!
//! The place is a type, `P`, of which no value is ever made: its size and alignment are the room
//! the socket is held in. It is the composer's to state, from the sockets it composes, because only
//! the composer names them: a stack of a platform's links holds a datagram socket, the streams its
//! dial opens and the secure channels its `tls/` dial opens, and no crate below it can name the
//! last. A composer states its place as the union of the sockets it composes ([`OneOf`]), so the
//! place is exactly as long as the longest of them and as aligned as the most aligned, on every
//! target and in every build: a build without a secure channel reserves no room for one, and a
//! socket added to the composition widens the place by construction. A link and every type that
//! holds one name the place they were composed with, so links that share one body of their
//! drivers (a build's host stacks and its program's transport) state one place for all of them.
//!
//! The match has one arm where the build holds one type: a place also states, for each flow, the
//! one socket type it holds there where it holds one ([`PlacedSockets`]), as the place of a stack
//! of one datagram socket and one stream does ([`StackSockets`]). A holder of that flow's socket
//! ([`Side`]) then reads the socket as its type with no rank read: each call is the socket's own
//! method, which the compiler inlines. The calls mean the same in both forms; only how many arms
//! reach them differs. A holder of either flow (a link that may be of both) is read only through
//! the view of its socket's flow (`ErasedSocket::as_side`), whose match holds that flow's types
//! alone.

#[cfg(target_has_atomic = "8")]
use crate::atomic::AtomicBool;
use core::any::TypeId;
use core::cell::{Cell, UnsafeCell};
use core::ffi::c_int;
use core::marker::PhantomData;
use core::mem::MaybeUninit;
#[cfg(feature = "link-interfaces")]
use core::net::IpAddr;
use core::net::SocketAddr;

use wz_session_core::byte_cells::CellFlag;
use wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES;
use wz_session_core::link::{LinkCauseKind, LostCause};
#[cfg(feature = "quic")]
use wz_session_core::qos::Priority;
use wz_session_core::session_init_params::{TcpConnection, TcpLinkMtu};

use crate::datagram_loss::DatagramLoss;
use crate::read_right::ReadRight;
#[cfg(feature = "serial")]
use crate::serial_link::SerialDevice;
use crate::session_drive::PostedRead;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::session_drive::WaitOn;
#[cfg(feature = "placed-reads")]
use crate::stream_link::HeldInput;
#[cfg(wz_waits_in_call)]
use crate::stream_link::WriteWake;
use crate::stream_link::{NoStream, StreamEnds, StreamSocket};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::udp_link::datagram_fits;
use crate::udp_link::{DatagramSocket, NoDatagram, OnDatagram, Received};

/// The memory an [`ErasedSocket`] holds its socket in, as its table's calls name it: the bytes of
/// its place, of no stated length, written through a shared reference as a socket's own cells are.
pub type SocketPlace = UnsafeCell<[MaybeUninit<u8>]>;

/// The place of a socket of either place: as long as the longer and as aligned as the more
/// aligned, which a composer nests to state the place of every socket it composes
/// (`OneOf<A, OneOf<B, C>>`), each leaf a place of its own ([`OneStream`], [`OneDatagram`],
/// a serial line's `OneLine`, a stack's [`StackSockets`]), whose types it ranks after `A`'s.
/// Never made: [`ErasedSocket`] reads only its layout.
pub union OneOf<A, B> {
    _a: core::mem::ManuallyDrop<A>,
    _b: core::mem::ManuallyDrop<B>,
}

/// Whether a composition carries sockets of one flow, said as a type so that what a link keeps for
/// that flow is laid out only where the flow is carried ([`Self::Hold`]): [`Present`] or
/// [`Absent`]. A socket type says it of itself (`DatagramSocket::Carried`,
/// `StreamSocket::Carried`) and a place of the sockets it composes ([`PlacedSockets`]).
pub trait Carry: 'static {
    /// Whether the flow is carried.
    const IS: bool;
    /// What a link keeps of the flow, `T`, where the flow is carried; where it is not, a type of
    /// no value and no size ([`Gone`]), which an enum lays out as no variant at all, so a link
    /// over a place of one flow holds that flow's state alone, with no tag.
    type Hold<T>;
    /// Carried where this flow or `B` is.
    type Or<B: Carry>: Carry;
    /// `value` held, where the flow is carried; `None` where it is not, and only there.
    fn hold<T>(value: T) -> Option<Self::Hold<T>>;
    /// What `held` holds.
    fn held<T>(held: &Self::Hold<T>) -> &T;
    /// What `held` holds, to change.
    fn held_mut<T>(held: &mut Self::Hold<T>) -> &mut T;
}

/// A flow that is carried.
pub enum Present {}

/// A flow that is not carried.
pub enum Absent {}

/// What a link keeps of a flow its place does not carry: no value of it can be made.
pub enum Gone {}

impl Carry for Present {
    const IS: bool = true;
    type Hold<T> = T;
    type Or<B: Carry> = Present;

    #[inline(always)]
    fn hold<T>(value: T) -> Option<T> {
        Some(value)
    }

    #[inline(always)]
    fn held<T>(held: &T) -> &T {
        held
    }

    #[inline(always)]
    fn held_mut<T>(held: &mut T) -> &mut T {
        held
    }
}

impl Carry for Absent {
    const IS: bool = false;
    type Hold<T> = Gone;
    type Or<B: Carry> = B;

    #[inline(always)]
    fn hold<T>(_value: T) -> Option<Gone> {
        None
    }

    #[inline(always)]
    fn held<T>(held: &Gone) -> &T {
        match *held {}
    }

    #[inline(always)]
    fn held_mut<T>(held: &mut Gone) -> &mut T {
        match *held {}
    }
}

/// What a place states of the sockets held in it beyond its layout: the socket types it holds,
/// each at a rank of its own, and for each flow the one socket type it holds there, where it holds
/// one. A holder keeps its socket's rank ([`ErasedSocket`]) and each of its calls is the call of
/// the type at that rank, reached by a match over the place's types ([`Self::with_table`]), so no
/// table of a type's calls is ever laid in the image: where the place names one type for the
/// holder's flow the match has one arm. A place that composes several sockets of one flow (any
/// [`OneOf`]) names none for it, the default.
pub trait PlacedSockets: 'static {
    /// How many socket types the place holds, each at a rank below it.
    const TYPES: u8;
    /// The one datagram socket type the place holds, if one.
    const DATAGRAM: Option<OneSocket> = None;
    /// The one stream type the place holds, if one.
    const STREAM: Option<OneSocket> = None;
    /// Whether a link over the place may hold a datagram socket: [`Absent`] where its composer
    /// carries none, so no link over it lays out or reads a datagram's state and none of that code
    /// is built.
    type Datagrams: Carry;
    /// Whether a link over the place may hold a stream or a serial line, as [`Self::Datagrams`].
    type Streams: Carry;

    /// The rank of the socket type `id` of the flow `flow`, where the place holds it.
    fn rank_of(id: TypeId, flow: Flow) -> Option<u8>;

    /// `f` handed the calls of the type at `rank`, as a holder of side `W` reads them: each arm
    /// of the match hands a constant, so each call `f` makes is that type's own function, called
    /// directly. A rank of no type of `W`'s flows is handed the calls that refuse.
    fn with_table<W: Side, R>(rank: u8, f: impl FnOnce(&'static SocketOps) -> R) -> R;
}

/// Whether a holder of side `W` may hold a socket of the place `P`.
const fn carries<P: PlacedSockets, W: Side>() -> bool {
    (W::DATAGRAMS && <P::Datagrams as Carry>::IS) || (W::STREAMS && <P::Streams as Carry>::IS)
}

/// The calls a holder of side `W` is handed for a rank of no type of its flows: each refuses.
const fn refused<W: Side>() -> &'static SocketOps {
    if W::STREAMS {
        SocketOps::datagram::<NoDatagram>()
    } else {
        SocketOps::stream::<NoStream>()
    }
}

impl<A: PlacedSockets, B: PlacedSockets> PlacedSockets for OneOf<A, B> {
    const TYPES: u8 = {
        assert!(
            A::TYPES <= u8::MAX.saturating_sub(B::TYPES),
            "a place holds at most 255 socket types"
        );
        A::TYPES.wrapping_add(B::TYPES)
    };
    type Datagrams = <A::Datagrams as Carry>::Or<B::Datagrams>;
    type Streams = <A::Streams as Carry>::Or<B::Streams>;

    fn rank_of(id: TypeId, flow: Flow) -> Option<u8> {
        A::rank_of(id, flow)
            .or_else(|| B::rank_of(id, flow).map(|rank| rank.wrapping_add(A::TYPES)))
    }

    #[inline(always)]
    fn with_table<W: Side, R>(rank: u8, f: impl FnOnce(&'static SocketOps) -> R) -> R {
        // A side that `B` holds no socket of reads `A`'s alone, and the reverse, with no rank read.
        if !carries::<B, W>() {
            return A::with_table::<W, R>(rank, f);
        }
        let in_b = rank.wrapping_sub(A::TYPES);
        if !carries::<A, W>() || rank >= A::TYPES {
            B::with_table::<W, R>(in_b, f)
        } else {
            A::with_table::<W, R>(rank, f)
        }
    }
}

/// The place of a stack's sockets: its datagram socket `U`, the plain stream `S` its `tcp/` links
/// run over, the secure channel `T` its `tls/` links run over and the sealed datagram socket `Q`
/// its `dtls/` links run over (none by default), laid out as their union is ([`OneOf`]). Each flow
/// holds the one socket of it the stack carries ([`DatagramSocket::Carried`],
/// [`StreamSocket::Carried`]), or either of two where it carries both, matched by their ranks.
/// Never made: [`ErasedSocket`] reads only its layout and these facts.
pub struct StackSockets<U, S, T, Q = NoDatagram> {
    _sockets: OneOf<OneOf<U, Q>, OneOf<S, T>>,
}

impl<U, S, T, Q> PlacedSockets for StackSockets<U, S, T, Q>
where
    U: DatagramSocket + 'static,
    S: StreamSocket + 'static,
    T: StreamSocket + 'static,
    Q: DatagramSocket + 'static,
{
    const DATAGRAM: Option<OneSocket> = match (<U::Carried as Carry>::IS, <Q::Carried as Carry>::IS)
    {
        (_, false) => Some(OneSocket::datagram::<U>()),
        (false, true) => Some(OneSocket::datagram::<Q>()),
        (true, true) => None,
    };
    const STREAM: Option<OneSocket> = match (<S::Carried as Carry>::IS, <T::Carried as Carry>::IS) {
        (_, false) => Some(OneSocket::stream::<S>()),
        (false, true) => Some(OneSocket::stream::<T>()),
        (true, true) => None,
    };
    type Datagrams = <U::Carried as Carry>::Or<Q::Carried>;
    type Streams = <S::Carried as Carry>::Or<T::Carried>;
    // `U`, `Q`, `S` and `T`, in that order.
    const TYPES: u8 = 4;

    fn rank_of(id: TypeId, flow: Flow) -> Option<u8> {
        match flow {
            Flow::Datagram if id == TypeId::of::<U>() => Some(0),
            Flow::Datagram if id == TypeId::of::<Q>() => Some(1),
            Flow::Stream if id == TypeId::of::<S>() => Some(2),
            Flow::Stream if id == TypeId::of::<T>() => Some(3),
            _ => None,
        }
    }

    #[inline(always)]
    fn with_table<W: Side, R>(rank: u8, f: impl FnOnce(&'static SocketOps) -> R) -> R {
        let datagrams = W::DATAGRAMS && <Self::Datagrams as Carry>::IS;
        let streams = W::STREAMS && <Self::Streams as Carry>::IS;
        if datagrams && (!streams || rank < 2) {
            match Self::DATAGRAM {
                Some(one) => f(one.ops),
                None if rank == 0 => f(SocketOps::datagram::<U>()),
                None => f(SocketOps::datagram::<Q>()),
            }
        } else if streams {
            match Self::STREAM {
                Some(one) => f(one.ops),
                None if rank == 2 => f(SocketOps::stream::<S>()),
                None => f(SocketOps::stream::<T>()),
            }
        } else {
            f(refused::<W>())
        }
    }
}

/// The place of the one serial line `S`, alone or a leaf of a composer's [`OneOf`] beside its
/// other places: laid out as `S`, never made.
#[cfg(feature = "serial")]
#[repr(transparent)]
pub struct OneLine<S> {
    _line: core::mem::ManuallyDrop<S>,
}

#[cfg(feature = "serial")]
impl<S: SerialDevice + 'static> PlacedSockets for OneLine<S> {
    const TYPES: u8 = 1;
    type Datagrams = Absent;
    type Streams = Present;

    fn rank_of(id: TypeId, flow: Flow) -> Option<u8> {
        (flow == Flow::Line && id == TypeId::of::<S>()).then_some(0)
    }

    #[inline(always)]
    fn with_table<W: Side, R>(_rank: u8, f: impl FnOnce(&'static SocketOps) -> R) -> R {
        if W::STREAMS {
            f(SocketOps::line::<S>())
        } else {
            f(refused::<W>())
        }
    }
}

/// The place of a link over one stream type `S` alone.
pub type OneStream<S> = StackSockets<NoDatagram, S, NoStream>;

/// The place of a link over one datagram socket type `U` alone.
pub type OneDatagram<U> = StackSockets<U, NoStream, NoStream>;

/// The one socket type a place holds for a flow ([`PlacedSockets`]): the calls of the type, which
/// a holder reads as a constant, so each of its calls is the socket's own method, the type's
/// identity, and whether a dial connects a socket of the type to its peer
/// ([`DatagramSocket::CONNECTS`]), which a link over it reads as a constant.
#[derive(Clone, Copy)]
pub struct OneSocket {
    ops: &'static SocketOps,
    id: fn() -> TypeId,
    connects: bool,
}

impl OneSocket {
    /// The stream type `S`.
    pub const fn stream<S: StreamSocket + 'static>() -> Self {
        Self {
            ops: SocketOps::stream::<S>(),
            id: TypeId::of::<S>,
            connects: false,
        }
    }

    /// The datagram socket type `S`.
    pub const fn datagram<S: DatagramSocket + 'static>() -> Self {
        Self {
            ops: SocketOps::datagram::<S>(),
            id: TypeId::of::<S>,
            connects: S::CONNECTS,
        }
    }

    /// Whether a dial connects a socket of the type to its peer ([`DatagramSocket::CONNECTS`]):
    /// never for a stream.
    pub const fn connects(&self) -> bool {
        self.connects
    }

    /// Whether the type is `S`.
    pub fn is<S: 'static>(&self) -> bool {
        (self.id)() == TypeId::of::<S>()
    }
}

/// The flows whose sockets a holder ([`ErasedSocket`]) holds, and so which of its place's types
/// it reads ([`PlacedSockets`]): [`DatagramSide`] (a datagram link's), [`StreamSide`] (a stream
/// link's, a serial line's among them) or [`AnySide`] (either, matched over every type).
pub trait Side: 'static {
    /// Whether the holder holds datagram sockets.
    const DATAGRAMS: bool;
    /// Whether it holds streams.
    const STREAMS: bool;
}

/// A holder of a datagram socket.
pub enum DatagramSide {}

/// A holder of a stream, or of a serial line.
pub enum StreamSide {}

/// A holder of a socket of either flow, read through the view of its socket's flow
/// (`ErasedSocket::as_side`) wherever its place names a socket type.
pub enum AnySide {}

impl Side for DatagramSide {
    const DATAGRAMS: bool = true;
    const STREAMS: bool = false;
}

impl Side for StreamSide {
    const DATAGRAMS: bool = false;
    const STREAMS: bool = true;
}

impl Side for AnySide {
    const DATAGRAMS: bool = true;
    const STREAMS: bool = true;
}

/// How a socket carries its bytes, which the link over it reads off its table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// One datagram at a time, to and from a peer's address.
    Datagram,
    /// An ordered stream of bytes over a connection.
    Stream,
    /// An ordered stream of bytes over a serial line, which has no ends a locator names and no
    /// connection to make or end: what is written is read at the other end of the line.
    #[cfg(feature = "serial")]
    Line,
}

/// Why a socket's call failed, as the link over it acts on it: the loss of the link and its
/// cause, or none for a failure the link outlives (a datagram socket's, whose peer's silence is the
/// lease's to judge). The platform's own error is read into it by the table of the socket's type
/// (`StreamSocket::lost_cause_of`, `DatagramSocket::lost_cause_of`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SocketFault {
    /// The cause of the link's loss, when the failure ends it.
    pub lost: Option<LostCause>,
    /// A datagram socket's send that lost that datagram alone, and why
    /// (`DatagramSocket::lost_datagram`); `None` for a send after which the socket sends no
    /// more, whose failure ends the link and names a cause in `lost` (`datagram_send_fault`),
    /// and for every stream's failure.
    pub lost_datagram: Option<DatagramLoss>,
}

impl SocketFault {
    /// A call of the other flow's, which no socket of this one answers: the link ends, this side's
    /// record of what it is broken.
    pub const WRONG_FLOW: Self = Self {
        lost: Some(LostCause::found(
            LinkCauseKind::BrokenState,
            LostCause::OsError(0),
        )),
        lost_datagram: None,
    };

    /// A record of the link's ring that no write can leave (`TxRing::take_record_part`): the
    /// link ends as one whose stream failed a write, for a broken record of this side's own.
    pub const RING_BROKEN: Self = Self {
        lost: Some(LostCause::found(
            LinkCauseKind::BrokenState,
            LostCause::OsError(0),
        )),
        lost_datagram: None,
    };

    /// The peer of a stream left it while a send waited for its room (`stream_link::ahead`): the
    /// link ends for it.
    pub const PEER_LEFT: Self = Self {
        lost: Some(LostCause::PeerClosed),
        lost_datagram: None,
    };

    /// The session's close ran out of time while a send waited for the stream's room
    /// (`wz_session_core::close_time`): the link ends as one whose close gave up on its peer.
    #[cfg(not(feature = "keeps-rest"))]
    pub const CLOSE_SPENT: Self = Self {
        lost: Some(LostCause::CloseExpired),
        lost_datagram: None,
    };

    /// What a link that ends for this failure lost its link for: the cause the socket named, or
    /// the host's unnamed failure where it named none.
    pub fn cause(self) -> LostCause {
        self.lost.unwrap_or(LostCause::OsError(0))
    }
}

/// A stream's write left standing on the stack from the link's ring: the bytes taken, none while
/// it stands (`StreamSocket::write_posted`).
#[cfg(feature = "posted-writes")]
type PostedWrite = unsafe fn(&SocketPlace, &[u8]) -> Result<Option<usize>, SocketFault>;

/// The calls of one socket type ([`Self::datagram`], [`Self::stream`], and a serial line's
/// `line`): each a forward to the socket's trait over the place its [`ErasedSocket`] holds it
/// in. A call of another flow's is a shared body that answers it refused. Read only as a constant,
/// in the arm of the match over a place's types that names the type
/// ([`PlacedSockets::with_table`]), so each call through it is a direct call and the table itself
/// is never laid in the image.
pub struct SocketOps {
    drop: unsafe fn(&mut SocketPlace),
    flow: Flow,
    /// The socket's type, which a test asks before it reads the socket as its own.
    #[cfg(test)]
    type_id: fn() -> core::any::TypeId,
    wait_readable: unsafe fn(&SocketPlace, c_int),
    // The wait of a reader that may have posted one, which a build that posts none has none of.
    #[cfg(feature = "posted-reads")]
    wait_readable_by: unsafe fn(&SocketPlace, ReadRight<'_>, c_int),
    // A read posted into the link's buffer is a stack's that completes it there later; a build
    // whose sockets read in the call carries none of it (`posted-reads`).
    #[cfg(feature = "posted-reads")]
    posted_read: unsafe fn(&SocketPlace) -> PostedRead,
    #[cfg(feature = "posted-reads")]
    completes_into_buffer: bool,
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    input_wait: unsafe fn(&SocketPlace) -> Option<WaitOn>,
    #[cfg(all(
        any(feature = "secure-stream", feature = "app-link"),
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    holds_unread: unsafe fn(&SocketPlace) -> bool,
    // A stream's.
    write: unsafe fn(&SocketPlace, &[u8]) -> Result<usize, SocketFault>,
    // A stream's write of several buffers in one call, where a link's ring leaves batches for later.
    #[cfg(any(test, wz_link_parks))]
    write_gather: unsafe fn(&SocketPlace, &[&[u8]]) -> Result<usize, SocketFault>,
    // A write left standing on the stack from the link's ring, which it takes from there later, and
    // its end: a stream's whose writes may stand (`StreamSocket::COMPLETES_FROM_BUFFER`), none
    // for one that writes in the call, whose posted write is its write; a build whose streams all
    // write in the call carries none of it (`posted-writes`).
    #[cfg(feature = "posted-writes")]
    write_posted: Option<PostedWrite>,
    #[cfg(feature = "posted-writes")]
    end_posted_write: Option<unsafe fn(&SocketPlace) -> bool>,
    // A frame written where its priority goes, for a stream that carries each apart; a build with
    // no such stream carries none of it (`quic`).
    #[cfg(feature = "quic")]
    write_lane: unsafe fn(&SocketPlace, &[u8], Priority) -> Result<usize, SocketFault>,
    // The frames a connection carries apart from its streams (`quic`).
    #[cfg(feature = "quic")]
    apart_mtu: unsafe fn(&SocketPlace) -> Option<usize>,
    #[cfg(feature = "quic")]
    apart_only: unsafe fn(&SocketPlace) -> bool,
    #[cfg(feature = "quic")]
    send_apart: unsafe fn(&SocketPlace, &[u8]) -> Result<bool, SocketFault>,
    #[cfg(feature = "quic")]
    session_established: unsafe fn(&SocketPlace),
    #[cfg(feature = "quic")]
    ms_since_apart: unsafe fn(&SocketPlace) -> Option<u64>,
    #[cfg(wz_link_steps)]
    step_due_ms: unsafe fn(&SocketPlace) -> Option<u64>,
    #[cfg(wz_link_steps)]
    keeps_timer: unsafe fn(&SocketPlace) -> bool,
    #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
    expiry_left_ms: unsafe fn(&SocketPlace) -> Option<u64>,
    wait_writable: unsafe fn(&SocketPlace, u64) -> (bool, u64),
    #[cfg(wz_waits_in_call)]
    wait_to_write: unsafe fn(&SocketPlace, u64, bool) -> (WriteWake, u64),
    set_send_low_water: unsafe fn(&SocketPlace, usize),
    try_read: ReadStream,
    #[cfg(feature = "posted-reads")]
    read_posted: ReadStream,
    // Input read where the stream holds it: a build whose sockets hold none carries none of it
    // (`placed-reads`).
    #[cfg(feature = "placed-reads")]
    holds_input: unsafe fn(&SocketPlace) -> bool,
    #[cfg(feature = "placed-reads")]
    hold_input: HoldInput,
    #[cfg(feature = "placed-reads")]
    let_go_input: unsafe fn(&SocketPlace, usize) -> bool,
    connected: unsafe fn(&mut SocketPlace) -> Result<bool, SocketFault>,
    #[cfg(feature = "dtls")]
    sealed: unsafe fn(&SocketPlace) -> Result<bool, SocketFault>,
    shutdown: unsafe fn(&SocketPlace),
    delivered: unsafe fn(&SocketPlace) -> bool,
    holds_sent: unsafe fn(&SocketPlace) -> bool,
    peer_counts: unsafe fn(&SocketPlace) -> Option<crate::session_drive::PeerCounts>,
    #[cfg(feature = "unixsock-stream")]
    end_spares_unread: unsafe fn(&SocketPlace) -> bool,
    ends: for<'a> unsafe fn(&'a SocketPlace) -> Option<StreamEnds<'a>>,
    #[cfg(feature = "link-interfaces")]
    interfaces_of: InterfacesOf,
    peer_credential_zid: unsafe fn(&SocketPlace) -> Option<[u8; CREDENTIAL_ZID_BYTES]>,
    tcp_connection: unsafe fn(&SocketPlace) -> Option<TcpConnection>,
    #[cfg(all(
        feature = "peer-cert-names",
        feature = "secure-stream",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    peer_common_name: PeerCommonName,
    writes_now: bool,
    close_with_unread_resets: bool,
    #[cfg(all(feature = "secure-stream", not(feature = "keeps-rest")))]
    takes_uncounted: bool,
    #[cfg(feature = "secure-stream")]
    reads_records: bool,
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    room_wait: unsafe fn(&SocketPlace) -> Option<WaitOn>,
    // A datagram socket's.
    /// Whether the socket is asked for the room of each message (`DatagramSocket::ROOM_IS_ASKED`),
    /// which a program's transport alone may say.
    #[cfg(feature = "app-link")]
    room_is_asked: bool,
    /// Whether what the calling thread sends waits for a step of the program's
    /// (`StreamSocket::left_to_step`), of a stream's socket and a datagram's.
    #[cfg(feature = "app-link")]
    left_to_step: unsafe fn(&SocketPlace, bool) -> Option<bool>,
    /// Whether the socket's stack has IPv6 (`DatagramSocket::IPV6`).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    ipv6: bool,
    /// What a link over the socket is (`DatagramSocket::LINK`): `udp/` for a stream's, which no
    /// datagram link is made over.
    #[cfg(any(feature = "dtls", feature = "raweth"))]
    link: crate::udp_link::DatagramLink,
    /// The address toward a peer, or the one bound to for none.
    local: unsafe fn(&SocketPlace, Option<SocketAddr>) -> Option<SocketAddr>,
    send_to: unsafe fn(&SocketPlace, SocketAddr, &[u8]) -> Result<(), SocketFault>,
    times_out: unsafe fn(&SocketPlace) -> bool,
    #[cfg(feature = "fragment-pacing")]
    hold_for: unsafe fn(&SocketPlace, u64) -> (bool, u64),
    set_receive_timeout: unsafe fn(&SocketPlace, c_int) -> bool,
    recv_waiting: ReadDatagram,
    try_recv: ReadDatagram,
    #[cfg(feature = "posted-reads")]
    recv_posted: ReadDatagram,
    holds_datagram: unsafe fn(&SocketPlace) -> bool,
    #[cfg(feature = "udp-listen")]
    holds_port_source: unsafe fn(&SocketPlace) -> bool,
    #[cfg(feature = "udp-listen")]
    may_hold_unread: unsafe fn(&SocketPlace, bool) -> bool,
    #[cfg(feature = "udp-listen")]
    behind_another: unsafe fn(&SocketPlace) -> bool,
    #[cfg(feature = "udp-listen")]
    wake_on_input: unsafe fn(&SocketPlace, &core::task::Waker),
    can_set_receive_timeout: bool,
    /// The longest datagram the socket lends where it queued it, `0` for a socket that does not
    /// lend (`DatagramSocket::LENT_CAPACITY`).
    lent_capacity: usize,
    lend_recv: LendRecv,
}

/// A stream socket's read by its right to read, in the call or posted (`StreamSocket::try_read_by`).
type ReadStream =
    unsafe fn(&SocketPlace, ReadRight<'_>, &mut [u8]) -> Result<Option<usize>, SocketFault>;

/// A stream socket's hold of its oldest input by its right to read (`StreamSocket::hold_input`).
#[cfg(feature = "placed-reads")]
type HoldInput = unsafe fn(&SocketPlace, ReadRight<'_>) -> Result<Option<HeldInput>, SocketFault>;

/// A datagram socket's read by its right to read, in the call, waited for or posted
/// (`DatagramSocket::try_recv_by`).
type ReadDatagram =
    unsafe fn(&SocketPlace, ReadRight<'_>, &mut [u8]) -> Result<Option<Received>, SocketFault>;

/// A datagram socket's lend of the datagram at the head of its queue to a reader, where the socket
/// queued it (`DatagramSocket::lend_recv`): whether one was lent, the reader's answer passed on.
type LendRecv = unsafe fn(&SocketPlace, OnDatagram<'_>) -> Result<bool, SocketFault>;

/// A stream socket's answer of the NICs that hold an address, handed to the visitor one name at a
/// time (`StreamSocket::interfaces_of`): whether its stack could answer.
#[cfg(feature = "link-interfaces")]
type InterfacesOf = unsafe fn(&SocketPlace, IpAddr, &mut dyn FnMut(&str)) -> bool;

/// A stream socket's common name of the certificate its peer presented, handed to the reader
/// (`StreamSocket::peer_common_name`).
#[cfg(all(
    feature = "peer-cert-names",
    feature = "secure-stream",
    feature = "alloc",
    not(feature = "session-slot")
))]
type PeerCommonName = unsafe fn(&SocketPlace, &mut dyn FnMut(&str));

/// The socket of type `S` in `place`.
///
/// # Safety
///
/// `place` holds a live `S`, written there by [`ErasedSocket`] for the table of `S`.
unsafe fn socket<S>(place: &SocketPlace) -> &S {
    // SAFETY: the caller's contract: an `S` lies at the start of the place, aligned for it, and
    // stays there while `place` is borrowed; its own cells are written through it as through any
    // shared reference to it, which the place's `UnsafeCell` allows.
    unsafe { &*place.get().cast::<S>() }
}

/// The socket of type `S` in `place`, held alone.
///
/// # Safety
///
/// As [`socket`].
unsafe fn socket_mut<S>(place: &mut SocketPlace) -> &mut S {
    // SAFETY: as in `socket`, and `place` is borrowed alone.
    unsafe { &mut *place.get_mut().as_mut_ptr().cast::<S>() }
}

/// The table of the stream socket `S`.
struct StreamTable<S>(PhantomData<fn() -> S>);

impl<S: StreamSocket + 'static> StreamTable<S> {
    const OPS: SocketOps = {
        // A stream whose reads complete into the buffer is refused where its table is made, in a
        // build that cannot read it so (`posted-reads`).
        #[cfg(not(feature = "posted-reads"))]
        assert!(
            !S::COMPLETES_INTO_BUFFER,
            "a stream whose reads complete into the buffer needs the `posted-reads` feature"
        );
        // As a posted read's, for a write left standing (`posted-writes`).
        #[cfg(not(feature = "posted-writes"))]
        assert!(
            !S::COMPLETES_FROM_BUFFER,
            "a stream whose writes complete from the buffer needs the `posted-writes` feature"
        );
        SocketOps {
            flow: Flow::Stream,
            #[cfg(test)]
            type_id: core::any::TypeId::of::<S>,
            drop: drop_socket::<S>,
            wait_readable: stream_wait_readable::<S>,
            #[cfg(feature = "posted-reads")]
            wait_readable_by: stream_wait_readable_by::<S>,
            #[cfg(feature = "posted-reads")]
            posted_read: stream_posted_read::<S>,
            #[cfg(feature = "posted-reads")]
            completes_into_buffer: S::COMPLETES_INTO_BUFFER,
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            input_wait: stream_input_wait::<S>,
            #[cfg(all(
                any(feature = "secure-stream", feature = "app-link"),
                feature = "alloc",
                not(feature = "session-slot")
            ))]
            holds_unread: stream_holds_unread::<S>,
            write: stream_write::<S>,
            #[cfg(any(test, wz_link_parks))]
            write_gather: stream_write_gather::<S>,
            #[cfg(feature = "posted-writes")]
            write_posted: if S::COMPLETES_FROM_BUFFER {
                Some(stream_write_posted::<S>)
            } else {
                None
            },
            #[cfg(feature = "posted-writes")]
            end_posted_write: if S::COMPLETES_FROM_BUFFER {
                Some(stream_end_posted_write::<S>)
            } else {
                None
            },
            #[cfg(feature = "quic")]
            write_lane: stream_write_lane::<S>,
            #[cfg(feature = "quic")]
            apart_mtu: stream_apart_mtu::<S>,
            #[cfg(feature = "quic")]
            apart_only: stream_apart_only::<S>,
            #[cfg(feature = "quic")]
            send_apart: stream_send_apart::<S>,
            #[cfg(feature = "quic")]
            session_established: stream_session_established::<S>,
            #[cfg(feature = "quic")]
            ms_since_apart: stream_ms_since_apart::<S>,
            #[cfg(wz_link_steps)]
            step_due_ms: stream_step_due_ms::<S>,
            #[cfg(wz_link_steps)]
            keeps_timer: stream_keeps_timer::<S>,
            #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
            expiry_left_ms: stream_expiry_left_ms::<S>,
            wait_writable: stream_wait_writable::<S>,
            #[cfg(wz_waits_in_call)]
            wait_to_write: stream_wait_to_write::<S>,
            set_send_low_water: stream_set_send_low_water::<S>,
            try_read: stream_try_read::<S>,
            #[cfg(feature = "posted-reads")]
            read_posted: stream_read_posted::<S>,
            #[cfg(feature = "placed-reads")]
            holds_input: stream_holds_input::<S>,
            #[cfg(feature = "placed-reads")]
            hold_input: stream_hold_input::<S>,
            #[cfg(feature = "placed-reads")]
            let_go_input: stream_let_go_input::<S>,
            connected: stream_connected::<S>,
            #[cfg(feature = "dtls")]
            sealed: no_seal,
            shutdown: stream_shutdown::<S>,
            delivered: stream_delivered::<S>,
            holds_sent: stream_holds_sent::<S>,
            peer_counts: stream_peer_counts::<S>,
            #[cfg(feature = "unixsock-stream")]
            end_spares_unread: stream_end_spares_unread::<S>,
            ends: stream_ends::<S>,
            #[cfg(feature = "link-interfaces")]
            interfaces_of: stream_interfaces_of::<S>,
            peer_credential_zid: stream_peer_credential_zid::<S>,
            tcp_connection: if TcpLinkMtu::READS_CONNECTION {
                stream_tcp_connection::<S>
            } else {
                no_tcp_connection
            },
            #[cfg(all(
                feature = "peer-cert-names",
                feature = "secure-stream",
                feature = "alloc",
                not(feature = "session-slot")
            ))]
            peer_common_name: stream_peer_common_name::<S>,
            writes_now: S::WRITES_NOW,
            close_with_unread_resets: S::CLOSE_WITH_UNREAD_RESETS,
            #[cfg(all(feature = "secure-stream", not(feature = "keeps-rest")))]
            takes_uncounted: S::TAKES_UNCOUNTED,
            #[cfg(feature = "secure-stream")]
            reads_records: S::READS_RECORDS,
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            room_wait: stream_room_wait::<S>,
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            ipv6: false,
            #[cfg(any(feature = "dtls", feature = "raweth"))]
            link: crate::udp_link::DatagramLink::UDP,
            local: no_local,
            send_to: no_send_to,
            times_out: no_answer,
            #[cfg(feature = "fragment-pacing")]
            hold_for: no_hold,
            set_receive_timeout: no_receive_timeout,
            recv_waiting: no_recv,
            try_recv: no_recv,
            #[cfg(feature = "posted-reads")]
            recv_posted: no_recv,
            holds_datagram: no_answer,
            #[cfg(feature = "udp-listen")]
            holds_port_source: no_answer,
            #[cfg(feature = "udp-listen")]
            may_hold_unread: no_unread_answer,
            #[cfg(feature = "udp-listen")]
            behind_another: no_answer,
            #[cfg(feature = "udp-listen")]
            wake_on_input: no_wake_on_input,
            can_set_receive_timeout: false,
            lent_capacity: 0,
            lend_recv: no_lend,
            #[cfg(feature = "app-link")]
            room_is_asked: false,
            #[cfg(feature = "app-link")]
            left_to_step: stream_left_to_step::<S>,
        }
    };
}

/// The table of the datagram socket `S`.
struct DatagramTable<S>(PhantomData<fn() -> S>);

impl<S: DatagramSocket + 'static> DatagramTable<S> {
    const OPS: SocketOps = {
        // As a stream's (`StreamTable::OPS`).
        #[cfg(not(feature = "posted-reads"))]
        assert!(
            !S::COMPLETES_INTO_BUFFER,
            "a socket whose receives complete into the buffer needs the `posted-reads` feature"
        );
        SocketOps {
            flow: Flow::Datagram,
            #[cfg(test)]
            type_id: core::any::TypeId::of::<S>,
            drop: drop_socket::<S>,
            wait_readable: datagram_wait_readable::<S>,
            #[cfg(feature = "posted-reads")]
            wait_readable_by: datagram_wait_readable_by::<S>,
            #[cfg(feature = "posted-reads")]
            posted_read: datagram_posted_read::<S>,
            #[cfg(feature = "posted-reads")]
            completes_into_buffer: S::COMPLETES_INTO_BUFFER,
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            input_wait: datagram_input_wait::<S>,
            #[cfg(all(
                any(feature = "secure-stream", feature = "app-link"),
                feature = "alloc",
                not(feature = "session-slot")
            ))]
            holds_unread: no_holds_unread,
            write: no_write,
            #[cfg(any(test, wz_link_parks))]
            write_gather: no_write_gather,
            #[cfg(feature = "posted-writes")]
            write_posted: None,
            #[cfg(feature = "posted-writes")]
            end_posted_write: None,
            #[cfg(feature = "quic")]
            write_lane: no_write_lane,
            #[cfg(feature = "quic")]
            apart_mtu: no_apart_mtu,
            #[cfg(feature = "quic")]
            apart_only: no_apart_only,
            #[cfg(feature = "quic")]
            send_apart: no_send_apart,
            #[cfg(feature = "quic")]
            session_established: no_session_established,
            #[cfg(feature = "quic")]
            ms_since_apart: no_ms,
            #[cfg(feature = "dtls")]
            step_due_ms: datagram_step_due_ms::<S>,
            #[cfg(all(wz_link_steps, not(feature = "dtls")))]
            step_due_ms: no_ms,
            #[cfg(feature = "dtls")]
            keeps_timer: datagram_keeps_timer::<S>,
            #[cfg(all(wz_link_steps, not(feature = "dtls")))]
            keeps_timer: no_timer,
            #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
            expiry_left_ms: no_expiry,
            #[cfg(any(
                feature = "app-link",
                feature = "fragment-pacing",
                wz_sends_wait,
                wz_room_promises
            ))]
            wait_writable: datagram_wait_to_send::<S>,
            #[cfg(not(any(
                feature = "app-link",
                feature = "fragment-pacing",
                wz_sends_wait,
                wz_room_promises
            )))]
            wait_writable: no_room,
            #[cfg(wz_waits_in_call)]
            wait_to_write: no_wait_to_write,
            set_send_low_water: no_low_water,
            try_read: no_read,
            #[cfg(feature = "posted-reads")]
            read_posted: no_read,
            #[cfg(feature = "placed-reads")]
            holds_input: no_input_held,
            #[cfg(feature = "placed-reads")]
            hold_input: no_input,
            #[cfg(feature = "placed-reads")]
            let_go_input: no_input_to_let_go,
            connected: no_connection,
            #[cfg(feature = "dtls")]
            sealed: datagram_sealed::<S>,
            shutdown: no_shutdown,
            delivered: no_delivery,
            holds_sent: no_delivery,
            peer_counts: no_counts,
            #[cfg(feature = "unixsock-stream")]
            end_spares_unread: no_delivery,
            ends: no_ends,
            #[cfg(feature = "link-interfaces")]
            interfaces_of: datagram_interfaces_of::<S>,
            peer_credential_zid: no_credential,
            tcp_connection: no_tcp_connection,
            #[cfg(all(
                feature = "peer-cert-names",
                feature = "secure-stream",
                feature = "alloc",
                not(feature = "session-slot")
            ))]
            peer_common_name: no_common_name,
            writes_now: false,
            close_with_unread_resets: false,
            #[cfg(all(feature = "secure-stream", not(feature = "keeps-rest")))]
            takes_uncounted: false,
            #[cfg(feature = "secure-stream")]
            reads_records: false,
            #[cfg(all(
                feature = "alloc",
                not(feature = "session-slot"),
                any(
                    feature = "app-link",
                    feature = "fragment-pacing",
                    feature = "keeps-rest"
                )
            ))]
            room_wait: datagram_send_wait::<S>,
            #[cfg(all(
                feature = "alloc",
                not(feature = "session-slot"),
                not(any(
                    feature = "app-link",
                    feature = "fragment-pacing",
                    feature = "keeps-rest"
                ))
            ))]
            room_wait: no_wait,
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            ipv6: S::IPV6,
            #[cfg(any(feature = "dtls", feature = "raweth"))]
            link: S::LINK,
            local: datagram_local::<S>,
            send_to: datagram_send_to::<S>,
            times_out: datagram_times_out::<S>,
            #[cfg(feature = "fragment-pacing")]
            hold_for: datagram_hold_for::<S>,
            set_receive_timeout: datagram_set_receive_timeout::<S>,
            recv_waiting: datagram_recv_waiting::<S>,
            try_recv: datagram_try_recv::<S>,
            #[cfg(feature = "posted-reads")]
            recv_posted: datagram_recv_posted::<S>,
            holds_datagram: datagram_holds_datagram::<S>,
            #[cfg(feature = "udp-listen")]
            holds_port_source: datagram_holds_port_source::<S>,
            #[cfg(feature = "udp-listen")]
            may_hold_unread: datagram_may_hold_unread::<S>,
            #[cfg(feature = "udp-listen")]
            behind_another: datagram_behind_another::<S>,
            #[cfg(feature = "udp-listen")]
            wake_on_input: datagram_wake_on_input::<S>,
            can_set_receive_timeout: S::CAN_SET_RECEIVE_TIMEOUT,
            lent_capacity: match S::LENT_CAPACITY {
                Some(len) => len,
                None => 0,
            },
            // Named only for a socket that lends: the table is a constant, so a socket that does
            // not compiles no lend of its own.
            lend_recv: match S::LENT_CAPACITY {
                Some(_) => datagram_lend_recv::<S>,
                None => no_lend,
            },
            #[cfg(feature = "app-link")]
            room_is_asked: S::ROOM_IS_ASKED,
            #[cfg(feature = "app-link")]
            left_to_step: datagram_left_to_step::<S>,
        }
    };
}

/// The table of the serial line `S`: a stream's reads and writes, and nothing of a connection.
#[cfg(feature = "serial")]
struct LineTable<S>(PhantomData<fn() -> S>);

#[cfg(feature = "serial")]
impl<S: SerialDevice + 'static> LineTable<S> {
    const OPS: SocketOps = SocketOps {
        flow: Flow::Line,
        #[cfg(test)]
        type_id: core::any::TypeId::of::<S>,
        drop: drop_socket::<S>,
        wait_readable: line_wait_readable::<S>,
        #[cfg(feature = "posted-reads")]
        wait_readable_by: line_wait_readable_by::<S>,
        #[cfg(feature = "posted-reads")]
        posted_read: no_posted_read,
        #[cfg(feature = "posted-reads")]
        completes_into_buffer: false,
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        input_wait: line_input_wait::<S>,
        #[cfg(all(
            any(feature = "secure-stream", feature = "app-link"),
            feature = "alloc",
            not(feature = "session-slot")
        ))]
        holds_unread: no_holds_unread,
        write: line_write::<S>,
        #[cfg(any(test, wz_link_parks))]
        write_gather: line_write_gather::<S>,
        // A line takes what it has room for in the call (`SerialDevice::write`).
        #[cfg(feature = "posted-writes")]
        write_posted: None,
        #[cfg(feature = "posted-writes")]
        end_posted_write: None,
        #[cfg(feature = "quic")]
        write_lane: line_write_lane::<S>,
        // A line carries every frame on its one stream of bytes.
        #[cfg(feature = "quic")]
        apart_mtu: no_apart_mtu,
        #[cfg(feature = "quic")]
        apart_only: no_apart_only,
        #[cfg(feature = "quic")]
        send_apart: no_send_apart,
        #[cfg(feature = "quic")]
        session_established: no_session_established,
        #[cfg(feature = "quic")]
        ms_since_apart: no_ms,
        #[cfg(wz_link_steps)]
        step_due_ms: no_ms,
        #[cfg(wz_link_steps)]
        keeps_timer: no_timer,
        #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
        expiry_left_ms: no_expiry,
        wait_writable: line_wait_writable::<S>,
        #[cfg(wz_waits_in_call)]
        wait_to_write: line_wait_to_write::<S>,
        // A line's frame grows with the bytes it stuffs: its link states no mark for it.
        set_send_low_water: no_low_water,
        try_read: line_try_read::<S>,
        #[cfg(feature = "posted-reads")]
        read_posted: line_try_read::<S>,
        #[cfg(feature = "placed-reads")]
        holds_input: no_input_held,
        #[cfg(feature = "placed-reads")]
        hold_input: no_input,
        #[cfg(feature = "placed-reads")]
        let_go_input: no_input_to_let_go,
        connected: no_connection,
        #[cfg(feature = "dtls")]
        sealed: no_seal,
        shutdown: no_shutdown,
        delivered: no_delivery,
        holds_sent: no_delivery,
        peer_counts: no_counts,
        #[cfg(feature = "unixsock-stream")]
        end_spares_unread: no_delivery,
        ends: no_ends,
        #[cfg(feature = "link-interfaces")]
        interfaces_of: no_interfaces,
        peer_credential_zid: no_credential,
        tcp_connection: no_tcp_connection,
        #[cfg(all(
            feature = "peer-cert-names",
            feature = "secure-stream",
            feature = "alloc",
            not(feature = "session-slot")
        ))]
        peer_common_name: no_common_name,
        // A line's write takes what it has room for and returns (`SerialDevice::write`).
        writes_now: true,
        // A line has no connection to reset: what was written stays on it whatever is unread.
        close_with_unread_resets: false,
        #[cfg(all(feature = "secure-stream", not(feature = "keeps-rest")))]
        takes_uncounted: false,
        #[cfg(feature = "secure-stream")]
        reads_records: false,
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        room_wait: line_room_wait::<S>,
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        ipv6: false,
        #[cfg(any(feature = "dtls", feature = "raweth"))]
        link: crate::udp_link::DatagramLink::UDP,
        local: no_local,
        send_to: no_send_to,
        times_out: no_answer,
        #[cfg(feature = "fragment-pacing")]
        hold_for: no_hold,
        set_receive_timeout: no_receive_timeout,
        recv_waiting: no_recv,
        try_recv: no_recv,
        #[cfg(feature = "posted-reads")]
        recv_posted: no_recv,
        holds_datagram: no_answer,
        #[cfg(feature = "udp-listen")]
        holds_port_source: no_answer,
        #[cfg(feature = "udp-listen")]
        may_hold_unread: no_unread_answer,
        #[cfg(feature = "udp-listen")]
        behind_another: no_answer,
        #[cfg(feature = "udp-listen")]
        wake_on_input: no_wake_on_input,
        can_set_receive_timeout: false,
        lent_capacity: 0,
        lend_recv: no_lend,
        #[cfg(feature = "app-link")]
        room_is_asked: false,
        #[cfg(feature = "app-link")]
        left_to_step: no_step,
    };
}

impl SocketOps {
    /// The table of the stream socket `S`, made once for the type.
    pub const fn stream<S: StreamSocket + 'static>() -> &'static Self {
        &StreamTable::<S>::OPS
    }

    /// The table of the datagram socket `S`, made once for the type.
    pub const fn datagram<S: DatagramSocket + 'static>() -> &'static Self {
        &DatagramTable::<S>::OPS
    }

    /// The table of the serial line `S`, made once for the type.
    #[cfg(feature = "serial")]
    pub const fn line<S: SerialDevice + 'static>() -> &'static Self {
        &LineTable::<S>::OPS
    }

    /// How the sockets of this table carry their bytes.
    pub const fn flow(&self) -> Flow {
        self.flow
    }
}

/// Whether a link whose regions' flags are `Self` may hold a socket `S`: any socket where the
/// flags are cells, which one task holds; only a socket that moves and is shared between threads
/// where they are atomics, which a link that moves to another thread holds.
pub trait HoldsSocket<S>: CellFlag {}

impl<S> HoldsSocket<S> for Cell<bool> {}

#[cfg(target_has_atomic = "8")]
impl<S: Send + Sync> HoldsSocket<S> for AtomicBool {}

/// A platform socket held by value in its place `P`, read as its type: the link's one form of a
/// socket. `P` is the place its composer states (the module's docs); `F` is the form of the flags
/// of the link's regions, which says whether the link may move to another thread
/// ([`HoldsSocket`]); `W` is the flow whose sockets it holds ([`Side`]). Each call is the call of
/// the socket's own type, reached by its rank among the place's types
/// ([`PlacedSockets::with_table`]): directly where the place names one type for that flow.
///
/// Laid out as C lays out its fields, so a holder of every flow is laid out as a holder of one
/// is, and is read as one where its socket is of that flow (`Self::as_side`).
#[repr(C)]
pub struct ErasedSocket<P: PlacedSockets, F: CellFlag = Cell<bool>, W = AnySide> {
    place: UnsafeCell<MaybeUninit<P>>,
    /// The rank of the socket's type among the place's (`PlacedSockets::rank_of`).
    rank: u8,
    /// Neither moved nor shared between threads, save where the flags' form says so (below).
    held: PhantomData<(F, W, *const ())>,
}

// SAFETY: a socket held with atomic flags is one that moves and is shared between threads
// (`HoldsSocket<S> for AtomicBool` asks `S: Send + Sync`, and no other constructor writes the
// place, whose type is its layout alone: no value of it is made), and the rank is a plain number.
#[cfg(target_has_atomic = "8")]
unsafe impl<P: PlacedSockets, W> Send for ErasedSocket<P, AtomicBool, W> {}
// SAFETY: as above.
#[cfg(target_has_atomic = "8")]
unsafe impl<P: PlacedSockets, W> Sync for ErasedSocket<P, AtomicBool, W> {}

impl<P: PlacedSockets, F: CellFlag, W> ErasedSocket<P, F, W> {
    /// Whether a socket `S` fits the place: as long and as aligned as it is at most. A socket that
    /// does not is refused where it is held, at compile time.
    pub const fn fits<S>() -> bool {
        core::mem::size_of::<S>() <= core::mem::size_of::<P>()
            && core::mem::align_of::<S>() <= core::mem::align_of::<P>()
    }

    fn place(&self) -> &SocketPlace {
        let bytes = core::ptr::slice_from_raw_parts(
            self.place.get().cast::<MaybeUninit<u8>>().cast_const(),
            core::mem::size_of::<P>(),
        );
        // SAFETY: the bytes are the place's, borrowed as long as the place is; `UnsafeCell` is
        // `repr(transparent)`, so a cell of those bytes is laid out as they are, and a write through
        // it is one the place's own cell allows.
        unsafe { &*(bytes as *const SocketPlace) }
    }

    fn place_mut(&mut self) -> &mut SocketPlace {
        let bytes = core::ptr::slice_from_raw_parts_mut(
            self.place.get_mut().as_mut_ptr().cast::<MaybeUninit<u8>>(),
            core::mem::size_of::<P>(),
        );
        // SAFETY: as in `Self::place`, and the place is borrowed alone.
        unsafe { &mut *(bytes as *mut SocketPlace) }
    }
}

impl<P: PlacedSockets, F: CellFlag> ErasedSocket<P, F, AnySide> {
    /// The holder read as a holder of side `V`'s sockets: each call matched over the place's types
    /// of `V`'s flow alone, and read as the one type the place names for it where it names one.
    ///
    /// # Safety
    /// The socket held is of `V`'s flow: a stream or a serial line for [`StreamSide`], a datagram
    /// socket for [`DatagramSide`].
    #[inline(always)]
    pub(crate) unsafe fn as_side<V: Side>(&self) -> &ErasedSocket<P, F, V> {
        // SAFETY: a holder is `repr(C)` whatever its side, `W` naming no field, so the two are laid
        // out alike. The view reads its socket by its rank (`Self::with_table`), which names the
        // socket's type among those of its own flow, `V`'s by the caller's word. The view is a
        // reference, so it never drops the socket.
        unsafe { &*core::ptr::from_ref(self).cast::<ErasedSocket<P, F, V>>() }
    }
}

impl<P: PlacedSockets, F: CellFlag, W: Side> ErasedSocket<P, F, W> {
    /// `socket`, a stream, held in the place; `None`, the socket dropped, where the place holds
    /// no stream of its type (`Self::hold`).
    pub fn stream<S: StreamSocket + 'static>(socket: S) -> Option<Self>
    where
        F: HoldsSocket<S>,
    {
        const { assert!(W::STREAMS, "a holder of datagram sockets holds no stream") }
        Self::hold::<S>(socket, SocketOps::stream::<S>())
    }

    /// `socket`, a datagram socket, held in the place; `None`, the socket dropped, where the place
    /// holds no datagram socket of its type (`Self::hold`).
    pub fn datagram<S: DatagramSocket + 'static>(socket: S) -> Option<Self>
    where
        F: HoldsSocket<S>,
    {
        const { assert!(W::DATAGRAMS, "a holder of streams holds no datagram socket") }
        Self::hold::<S>(socket, SocketOps::datagram::<S>())
    }

    /// [`Self::datagram`] of a socket that moves and is shared between threads, which a holder of
    /// either form of flag may hold (`HoldsSocket`): for a maker that names the socket's type
    /// and not the form.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn shared_datagram<S: DatagramSocket + Send + Sync + 'static>(
        socket: S,
    ) -> Option<Self> {
        const { assert!(W::DATAGRAMS, "a holder of streams holds no datagram socket") }
        Self::hold::<S>(socket, SocketOps::datagram::<S>())
    }

    /// `line`, a serial line, held in the place: only in a place that names no one stream type,
    /// whose stream holders match every stream by its rank, a holder of every flow read as a
    /// stream's among them; `None`, the line dropped, where the place holds no line of its type.
    #[cfg(feature = "serial")]
    pub fn line<S: SerialDevice + 'static>(line: S) -> Option<Self>
    where
        F: HoldsSocket<S>,
    {
        const {
            assert!(
                W::STREAMS && P::STREAM.is_none(),
                "a serial line is held only in a place that names no one stream type"
            )
        }
        Self::hold::<S>(line, SocketOps::line::<S>())
    }

    /// `socket`, whose calls are `ops`, written into the place and read from here on by its type's
    /// rank among the place's. A socket of a type the place does not hold for its flow is refused:
    /// `None`, the socket dropped, which the link's maker answers as a link the build cannot open
    /// (`LinkOpenError::Unsupported`), never tried again. The set of
    /// types is the composer's and fixed at build, so the refusal is never taken in a build whose
    /// composer names every type it holds; a place that states it as types is RL-3's third step.
    fn hold<S: 'static>(socket: S, ops: &'static SocketOps) -> Option<Self> {
        const {
            assert!(
                Self::fits::<S>(),
                "the socket does not fit the place its composer stated"
            );
        }
        // A comparison of constants, which the compiler folds to the rank or to the refusal.
        let rank = P::rank_of(TypeId::of::<S>(), ops.flow)?;
        let place = UnsafeCell::new(MaybeUninit::<P>::uninit());
        // SAFETY: the place is at least as long as `S` and aligned for it (checked above), and
        // nothing lies in it yet; the socket is moved in whole and dropped only by the drop of the
        // type at its rank, which is `S`.
        unsafe { place.get().cast::<S>().write(socket) };
        Some(Self {
            place,
            rank,
            held: PhantomData,
        })
    }

    /// `f` handed the calls of the socket's type, a constant in each arm of the match over the
    /// place's types of the holder's flows, so each call `f` makes is the type's own function.
    #[inline(always)]
    fn with_table<R>(&self, f: impl FnOnce(&'static SocketOps) -> R) -> R {
        P::with_table::<W, R>(self.rank, f)
    }

    /// How the socket carries its bytes.
    pub fn flow(&self) -> Flow {
        self.with_table(|table| table.flow)
    }

    /// The socket, read as the `S` a test placed: what the test's own socket recorded.
    #[cfg(test)]
    pub(crate) fn peek<S: 'static>(&self) -> &S {
        assert!(
            self.with_table(|table| (table.type_id)()) == core::any::TypeId::of::<S>(),
            "the socket is read as the type it was placed as"
        );
        // SAFETY: the place holds the socket of the table's type (`hold`), which is `S`.
        unsafe { socket::<S>(self.place()) }
    }

    /// Wait up to `timeout_ms` for input (`StreamSocket::wait_readable`,
    /// `DatagramSocket::wait_readable`).
    pub fn wait_readable(&self, timeout_ms: c_int) {
        // SAFETY: the place holds the socket of the table's type (`hold`).
        self.with_table(|table| unsafe { (table.wait_readable)(self.place(), timeout_ms) })
    }

    /// [`Self::wait_readable`] of the socket's reader, what it posted settled first
    /// (`StreamSocket::wait_readable_by`, `DatagramSocket::wait_readable_by`).
    pub fn wait_readable_by(&self, right: ReadRight<'_>, timeout_ms: c_int) {
        #[cfg(feature = "posted-reads")]
        {
            // SAFETY: as in `Self::wait_readable`.
            self.with_table(|table| unsafe {
                (table.wait_readable_by)(self.place(), right, timeout_ms)
            })
        }
        // No socket of the build posts a read to settle.
        #[cfg(not(feature = "posted-reads"))]
        {
            let _ = right;
            self.wait_readable(timeout_ms);
        }
    }

    /// Where the read or receive last posted stands.
    pub fn posted_read(&self) -> PostedRead {
        #[cfg(feature = "posted-reads")]
        {
            // SAFETY: as in `Self::wait_readable`.
            self.with_table(|table| unsafe { (table.posted_read)(self.place()) })
        }
        // No socket of the build posts one (the tables' refusal).
        #[cfg(not(feature = "posted-reads"))]
        {
            PostedRead::None
        }
    }

    /// Whether a read of the socket completes into the buffer after the call returns: never in a
    /// build without `posted-reads`, a constant there, so a link's posted-read paths fold away.
    pub fn completes_into_buffer(&self) -> bool {
        #[cfg(feature = "posted-reads")]
        {
            self.with_table(|table| table.completes_into_buffer)
        }
        #[cfg(not(feature = "posted-reads"))]
        {
            false
        }
    }

    /// What another thread waits on for the socket's input.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub fn input_wait(&self) -> Option<WaitOn> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.input_wait)(self.place()) })
    }

    /// Whether the stream holds input no read has taken yet (`StreamSocket::holds_unread`).
    #[cfg(all(
        any(feature = "secure-stream", feature = "app-link"),
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    pub fn holds_unread(&self) -> bool {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.holds_unread)(self.place()) })
    }

    /// Write as much of `bytes` as the stream takes (`StreamSocket::write`).
    pub fn write(&self, bytes: &[u8]) -> Result<usize, SocketFault> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.write)(self.place(), bytes) })
    }

    /// Write as much of `parts`, one after another, as the stream takes, in one call where its
    /// stack takes several buffers at once (`StreamSocket::write_gather`).
    #[cfg(any(test, wz_link_parks))]
    pub fn write_gather(&self, parts: &[&[u8]]) -> Result<usize, SocketFault> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.write_gather)(self.place(), parts) })
    }

    /// Whether a write of the stream may leave its rest standing on the stack, taken from the
    /// bytes it was handed later (`StreamSocket::COMPLETES_FROM_BUFFER`): never in a build without
    /// `posted-writes`, a constant there, so a link's posted-write paths fold away.
    pub fn completes_from_buffer(&self) -> bool {
        #[cfg(feature = "posted-writes")]
        {
            self.with_table(|table| table.write_posted.is_some())
        }
        #[cfg(not(feature = "posted-writes"))]
        {
            false
        }
    }

    /// Write `bytes` as far as the stack takes them and leave the rest standing, or take what the
    /// write standing completed with (`StreamSocket::write_posted`).
    ///
    /// # Safety
    ///
    /// The contract of `StreamSocket::write_posted` for `bytes`.
    pub unsafe fn write_posted(&self, bytes: &[u8]) -> Result<Option<usize>, SocketFault> {
        #[cfg(feature = "posted-writes")]
        {
            let posted = self.with_table(|table| {
                // SAFETY: as in `Self::wait_readable`; the caller keeps the posted write's
                // contract.
                table
                    .write_posted
                    .map(|write_posted| unsafe { write_posted(self.place(), bytes) })
            });
            if let Some(posted) = posted {
                return posted;
            }
        }
        // The provided form of `StreamSocket::write_posted`: a stream that writes in the call.
        self.write(bytes).map(Some)
    }

    /// End a write still standing (`StreamSocket::end_posted_write`): whether none stands now.
    pub fn end_posted_write(&self) -> bool {
        #[cfg(feature = "posted-writes")]
        {
            // SAFETY: as in `Self::wait_readable`.
            let ended = self.with_table(|table| {
                table
                    .end_posted_write
                    .map(|end_posted_write| unsafe { end_posted_write(self.place()) })
            });
            if let Some(ended) = ended {
                return ended;
            }
        }
        // A stream that writes in the call leaves none standing.
        true
    }

    /// Write `bytes`, a frame sent at the priority `lane`, as far as the stream takes them
    /// (`StreamSocket::write_lane`).
    #[cfg(feature = "quic")]
    pub fn write_lane(&self, bytes: &[u8], lane: Priority) -> Result<usize, SocketFault> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.write_lane)(self.place(), bytes, lane) })
    }

    /// The longest frame the connection carries apart from its streams, `None` for one that
    /// carries none (`StreamSocket::apart_mtu`).
    #[cfg(feature = "quic")]
    pub fn apart_mtu(&self) -> Option<usize> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.apart_mtu)(self.place()) })
    }

    /// Whether the connection carries every frame apart (`StreamSocket::apart_only`).
    #[cfg(feature = "quic")]
    pub fn apart_only(&self) -> bool {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.apart_only)(self.place()) })
    }

    /// Send `frame` apart from the streams, whole (`StreamSocket::send_apart`).
    #[cfg(feature = "quic")]
    pub fn send_apart(&self, frame: &[u8]) -> Result<bool, SocketFault> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.send_apart)(self.place(), frame) })
    }

    /// The session over the connection is established (`StreamSocket::session_established`).
    #[cfg(feature = "quic")]
    pub fn session_established(&self) {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.session_established)(self.place()) })
    }

    /// How long ago the connection last took a frame apart (`StreamSocket::ms_since_apart`).
    #[cfg(feature = "quic")]
    pub fn ms_since_apart(&self) -> Option<u64> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.ms_since_apart)(self.place()) })
    }

    /// How long until the stream is to be read whatever comes in (`StreamSocket::step_due_ms`).
    #[cfg(wz_link_steps)]
    pub fn step_due_ms(&self) -> Option<u64> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.step_due_ms)(self.place()) })
    }

    /// Whether the socket ever names such a time (`StreamSocket::keeps_timer`).
    #[cfg(wz_link_steps)]
    pub fn keeps_timer(&self) -> bool {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.keeps_timer)(self.place()) })
    }

    /// How long until the stream closes at its peer's expiry (`StreamSocket::expiry_left_ms`).
    #[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
    pub fn expiry_left_ms(&self) -> Option<u64> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.expiry_left_ms)(self.place()) })
    }

    /// Wait up to `timeout_us` for room on the stream (`StreamSocket::wait_writable`), or for the
    /// datagram socket to take another (`DatagramSocket::wait_to_send`).
    // Out of line where a program's transport is one of the place's types: each wait of a link would
    // carry the wait of every type.
    #[cfg_attr(feature = "app-link", inline(never))]
    pub fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.wait_writable)(self.place(), timeout_us) })
    }

    /// Wait up to `timeout_us` for room on the stream, its peer's leaving or, where `input`, its
    /// input (`StreamSocket::wait_to_write`).
    #[cfg(wz_waits_in_call)]
    pub fn wait_to_write(&self, timeout_us: u64, input: bool) -> (WriteWake, u64) {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.wait_to_write)(self.place(), timeout_us, input) })
    }

    /// Whether a link over the socket asks it for the room of each message
    /// (`DatagramSocket::ROOM_IS_ASKED`); a stream's link asks its own ring.
    #[cfg(feature = "app-link")]
    pub fn room_is_asked(&self) -> bool {
        self.with_table(|table| table.room_is_asked)
    }

    /// Have the stream answer room only while it can take `bytes` more
    /// (`StreamSocket::set_send_low_water`); a socket of another flow keeps nothing.
    pub fn set_send_low_water(&self, bytes: usize) {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.set_send_low_water)(self.place(), bytes) })
    }

    /// Read what the stream holds into `buf` without waiting (`StreamSocket::try_read_by`).
    pub fn try_read_by(
        &self,
        right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, SocketFault> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.try_read)(self.place(), right, buf) })
    }

    /// Take what a read posted into `buf` completed with, or post one
    /// (`StreamSocket::read_posted_by`).
    ///
    /// # Safety
    ///
    /// The contract of `StreamSocket::read_posted_by` for `buf`.
    pub unsafe fn read_posted_by(
        &self,
        right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, SocketFault> {
        #[cfg(feature = "posted-reads")]
        {
            // SAFETY: as in `Self::wait_readable`; the caller keeps the posted read's contract.
            self.with_table(|table| unsafe { (table.read_posted)(self.place(), right, buf) })
        }
        // The provided form of `StreamSocket::read_posted_by`, every socket's in such a build.
        #[cfg(not(feature = "posted-reads"))]
        {
            self.try_read_by(right, buf)
        }
    }

    /// Whether the stream holds its input in places of its own, read there
    /// (`StreamSocket::holds_its_input`).
    #[cfg(feature = "placed-reads")]
    pub fn holds_its_input(&self) -> bool {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.holds_input)(self.place()) })
    }

    /// The oldest input that lies in one piece, held where it lies (`StreamSocket::hold_input`).
    #[cfg(feature = "placed-reads")]
    pub fn hold_input(&self, right: ReadRight<'_>) -> Result<Option<HeldInput>, SocketFault> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.hold_input)(self.place(), right) })
    }

    /// Let go of the input held, its first `read` bytes read (`StreamSocket::let_go_input`).
    #[cfg(feature = "placed-reads")]
    pub fn let_go_input(&self, read: usize) -> bool {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.let_go_input)(self.place(), read) })
    }

    /// Whether a connection begun without waiting is made (`StreamSocket::connected`).
    pub fn connected(&mut self) -> Result<bool, SocketFault> {
        let rank = self.rank;
        let place = self.place_mut();
        // SAFETY: as in `Self::wait_readable`.
        P::with_table::<W, _>(rank, |table| unsafe { (table.connected)(place) })
    }

    /// Whether the socket carries the session's datagrams yet, its own layer's making stepped
    /// without waiting (`DatagramSocket::sealed`). A stream is made once it is connected, which
    /// its dial asks (`Self::connected`), so it answers made.
    #[cfg(feature = "dtls")]
    pub fn sealed(&self) -> Result<bool, SocketFault> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.sealed)(self.place()) })
    }

    /// End the stream's sending direction (`StreamSocket::shutdown`).
    pub fn shutdown(&self) {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.shutdown)(self.place()) })
    }

    /// Whether the peer has every byte written before the shutdown, as far as letting go of the
    /// stream is concerned (`StreamSocket::delivered`); `true` for a socket with no stream.
    pub fn delivered(&self) -> bool {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.delivered)(self.place()) })
    }

    /// Whether the stack still holds what the peer has not acknowledged of the stream
    /// (`StreamSocket::holds_sent`); `true` for a socket with no stream.
    pub fn holds_sent(&self) -> bool {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.holds_sent)(self.place()) })
    }

    /// What the stack counts of the stream's peer (`StreamSocket::peer_counts`); `None` for a socket
    /// with no stream.
    // Out of line as `Self::wait_writable` is.
    #[cfg_attr(feature = "app-link", inline(never))]
    pub fn peer_counts(&self) -> Option<crate::session_drive::PeerCounts> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.peer_counts)(self.place()) })
    }

    /// Whether the peer reads every byte it was sent though the stream is let go of first
    /// (`StreamSocket::end_spares_unread`); `true` for a socket with no stream.
    #[cfg(feature = "unixsock-stream")]
    pub fn end_spares_unread(&self) -> bool {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.end_spares_unread)(self.place()) })
    }

    /// The two ends of a stream's connection (`StreamSocket::ends`); `None` for a datagram
    /// socket, which has no connection.
    pub fn ends(&self) -> Option<StreamEnds<'_>> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.ends)(self.place()) })
    }

    /// The NICs that hold `address`, as the socket's stack knows them
    /// (`StreamSocket::interfaces_of`, `DatagramSocket::interfaces_of`); `false`, naming none, for
    /// a serial line.
    #[cfg(feature = "link-interfaces")]
    pub(crate) fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.interfaces_of)(self.place(), address, each) })
    }

    /// The zid of the key the peer proved, for a secure channel.
    pub fn peer_credential_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.peer_credential_zid)(self.place()) })
    }

    /// The TCP connection the stream is (`StreamSocket::tcp_connection`); none for a socket of
    /// another flow, and for every socket of a build whose batch rule reads no connection
    /// (`TcpLinkMtu::READS_CONNECTION`), which links no read of one.
    pub fn tcp_connection(&self) -> Option<TcpConnection> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.tcp_connection)(self.place()) })
    }

    /// The common name of the certificate the peer presented, for a secure channel
    /// (`StreamSocket::peer_common_name`); none for a socket of another flow.
    #[cfg(all(
        feature = "peer-cert-names",
        feature = "secure-stream",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    pub(crate) fn peer_common_name(&self, read: &mut dyn FnMut(&str)) {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.peer_common_name)(self.place(), read) })
    }

    /// Whether a write returns without waiting for the stream (`StreamSocket::WRITES_NOW`).
    pub fn writes_now(&self) -> bool {
        self.with_table(|table| table.writes_now)
    }

    /// Whether the stream's stack resets its connection when it is let go of over unread input
    /// (`StreamSocket::CLOSE_WITH_UNREAD_RESETS`): a constant where the place names the stream's
    /// type, so a link's read of its peer at its close folds away over a stream that resets
    /// nothing.
    pub fn close_with_unread_resets(&self) -> bool {
        self.with_table(|table| table.close_with_unread_resets)
    }

    /// Whether a write that answers nothing taken may have begun its bytes
    /// (`StreamSocket::TAKES_UNCOUNTED`): only a secure channel's does.
    #[cfg(not(feature = "keeps-rest"))]
    pub fn takes_uncounted(&self) -> bool {
        #[cfg(feature = "secure-stream")]
        return self.with_table(|table| table.takes_uncounted);
        #[cfg(not(feature = "secure-stream"))]
        false
    }

    /// Whether a read short of its room says nothing of what lies behind it
    /// (`StreamSocket::READS_RECORDS`): only a secure channel's does.
    #[inline(always)]
    pub fn reads_records(&self) -> bool {
        #[cfg(feature = "secure-stream")]
        return self.with_table(|table| table.reads_records);
        #[cfg(not(feature = "secure-stream"))]
        false
    }

    /// What another thread waits on for the room [`Self::wait_writable`] waits for.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub fn room_wait(&self) -> Option<WaitOn> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.room_wait)(self.place()) })
    }

    /// Whether what the calling thread sends waits for a step of the program's
    /// (`StreamSocket::left_to_step`).
    #[cfg(feature = "app-link")]
    pub fn left_to_step(&self, stepped: bool) -> Option<bool> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.left_to_step)(self.place(), stepped) })
    }

    /// The address a datagram socket is bound to; `None` for a stream, whose ends say it.
    pub fn local(&self) -> Option<SocketAddr> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.local)(self.place(), None) })
    }

    /// The address a datagram socket is named by toward `peer` (`DatagramSocket::local_toward`);
    /// `None` for a stream.
    pub(crate) fn local_toward(&self, peer: SocketAddr) -> Option<SocketAddr> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.local)(self.place(), Some(peer)) })
    }

    /// Whether a datagram link over the socket to `peer` names both its ends in the rows of the
    /// build (`crate::udp_link::datagram_ends_fit`). Asked of a datagram socket alone: a stream's
    /// ends say it ([`Self::ends`]).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn datagram_ends_fit(&self, peer: Option<SocketAddr>) -> bool {
        // A datagram socket's table always names its address; the unspecified one stands for none.
        let local = |peer| {
            self.local_toward(peer)
                .unwrap_or(SocketAddr::new(core::net::Ipv4Addr::UNSPECIFIED.into(), 0))
        };
        // A kind of a longer scheme than `udp` writes longer ends than `udp`'s bounds admit.
        #[cfg(any(feature = "dtls", feature = "raweth"))]
        if self.datagram_link().kind != wz_session_core::link::LinkKind::Udp {
            return peer.is_none_or(|peer| {
                crate::udp_link::kind_ends_fit(self.datagram_link().kind, local(peer), peer)
            });
        }
        datagram_fits(self.with_table(|table| table.ipv6), local, peer)
    }

    /// What a link over the socket is (`DatagramSocket::LINK`): its kind and the longest frame
    /// one of its datagrams carries.
    #[cfg(any(feature = "dtls", feature = "raweth"))]
    pub(crate) fn datagram_link(&self) -> crate::udp_link::DatagramLink {
        self.with_table(|table| table.link)
    }

    /// Send one datagram to `to` (`DatagramSocket::send_to`).
    pub fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), SocketFault> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.send_to)(self.place(), to, bytes) })
    }

    /// Whether a waiting receive gives up (`DatagramSocket::times_out`).
    pub fn times_out(&self) -> bool {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.times_out)(self.place()) })
    }

    /// Hold the caller up to `timeout_us` microseconds, measured (`DatagramSocket::hold_for`):
    /// whether the socket could, and what the hold took; `(false, 0)` for a stream.
    #[cfg(feature = "fragment-pacing")]
    pub fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.hold_for)(self.place(), timeout_us) })
    }

    /// Whether the socket's receive timeout can be set
    /// (`DatagramSocket::CAN_SET_RECEIVE_TIMEOUT`).
    pub fn can_set_receive_timeout(&self) -> bool {
        self.with_table(|table| table.can_set_receive_timeout)
    }

    /// Bound every blocking receive by `ms` (`DatagramSocket::set_receive_timeout`).
    pub fn set_receive_timeout(&self, ms: c_int) -> bool {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.set_receive_timeout)(self.place(), ms) })
    }

    /// Wait for a datagram and take it (`DatagramSocket::recv_waiting_by`).
    pub fn recv_waiting_by(
        &self,
        right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, SocketFault> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.recv_waiting)(self.place(), right, buf) })
    }

    /// Take a queued datagram without waiting (`DatagramSocket::try_recv_by`).
    pub fn try_recv_by(
        &self,
        right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, SocketFault> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.try_recv)(self.place(), right, buf) })
    }

    /// Take what a receive posted into `buf` completed with, or post one
    /// (`DatagramSocket::recv_posted_by`).
    ///
    /// # Safety
    ///
    /// The contract of `DatagramSocket::recv_posted_by` for `buf`.
    pub unsafe fn recv_posted_by(
        &self,
        right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, SocketFault> {
        #[cfg(feature = "posted-reads")]
        {
            // SAFETY: as in `Self::wait_readable`; the caller keeps the posted receive's contract.
            self.with_table(|table| unsafe { (table.recv_posted)(self.place(), right, buf) })
        }
        // The provided form of `DatagramSocket::recv_posted_by`, every socket's in such a build.
        #[cfg(not(feature = "posted-reads"))]
        {
            self.try_recv_by(right, buf)
        }
    }

    /// Whether a datagram for the link was taken off the stack already
    /// (`DatagramSocket::holds_datagram`).
    pub fn holds_datagram(&self) -> bool {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.holds_datagram)(self.place()) })
    }

    /// Whether a read of the link took a new source off a socket it shares with its port, which
    /// waits for the port (`DatagramSocket::holds_port_source`).
    #[cfg(feature = "udp-listen")]
    pub fn holds_port_source(&self) -> bool {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.holds_port_source)(self.place()) })
    }

    /// Whether a datagram of the link's may wait where its last read did not look
    /// (`DatagramSocket::may_hold_unread`).
    #[cfg(feature = "udp-listen")]
    pub fn may_hold_unread(&self, starved: bool) -> bool {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.may_hold_unread)(self.place(), starved) })
    }

    /// Whether the link put an end to another of its peer's at its address, which is not gone yet
    /// (`DatagramSocket::behind_another`).
    #[cfg(feature = "udp-listen")]
    pub fn behind_another(&self) -> bool {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.behind_another)(self.place()) })
    }

    /// Have `waker` woken for a datagram of the link's another reader of the socket it shares with
    /// its port takes off it (`DatagramSocket::wake_on_input`).
    #[cfg(feature = "udp-listen")]
    pub fn wake_on_input(&self, waker: &core::task::Waker) {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.wake_on_input)(self.place(), waker) })
    }

    /// Whether the socket lends each datagram where it queued it
    /// (`DatagramSocket::LENT_CAPACITY`).
    pub fn lends_in_place(&self) -> bool {
        self.lent_capacity() != 0
    }

    /// The longest datagram the socket lends where it queued it, `0` for a socket that lends none.
    pub(crate) fn lent_capacity(&self) -> usize {
        self.with_table(|table| table.lent_capacity)
    }

    /// Lend the oldest queued datagram to `f` where the socket holds it
    /// (`DatagramSocket::lend_recv`).
    pub fn lend_recv(&self, f: OnDatagram<'_>) -> Result<bool, SocketFault> {
        // SAFETY: as in `Self::wait_readable`.
        self.with_table(|table| unsafe { (table.lend_recv)(self.place(), f) })
    }
}

impl<P: PlacedSockets, F: CellFlag, W> Drop for ErasedSocket<P, F, W> {
    fn drop(&mut self) {
        let rank = self.rank;
        let place = self.place_mut();
        // SAFETY: the place holds the socket of the type at `rank`, dropped here once: nothing
        // reads it after.
        P::with_table::<AnySide, ()>(rank, |table| unsafe { (table.drop)(place) });
    }
}

/// Drop the `S` in `place`.
///
/// # Safety
///
/// `place` holds a live `S`, read by nothing after.
unsafe fn drop_socket<S>(place: &mut SocketPlace) {
    // SAFETY: the caller's contract.
    unsafe { core::ptr::drop_in_place(socket_mut::<S>(place)) }
}

/// A stream's failure as the link acts on it: its link ends, for the cause the stream names.
// Out of line: each call of the stream that can fail maps its failure, and each inlined carried
// the reading of the cause of its own.
#[inline(never)]
fn stream_fault<S: StreamSocket>(error: S::Error) -> SocketFault {
    SocketFault {
        lost: Some(S::lost_cause_of(&error)),
        lost_datagram: None,
    }
}

/// A datagram socket's failure to receive as the link acts on it: an end of its link only where
/// the socket says so.
// Out of line: each receive maps its failure, and each inlined carried the reading of the cause of
// its own.
#[inline(never)]
fn datagram_fault<S: DatagramSocket>(error: S::Error) -> SocketFault {
    SocketFault {
        lost: S::lost_cause_of(&error),
        lost_datagram: None,
    }
}

/// Why a stack refused the datagram `loss` lost alone, with the number `code` it gave: no room to
/// send where that is why, whatever number the stack says it by.
#[cfg(feature = "call-cause")]
fn refused_for(loss: DatagramLoss, code: Option<i32>) -> wz_session_core::link::LinkCause {
    use wz_session_core::link::LinkCause;
    let told = code.map_or(
        LinkCause::new(LinkCauseKind::Other, 0),
        LinkCause::of_os_error,
    );
    match loss {
        DatagramLoss::NoRoom => LinkCause::new(LinkCauseKind::SendRoom, told.native),
        DatagramLoss::Oversize | DatagramLoss::Refused => told,
    }
}

/// A datagram socket's failure to send as the link acts on it, which is one of the two: the
/// datagram alone was lost and the link stands, or the socket sends no more and the link ends,
/// for the cause the socket names or a failure it gave no number of. No link stands that writes
/// nothing.
#[cold]
#[inline(never)]
fn datagram_send_fault<S: DatagramSocket>(error: S::Error) -> SocketFault {
    let lost_datagram = S::lost_datagram(&error);
    // A datagram lost alone leaves the link standing, so nothing but the write that lost it is ever
    // told the stack's number.
    #[cfg(feature = "call-cause")]
    if let Some(loss) = lost_datagram {
        wz_session_core::write_failure::send_refused(refused_for(loss, S::error_code(&error)));
    }
    SocketFault {
        lost: match lost_datagram {
            Some(_) => None,
            #[cfg(feature = "dtls")]
            None => Some(S::unsealed_cause_of(&error)),
            #[cfg(not(feature = "dtls"))]
            None => Some(S::lost_cause_of(&error).unwrap_or(LostCause::OsError(0))),
        },
        lost_datagram,
    }
}

// The stream's calls. Each: the caller's contract is that `place` holds a live `S`.

unsafe fn stream_wait_readable<S: StreamSocket>(place: &SocketPlace, timeout_ms: c_int) {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.wait_readable(timeout_ms);
}

#[cfg(feature = "posted-reads")]
unsafe fn stream_wait_readable_by<S: StreamSocket>(
    place: &SocketPlace,
    right: ReadRight<'_>,
    timeout_ms: c_int,
) {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.wait_readable_by(right, timeout_ms);
}

#[cfg(feature = "posted-reads")]
unsafe fn stream_posted_read<S: StreamSocket>(place: &SocketPlace) -> PostedRead {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.posted_read()
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
unsafe fn stream_input_wait<S: StreamSocket>(place: &SocketPlace) -> Option<WaitOn> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.input_wait()
}

#[cfg(all(
    any(feature = "secure-stream", feature = "app-link"),
    feature = "alloc",
    not(feature = "session-slot")
))]
unsafe fn stream_holds_unread<S: StreamSocket>(place: &SocketPlace) -> bool {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.holds_unread()
}

#[cfg(all(
    any(feature = "secure-stream", feature = "app-link"),
    feature = "alloc",
    not(feature = "session-slot")
))]
unsafe fn no_holds_unread(_: &SocketPlace) -> bool {
    false
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
unsafe fn stream_room_wait<S: StreamSocket>(place: &SocketPlace) -> Option<WaitOn> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.room_wait()
}

#[cfg(feature = "app-link")]
unsafe fn stream_left_to_step<S: StreamSocket>(place: &SocketPlace, stepped: bool) -> Option<bool> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.left_to_step(stepped)
}

unsafe fn stream_write<S: StreamSocket>(
    place: &SocketPlace,
    bytes: &[u8],
) -> Result<usize, SocketFault> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }
        .write(bytes)
        .map_err(stream_fault::<S>)
}

#[cfg(any(test, wz_link_parks))]
unsafe fn stream_write_gather<S: StreamSocket>(
    place: &SocketPlace,
    parts: &[&[u8]],
) -> Result<usize, SocketFault> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }
        .write_gather(parts)
        .map_err(stream_fault::<S>)
}

#[cfg(feature = "posted-writes")]
unsafe fn stream_write_posted<S: StreamSocket>(
    place: &SocketPlace,
    bytes: &[u8],
) -> Result<Option<usize>, SocketFault> {
    // SAFETY: the caller's contract, and the caller of `ErasedSocket::write_posted` keeps the
    // posted write's.
    unsafe { socket::<S>(place).write_posted(bytes) }.map_err(stream_fault::<S>)
}

#[cfg(feature = "posted-writes")]
unsafe fn stream_end_posted_write<S: StreamSocket>(place: &SocketPlace) -> bool {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.end_posted_write()
}

#[cfg(feature = "quic")]
unsafe fn stream_write_lane<S: StreamSocket>(
    place: &SocketPlace,
    bytes: &[u8],
    lane: Priority,
) -> Result<usize, SocketFault> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }
        .write_lane(bytes, lane)
        .map_err(stream_fault::<S>)
}

#[cfg(feature = "quic")]
unsafe fn stream_apart_mtu<S: StreamSocket>(place: &SocketPlace) -> Option<usize> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.apart_mtu()
}

#[cfg(feature = "quic")]
unsafe fn stream_apart_only<S: StreamSocket>(place: &SocketPlace) -> bool {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.apart_only()
}

#[cfg(feature = "quic")]
unsafe fn stream_send_apart<S: StreamSocket>(
    place: &SocketPlace,
    frame: &[u8],
) -> Result<bool, SocketFault> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }
        .send_apart(frame)
        .map_err(stream_fault::<S>)
}

#[cfg(feature = "quic")]
unsafe fn stream_session_established<S: StreamSocket>(place: &SocketPlace) {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.session_established()
}

#[cfg(feature = "quic")]
unsafe fn stream_ms_since_apart<S: StreamSocket>(place: &SocketPlace) -> Option<u64> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.ms_since_apart()
}

#[cfg(wz_link_steps)]
unsafe fn stream_step_due_ms<S: StreamSocket>(place: &SocketPlace) -> Option<u64> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.step_due_ms()
}

#[cfg(wz_link_steps)]
unsafe fn stream_keeps_timer<S: StreamSocket>(place: &SocketPlace) -> bool {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.keeps_timer()
}

#[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
unsafe fn stream_expiry_left_ms<S: StreamSocket>(place: &SocketPlace) -> Option<u64> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.expiry_left_ms()
}

unsafe fn stream_wait_writable<S: StreamSocket>(
    place: &SocketPlace,
    timeout_us: u64,
) -> (bool, u64) {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.wait_writable(timeout_us)
}

#[cfg(wz_waits_in_call)]
unsafe fn stream_wait_to_write<S: StreamSocket>(
    place: &SocketPlace,
    timeout_us: u64,
    input: bool,
) -> (WriteWake, u64) {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.wait_to_write(timeout_us, input)
}

unsafe fn stream_set_send_low_water<S: StreamSocket>(place: &SocketPlace, bytes: usize) {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.set_send_low_water(bytes)
}

unsafe fn stream_try_read<S: StreamSocket>(
    place: &SocketPlace,
    right: ReadRight<'_>,
    buf: &mut [u8],
) -> Result<Option<usize>, SocketFault> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }
        .try_read_by(right, buf)
        .map_err(stream_fault::<S>)
}

#[cfg(feature = "posted-reads")]
unsafe fn stream_read_posted<S: StreamSocket>(
    place: &SocketPlace,
    right: ReadRight<'_>,
    buf: &mut [u8],
) -> Result<Option<usize>, SocketFault> {
    // SAFETY: the caller's contract, and the caller of `ErasedSocket::read_posted_by` keeps the
    // posted read's.
    unsafe { socket::<S>(place).read_posted_by(right, buf) }.map_err(stream_fault::<S>)
}

#[cfg(feature = "placed-reads")]
unsafe fn stream_holds_input<S: StreamSocket>(place: &SocketPlace) -> bool {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.holds_its_input()
}

#[cfg(feature = "placed-reads")]
unsafe fn no_input_held(_: &SocketPlace) -> bool {
    false
}

#[cfg(feature = "placed-reads")]
unsafe fn stream_hold_input<S: StreamSocket>(
    place: &SocketPlace,
    right: ReadRight<'_>,
) -> Result<Option<HeldInput>, SocketFault> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }
        .hold_input(right)
        .map_err(stream_fault::<S>)
}

#[cfg(feature = "placed-reads")]
unsafe fn stream_let_go_input<S: StreamSocket>(place: &SocketPlace, read: usize) -> bool {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.let_go_input(read)
}

#[cfg(feature = "placed-reads")]
unsafe fn no_input(_: &SocketPlace, _: ReadRight<'_>) -> Result<Option<HeldInput>, SocketFault> {
    Ok(None)
}

#[cfg(feature = "placed-reads")]
unsafe fn no_input_to_let_go(_: &SocketPlace, _: usize) -> bool {
    false
}

unsafe fn stream_connected<S: StreamSocket>(place: &mut SocketPlace) -> Result<bool, SocketFault> {
    // SAFETY: the caller's contract.
    unsafe { socket_mut::<S>(place) }
        .connected()
        .map_err(stream_fault::<S>)
}

unsafe fn stream_shutdown<S: StreamSocket>(place: &SocketPlace) {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.shutdown();
}

unsafe fn stream_delivered<S: StreamSocket>(place: &SocketPlace) -> bool {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.delivered()
}

unsafe fn stream_holds_sent<S: StreamSocket>(place: &SocketPlace) -> bool {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.holds_sent()
}

unsafe fn stream_peer_counts<S: StreamSocket>(
    place: &SocketPlace,
) -> Option<crate::session_drive::PeerCounts> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.peer_counts()
}

#[cfg(feature = "unixsock-stream")]
unsafe fn stream_end_spares_unread<S: StreamSocket>(place: &SocketPlace) -> bool {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.end_spares_unread()
}

unsafe fn stream_ends<S: StreamSocket + 'static>(place: &SocketPlace) -> Option<StreamEnds<'_>> {
    // SAFETY: the caller's contract.
    Some(unsafe { socket::<S>(place) }.ends())
}

#[cfg(feature = "link-interfaces")]
unsafe fn stream_interfaces_of<S: StreamSocket>(
    place: &SocketPlace,
    address: IpAddr,
    each: &mut dyn FnMut(&str),
) -> bool {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.interfaces_of(address, each)
}

unsafe fn stream_peer_credential_zid<S: StreamSocket>(
    place: &SocketPlace,
) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.peer_credential_zid()
}

unsafe fn stream_tcp_connection<S: StreamSocket>(place: &SocketPlace) -> Option<TcpConnection> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.tcp_connection()
}

#[cfg(all(
    feature = "peer-cert-names",
    feature = "secure-stream",
    feature = "alloc",
    not(feature = "session-slot")
))]
unsafe fn stream_peer_common_name<S: StreamSocket>(
    place: &SocketPlace,
    read: &mut dyn FnMut(&str),
) {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.peer_common_name(read);
}

/// A serial line's failure as the link acts on it: its link ends, for the cause the line names.
#[cfg(feature = "serial")]
fn line_fault<S: SerialDevice>(error: S::Error) -> SocketFault {
    SocketFault {
        lost: Some(S::lost_cause_of(&error)),
        lost_datagram: None,
    }
}

// The serial line's calls. Each: the caller's contract is that `place` holds a live `S`.

#[cfg(feature = "serial")]
unsafe fn line_wait_readable<S: SerialDevice>(place: &SocketPlace, timeout_ms: c_int) {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.wait_readable(timeout_ms);
}

#[cfg(all(feature = "serial", feature = "posted-reads"))]
unsafe fn line_wait_readable_by<S: SerialDevice>(
    place: &SocketPlace,
    _right: ReadRight<'_>,
    timeout_ms: c_int,
) {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.wait_readable(timeout_ms);
}

#[cfg(all(feature = "serial", feature = "alloc", not(feature = "session-slot")))]
unsafe fn line_input_wait<S: SerialDevice>(place: &SocketPlace) -> Option<WaitOn> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.input_wait()
}

#[cfg(all(feature = "serial", feature = "alloc", not(feature = "session-slot")))]
unsafe fn line_room_wait<S: SerialDevice>(place: &SocketPlace) -> Option<WaitOn> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.room_wait()
}

#[cfg(feature = "serial")]
unsafe fn line_write<S: SerialDevice>(
    place: &SocketPlace,
    bytes: &[u8],
) -> Result<usize, SocketFault> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }
        .write(bytes)
        .map_err(line_fault::<S>)
}

// A line takes several buffers as it takes one, a write each, up to the first it did not take
// whole.
#[cfg(all(feature = "serial", any(test, wz_link_parks)))]
unsafe fn line_write_gather<S: SerialDevice>(
    place: &SocketPlace,
    parts: &[&[u8]],
) -> Result<usize, SocketFault> {
    let mut taken = 0usize;
    for part in parts {
        // SAFETY: the caller's contract.
        let took = unsafe { line_write::<S>(place, part) }?;
        taken = taken.saturating_add(took);
        if took < part.len() {
            break;
        }
    }
    Ok(taken)
}

// A line carries one stream of bytes, every priority's.
#[cfg(all(feature = "serial", feature = "quic"))]
unsafe fn line_write_lane<S: SerialDevice>(
    place: &SocketPlace,
    bytes: &[u8],
    _lane: Priority,
) -> Result<usize, SocketFault> {
    // SAFETY: the caller's contract.
    unsafe { line_write::<S>(place, bytes) }
}

#[cfg(feature = "serial")]
unsafe fn line_wait_writable<S: SerialDevice>(place: &SocketPlace, timeout_us: u64) -> (bool, u64) {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.wait_writable(timeout_us)
}

/// A line has no end to tell of: its wait is for room alone.
#[cfg(all(feature = "serial", wz_waits_in_call))]
unsafe fn line_wait_to_write<S: SerialDevice>(
    place: &SocketPlace,
    timeout_us: u64,
    _input: bool,
) -> (WriteWake, u64) {
    // SAFETY: the caller's contract.
    let (room, took_us) = unsafe { line_wait_writable::<S>(place, timeout_us) };
    (WriteWake::of_room(room), took_us)
}

#[cfg(feature = "serial")]
unsafe fn line_try_read<S: SerialDevice>(
    place: &SocketPlace,
    _right: ReadRight<'_>,
    buf: &mut [u8],
) -> Result<Option<usize>, SocketFault> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }
        .try_read(buf)
        .map_err(line_fault::<S>)
}

// The datagram socket's calls. Each: the caller's contract is that `place` holds a live `S`.

unsafe fn datagram_wait_readable<S: DatagramSocket>(place: &SocketPlace, timeout_ms: c_int) {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.wait_readable(timeout_ms);
}

#[cfg(feature = "posted-reads")]
unsafe fn datagram_wait_readable_by<S: DatagramSocket>(
    place: &SocketPlace,
    right: ReadRight<'_>,
    timeout_ms: c_int,
) {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.wait_readable_by(right, timeout_ms);
}

#[cfg(feature = "posted-reads")]
unsafe fn datagram_posted_read<S: DatagramSocket>(place: &SocketPlace) -> PostedRead {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.posted_read()
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
unsafe fn datagram_input_wait<S: DatagramSocket>(place: &SocketPlace) -> Option<WaitOn> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.input_wait()
}

unsafe fn datagram_local<S: DatagramSocket>(
    place: &SocketPlace,
    peer: Option<SocketAddr>,
) -> Option<SocketAddr> {
    // SAFETY: the caller's contract.
    let socket = unsafe { socket::<S>(place) };
    Some(match peer {
        Some(peer) => socket.local_toward(peer),
        None => socket.local(),
    })
}

#[cfg(feature = "link-interfaces")]
unsafe fn datagram_interfaces_of<S: DatagramSocket>(
    place: &SocketPlace,
    address: IpAddr,
    each: &mut dyn FnMut(&str),
) -> bool {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.interfaces_of(address, each)
}

unsafe fn datagram_send_to<S: DatagramSocket>(
    place: &SocketPlace,
    to: SocketAddr,
    bytes: &[u8],
) -> Result<(), SocketFault> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }
        .send_to(to, bytes)
        .map_err(datagram_send_fault::<S>)
}

unsafe fn datagram_times_out<S: DatagramSocket>(place: &SocketPlace) -> bool {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.times_out()
}

#[cfg(any(
    feature = "app-link",
    feature = "fragment-pacing",
    wz_sends_wait,
    wz_room_promises
))]
unsafe fn datagram_wait_to_send<S: DatagramSocket>(
    place: &SocketPlace,
    timeout_us: u64,
) -> (bool, u64) {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.wait_to_send(timeout_us)
}

#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    any(
        feature = "app-link",
        feature = "fragment-pacing",
        feature = "keeps-rest"
    )
))]
unsafe fn datagram_send_wait<S: DatagramSocket>(place: &SocketPlace) -> Option<WaitOn> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.send_wait()
}

#[cfg(feature = "fragment-pacing")]
unsafe fn datagram_hold_for<S: DatagramSocket>(
    place: &SocketPlace,
    timeout_us: u64,
) -> (bool, u64) {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.hold_for(timeout_us)
}

unsafe fn datagram_set_receive_timeout<S: DatagramSocket>(place: &SocketPlace, ms: c_int) -> bool {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.set_receive_timeout(ms)
}

unsafe fn datagram_recv_waiting<S: DatagramSocket>(
    place: &SocketPlace,
    right: ReadRight<'_>,
    buf: &mut [u8],
) -> Result<Option<Received>, SocketFault> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }
        .recv_waiting_by(right, buf)
        .map_err(datagram_fault::<S>)
}

unsafe fn datagram_try_recv<S: DatagramSocket>(
    place: &SocketPlace,
    right: ReadRight<'_>,
    buf: &mut [u8],
) -> Result<Option<Received>, SocketFault> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }
        .try_recv_by(right, buf)
        .map_err(datagram_fault::<S>)
}

#[cfg(feature = "posted-reads")]
unsafe fn datagram_recv_posted<S: DatagramSocket>(
    place: &SocketPlace,
    right: ReadRight<'_>,
    buf: &mut [u8],
) -> Result<Option<Received>, SocketFault> {
    // SAFETY: the caller's contract, and the caller of `ErasedSocket::recv_posted_by` keeps the
    // posted receive's.
    unsafe { socket::<S>(place).recv_posted_by(right, buf) }.map_err(datagram_fault::<S>)
}

#[cfg(feature = "dtls")]
unsafe fn datagram_step_due_ms<S: DatagramSocket>(place: &SocketPlace) -> Option<u64> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.step_due_ms()
}

#[cfg(feature = "dtls")]
unsafe fn datagram_keeps_timer<S: DatagramSocket>(place: &SocketPlace) -> bool {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.keeps_timer()
}

#[cfg(feature = "dtls")]
unsafe fn datagram_sealed<S: DatagramSocket>(place: &SocketPlace) -> Result<bool, SocketFault> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }
        .sealed()
        .map_err(|error| SocketFault {
            lost: Some(S::unsealed_cause_of(&error)),
            lost_datagram: None,
        })
}

#[cfg(feature = "app-link")]
unsafe fn datagram_left_to_step<S: DatagramSocket>(
    place: &SocketPlace,
    stepped: bool,
) -> Option<bool> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.left_to_step(stepped)
}

unsafe fn datagram_holds_datagram<S: DatagramSocket>(place: &SocketPlace) -> bool {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.holds_datagram()
}

#[cfg(feature = "udp-listen")]
unsafe fn datagram_holds_port_source<S: DatagramSocket>(place: &SocketPlace) -> bool {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.holds_port_source()
}

#[cfg(feature = "udp-listen")]
unsafe fn datagram_may_hold_unread<S: DatagramSocket>(place: &SocketPlace, starved: bool) -> bool {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.may_hold_unread(starved)
}

#[cfg(feature = "udp-listen")]
unsafe fn datagram_behind_another<S: DatagramSocket>(place: &SocketPlace) -> bool {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.behind_another()
}

#[cfg(feature = "udp-listen")]
unsafe fn datagram_wake_on_input<S: DatagramSocket>(
    place: &SocketPlace,
    waker: &core::task::Waker,
) {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }.wake_on_input(waker);
}

unsafe fn datagram_lend_recv<S: DatagramSocket>(
    place: &SocketPlace,
    f: OnDatagram<'_>,
) -> Result<bool, SocketFault> {
    // SAFETY: the caller's contract.
    unsafe { socket::<S>(place) }
        .lend_recv(f)
        .map_err(datagram_fault::<S>)
}

// The other flow's calls, one body each for every table: none reads the place.

unsafe fn no_write(_: &SocketPlace, _: &[u8]) -> Result<usize, SocketFault> {
    Err(SocketFault::WRONG_FLOW)
}

#[cfg(any(test, wz_link_parks))]
unsafe fn no_write_gather(_: &SocketPlace, _: &[&[u8]]) -> Result<usize, SocketFault> {
    Err(SocketFault::WRONG_FLOW)
}

#[cfg(feature = "quic")]
unsafe fn no_write_lane(_: &SocketPlace, _: &[u8], _: Priority) -> Result<usize, SocketFault> {
    Err(SocketFault::WRONG_FLOW)
}

#[cfg(feature = "quic")]
unsafe fn no_apart_mtu(_: &SocketPlace) -> Option<usize> {
    None
}

#[cfg(feature = "quic")]
unsafe fn no_session_established(_: &SocketPlace) {}

#[cfg(feature = "quic")]
unsafe fn no_apart_only(_: &SocketPlace) -> bool {
    false
}

#[cfg(feature = "quic")]
unsafe fn no_send_apart(_: &SocketPlace, _: &[u8]) -> Result<bool, SocketFault> {
    Err(SocketFault::WRONG_FLOW)
}

// No time of a socket with no timer and no carriage apart: a QUIC build's datagram and line
// tables, and a line's in a build whose links keep a timer.
#[cfg(any(feature = "quic", all(wz_link_steps, feature = "serial")))]
unsafe fn no_ms(_: &SocketPlace) -> Option<u64> {
    None
}

// No program steps a serial line.
#[cfg(all(feature = "app-link", feature = "serial"))]
unsafe fn no_step(_: &SocketPlace, _: bool) -> Option<bool> {
    None
}

// No timer of a socket whose kind keeps none in this build.
#[cfg(all(wz_link_steps, any(not(feature = "dtls"), feature = "serial")))]
unsafe fn no_timer(_: &SocketPlace) -> bool {
    false
}

// No date of a socket that is no secure channel's.
#[cfg(all(feature = "link-expiry", not(feature = "session-slot")))]
unsafe fn no_expiry(_: &SocketPlace) -> Option<u64> {
    None
}

#[cfg(not(any(
    feature = "app-link",
    feature = "fragment-pacing",
    wz_sends_wait,
    wz_room_promises
)))]
unsafe fn no_room(_: &SocketPlace, _: u64) -> (bool, u64) {
    (true, 0)
}

#[cfg(wz_waits_in_call)]
unsafe fn no_wait_to_write(_: &SocketPlace, _: u64, _: bool) -> (WriteWake, u64) {
    (WriteWake::Room, 0)
}

unsafe fn no_read(
    _: &SocketPlace,
    _: ReadRight<'_>,
    _: &mut [u8],
) -> Result<Option<usize>, SocketFault> {
    Err(SocketFault::WRONG_FLOW)
}

#[cfg(all(feature = "serial", feature = "posted-reads"))]
unsafe fn no_posted_read(_: &SocketPlace) -> PostedRead {
    PostedRead::None
}

unsafe fn no_connection(_: &mut SocketPlace) -> Result<bool, SocketFault> {
    Ok(true)
}

// A stream or a line is made by its connection, which carries the link from then on.
#[cfg(feature = "dtls")]
unsafe fn no_seal(_: &SocketPlace) -> Result<bool, SocketFault> {
    Ok(true)
}

unsafe fn no_shutdown(_: &SocketPlace) {}

// A socket with no stream has no shutdown to deliver behind.
unsafe fn no_delivery(_: &SocketPlace) -> bool {
    true
}

// Nor does its peer's stack acknowledge what it is sent.
unsafe fn no_counts(_: &SocketPlace) -> Option<crate::session_drive::PeerCounts> {
    None
}

unsafe fn no_low_water(_: &SocketPlace, _: usize) {}

unsafe fn no_ends(_: &SocketPlace) -> Option<StreamEnds<'_>> {
    None
}

#[cfg(all(feature = "link-interfaces", feature = "serial"))]
unsafe fn no_interfaces(_: &SocketPlace, _: IpAddr, _: &mut dyn FnMut(&str)) -> bool {
    false
}

unsafe fn no_credential(_: &SocketPlace) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
    None
}

unsafe fn no_tcp_connection(_: &SocketPlace) -> Option<TcpConnection> {
    None
}

#[cfg(all(
    feature = "peer-cert-names",
    feature = "secure-stream",
    feature = "alloc",
    not(feature = "session-slot")
))]
unsafe fn no_common_name(_: &SocketPlace, _: &mut dyn FnMut(&str)) {}

#[cfg(all(
    feature = "alloc",
    not(feature = "session-slot"),
    not(any(
        feature = "app-link",
        feature = "fragment-pacing",
        feature = "keeps-rest"
    ))
))]
unsafe fn no_wait(_: &SocketPlace) -> Option<WaitOn> {
    None
}

unsafe fn no_local(_: &SocketPlace, _: Option<SocketAddr>) -> Option<SocketAddr> {
    None
}

unsafe fn no_send_to(_: &SocketPlace, _: SocketAddr, _: &[u8]) -> Result<(), SocketFault> {
    Err(SocketFault::WRONG_FLOW)
}

unsafe fn no_answer(_: &SocketPlace) -> bool {
    false
}

#[cfg(feature = "udp-listen")]
unsafe fn no_unread_answer(_: &SocketPlace, _: bool) -> bool {
    false
}

#[cfg(feature = "udp-listen")]
unsafe fn no_wake_on_input(_: &SocketPlace, _: &core::task::Waker) {}

#[cfg(feature = "fragment-pacing")]
unsafe fn no_hold(_: &SocketPlace, _: u64) -> (bool, u64) {
    (false, 0)
}

unsafe fn no_receive_timeout(_: &SocketPlace, _: c_int) -> bool {
    false
}

unsafe fn no_recv(
    _: &SocketPlace,
    _: ReadRight<'_>,
    _: &mut [u8],
) -> Result<Option<Received>, SocketFault> {
    Err(SocketFault::WRONG_FLOW)
}

unsafe fn no_lend(_: &SocketPlace, _: OnDatagram<'_>) -> Result<bool, SocketFault> {
    Err(SocketFault::WRONG_FLOW)
}

#[cfg(test)]
mod tests;
