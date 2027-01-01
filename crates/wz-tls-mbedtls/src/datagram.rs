// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! DTLS as the cooperative runtime's datagram socket: [`DtlsSocket`] is a [`DatagramSocket`] over
//! another one, a record layer between the datagram link (`wz_runtime_coop::udp_link`) and the
//! platform's socket, so the link's framing, its loss handling and its waits stay written once and
//! run over the sealed socket as over a plain one.
//!
//! No call waits and no timer of the host's runs: a dial is begun ([`DtlsSocket::begin_dial`])
//! and stepped on its owner's turns until it says it is sealed (`DatagramSocket::sealed`), and a port ([`DtlsPort`])
//! steps each peer's handshake as that peer's datagrams come and as its retransmission timer falls
//! due, which it names to its owner (`DatagramSocket::step_due_ms`); every timer is read on the
//! clock the socket was given. Once a handshake is done each datagram the link sends is one record
//! of one datagram ([`DTLS_DATAGRAM_MAX`] bytes at most) and each record the peer sent is one
//! datagram the link reads; a record that does not open (a forged or a replayed one) is dropped by the session, as
//! RFC 6347 section 4.1.2.7 has it, and the link reads on.

use core::cell::{Cell, Ref, RefCell, RefMut};
use core::ffi::c_int;
use core::mem::{ManuallyDrop, MaybeUninit};
use core::net::{IpAddr, SocketAddr};
use core::ops::Deref;
use core::sync::atomic::{AtomicUsize, Ordering};

use wz_runtime_coop::dtls_open::DtlsOpen;
use wz_runtime_coop::read_right::ReadRight;
use wz_runtime_coop::stream_link::DialPeer;
use wz_runtime_coop::tls_stream::ChannelError;
use wz_runtime_coop::udp_link::{
    dialled_socket, DatagramLink, DatagramSocket, Destination, OnDatagram, ReceiveRoom, Received,
    SERVICE_WAIT_MS,
};
use wz_runtime_coop::ClockSource;
use wz_session_core::link::{LinkKind, LostCause};
use wz_session_core::transport_refusal::LinkOpenError;
use wz_session_core::write_fields;

use crate::channel::{
    Cookies, Datagrams, Io, Psk, Session, Step, TlsError, Transport, DTLS_DATAGRAM_MAX,
};

/// `MBEDTLS_ERR_SSL_BAD_INPUT_DATA` (PSA's `PSA_ERROR_INVALID_ARGUMENT`): what the session
/// answers a write longer than one record carries.
const TOO_LONG: TlsError = TlsError::Code(-135);

/// Why a [`DtlsSocket`] call failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DtlsError<E> {
    /// The socket below failed.
    Socket(E),
    /// The session refused the call: a write longer than one record carries
    /// ([`DtlsSocket::payload_max`]), or an alert that ended it.
    Channel(TlsError),
    /// The peer ended the session (close_notify).
    Closed,
    /// A datagram for another peer than the session's, or a socket asked to bind: a sealed socket
    /// is made by its handshake, over a socket bound already.
    Unbound,
}

/// One call at a time into a socket's sessions and the datagram it holds. With `host-lock` a
/// socket is shared between threads (a link's read beside a sender's), and a call waits for the
/// turn another thread holds: a computation over memory and a send or a read of the socket below
/// that does not wait, so no thread waits on the network under it. Without `host-lock` a socket
/// stays on one thread (it is not `Sync`) and a turn holds nothing.
struct Turns {
    #[cfg(feature = "host-lock")]
    lock: wz_host_sync::in_place::Mutex<()>,
}

/// A turn held, until it is dropped.
#[cfg(all(feature = "host-lock", not(all(test, feature = "vendored"))))]
type Turn<'a> = wz_host_sync::in_place::MutexGuard<'a, ()>;

/// A turn held, until it is dropped, and the tests told once it went (`turn_tests::turn_went`): what
/// another thread finds at that moment is what a host's threads find there.
#[cfg(all(test, feature = "vendored", feature = "host-lock"))]
struct Turn<'a>(Option<wz_host_sync::in_place::MutexGuard<'a, ()>>);

#[cfg(all(test, feature = "vendored", feature = "host-lock"))]
impl Drop for Turn<'_> {
    fn drop(&mut self) {
        drop(self.0.take());
        turn_tests::turn_went();
    }
}

/// A turn held on one thread, which holds nothing.
#[cfg(not(feature = "host-lock"))]
struct Turn<'a>(core::marker::PhantomData<&'a ()>);

impl Turns {
    fn new() -> Self {
        Self {
            #[cfg(feature = "host-lock")]
            lock: wz_host_sync::in_place::Mutex::new(()),
        }
    }

    /// This thread's turn: every reach of a session's cells or of the held datagram is made
    /// holding one, and none is taken while another is held. A borrow of a cell made on a turn is
    /// a local of its own after the turn's, never a part of a block's last expression: what such
    /// an expression borrows is let go after the block's locals, so after the turn.
    #[cfg(all(feature = "host-lock", not(all(test, feature = "vendored"))))]
    fn take(&self) -> Turn<'_> {
        self.lock.lock()
    }

    #[cfg(all(test, feature = "vendored", feature = "host-lock"))]
    fn take(&self) -> Turn<'_> {
        Turn(Some(self.lock.lock()))
    }

    #[cfg(not(feature = "host-lock"))]
    fn take(&self) -> Turn<'_> {
        Turn(core::marker::PhantomData)
    }
}

/// A cell whose value is written where the cell stays ([`Self::write_at`]): what a port's memory
/// holds its datagrams and its peers in, each too long for the frame that opens the port.
struct WrittenCell<T>(RefCell<MaybeUninit<T>>);

impl<T> WrittenCell<T> {
    /// A cell at `at` around the value `write` leaves in the place it is handed.
    ///
    /// # Safety
    /// `at` is aligned and valid for a write of a cell, which is reached once this returned, and
    /// `write` leaves a whole `T` there.
    #[inline(always)]
    unsafe fn write_at(at: *mut Self, write: impl FnOnce(*mut T)) {
        // SAFETY: the caller's: the place is a cell's, and one of no value yet is written there.
        let cell = unsafe {
            at.write(Self(RefCell::new(MaybeUninit::uninit())));
            &mut *at
        };
        write(cell.0.get_mut().as_mut_ptr());
    }

    fn borrow(&self) -> Ref<'_, T> {
        // SAFETY: a cell is reached only with its value written (`Self::write_at`).
        Ref::map(self.0.borrow(), |value| unsafe { value.assume_init_ref() })
    }

    fn borrow_mut(&self) -> RefMut<'_, T> {
        // SAFETY: as [`Self::borrow`]'s.
        RefMut::map(self.0.borrow_mut(), |value| unsafe {
            value.assume_init_mut()
        })
    }
}

impl<T> Drop for WrittenCell<T> {
    fn drop(&mut self) {
        // SAFETY: as [`Self::borrow`]'s; the value is dropped once, with its cell.
        unsafe { self.0.get_mut().assume_init_drop() };
    }
}

/// What the session's transport callbacks reach: the socket below, the peer, the one datagram
/// the socket delivered that the session has not read, in `HELD` bytes of room, and the clock its
/// timers read. A dial's holds none (`HELD` 0): its session reads the socket itself, each datagram
/// straight into the session's own record buffer, as the library's own sockets are read.
struct Below<S: DatagramSocket, C, const HELD: usize, F: FarEnd> {
    socket: S,
    /// The right to read the socket, reached on a turn: gone while a read that waits for the
    /// network holds it, with no turn held.
    right: Cell<Option<ReadRight<'static>>>,
    /// Whose turn it is to reach the cells below and the sessions over them.
    turns: Turns,
    /// The peer of the call under way: a dial's one peer, or the peer a port's call is for.
    peer: Cell<F>,
    clock: C,
    inbound: WrittenCell<Inbound<HELD>>,
    /// Whether a read of the socket found it holding nothing since this was last cleared: what
    /// tells a call that the session read every datagram the socket held (`DtlsSocket::turn`).
    drained: Cell<bool>,
    /// Whether a read of a port placed a peer's handshake, whose timer runs from then on, since
    /// this was last asked (`DtlsPort::began_timer`). Kept here and not in `PortMemory`, which it
    /// would make longer: it lies beside `drained`, in room no other field takes.
    began: Cell<bool>,
    /// The socket's failure the last call met, for the error the session reports as its
    /// transport's.
    failed: Cell<Option<S::Error>>,
}

impl<S: DatagramSocket, C, const HELD: usize, F: FarEnd> Below<S, C, HELD, F> {
    /// What the sessions over `socket` reach, its call first for `peer`, written at `at`.
    ///
    /// # Safety
    /// `at` is aligned and valid for a write of one.
    unsafe fn write_at(at: *mut Self, socket: S, peer: F, clock: C) {
        write_fields!(at, Below {
            socket: socket,
            // SAFETY: the socket came by value and this is the one right made for it.
            right: Cell::new(Some(unsafe { ReadRight::of_one_socket() })),
            turns: Turns::new(),
            peer: Cell::new(peer),
            clock: clock,
            drained: Cell::new(false),
            began: Cell::new(false),
            failed: Cell::new(None),
        } in_place {
            inbound => |inbound| {
                // SAFETY: a field of the place written here, reached once the whole is written.
                unsafe { WrittenCell::write_at(inbound, Inbound::write_at) }
            },
        });
    }
}

/// A datagram's bytes and how many of them are held: 0 when none is.
struct Inbound<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Inbound<N> {
    /// None held, written at `at`, the place of one ([`WrittenCell::write_at`]).
    fn write_at(at: *mut Self) {
        write_fields!(at, Inbound { len: 0 } in_place {
            bytes => |bytes: *mut [u8; N]| {
                // SAFETY: a field of the place, whose bytes are each written.
                unsafe { bytes.write_bytes(0, 1) }
            },
        });
    }
}

/// What a dial's session reaches: no datagram of its own, as it reads its socket itself.
type DialBelow<S, C> = Below<S, C, 0, SocketAddr>;

/// What a port's sessions reach: the datagram the port read before it knew whose it is.
type PortBelow<S, C> = Below<S, C, DTLS_DATAGRAM_MAX, Reached>;

/// Whom a session's datagrams go to, and how they are sent there.
trait FarEnd: Copy {
    /// The peer's address.
    fn at(self) -> SocketAddr;

    /// Send `bytes` to the peer on `socket`.
    fn send<S: DatagramSocket>(self, socket: &S, bytes: &[u8]) -> Result<(), S::Error>;
}

/// A dial's peer, which its socket's own end is for.
impl FarEnd for SocketAddr {
    fn at(self) -> SocketAddr {
        self
    }

    fn send<S: DatagramSocket>(self, socket: &S, bytes: &[u8]) -> Result<(), S::Error> {
        socket.send_to(self, bytes)
    }
}

/// A port's peer, and the address of the node it reached where the port is on every one: what the
/// port sends it, the answers of its handshake among it, leaves from there.
#[derive(Clone, Copy)]
struct Reached {
    at: SocketAddr,
    own: Destination,
}

impl FarEnd for Reached {
    fn at(self) -> SocketAddr {
        self.at
    }

    fn send<S: DatagramSocket>(self, socket: &S, bytes: &[u8]) -> Result<(), S::Error> {
        match self.own.address() {
            Some(own) => socket.send_from(own, self.at, bytes),
            None => socket.send_to(self.at, bytes),
        }
    }
}

impl<S: DatagramSocket, C, const HELD: usize, F: FarEnd> Transport for Below<S, C, HELD, F> {
    fn send(&self, buf: &[u8]) -> Io {
        match self.peer.get().send(&self.socket, buf) {
            Ok(()) => Io::Done(buf.len()),
            // A datagram the socket had no room for ends no session: a flight of the handshake is
            // sent again on the session's timer, and a link's sender is told (`Self::left`).
            Err(error) if S::lost_datagram(&error).is_some() => {
                self.failed.set(Some(error));
                Io::Done(buf.len())
            }
            Err(error) => {
                self.failed.set(Some(error));
                Io::Failed
            }
        }
    }

    fn recv(&self, buf: &mut [u8]) -> Io {
        if HELD == 0 {
            return self.read_socket(buf);
        }
        let mut inbound = self.inbound.borrow_mut();
        let Some(held) = inbound.bytes.get(..inbound.len) else {
            return Io::Failed;
        };
        if held.is_empty() {
            return Io::WouldBlock;
        }
        let n = held.len().min(buf.len());
        if let (Some(to), Some(from)) = (buf.get_mut(..n), held.get(..n)) {
            to.copy_from_slice(from);
        }
        inbound.len = 0;
        Io::Done(n)
    }
}

impl<S: DatagramSocket, C: ClockSource, const HELD: usize, F: FarEnd> Datagrams
    for Below<S, C, HELD, F>
{
    fn now_ms(&self) -> u64 {
        self.clock.now_us() / 1000
    }
}

impl<S: DatagramSocket, C, const HELD: usize, F: FarEnd> Below<S, C, HELD, F> {
    /// Whether the record a session sealed since `failed` was last cleared left by the socket: the
    /// loss it was let go for otherwise, as a socket with nothing sealed over it answers its sender,
    /// which seals the bytes again in a record of their own once the socket has room.
    fn left(&self) -> Result<(), DtlsError<S::Error>> {
        self.failed
            .take()
            .map_or(Ok(()), |error| Err(DtlsError::Socket(error)))
    }

    /// The socket's own read, by its right; nothing while a waiting read holds that, which takes
    /// what the socket is handed.
    fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, S::Error> {
        let Some(mut right) = self.right.take() else {
            return Ok(None);
        };
        let got = self.socket.try_recv_by(right.lend(), buf);
        self.right.set(Some(right));
        got
    }

    /// Read the socket's next datagram from the peer into `buf`, the session's record buffer: a
    /// datagram cut to it, which no record of a peer of this MTU is, or one from another address
    /// is dropped, and `Io::WouldBlock` once the socket holds none. A socket's failure is kept for
    /// the error the session reports as its transport's.
    fn read_socket(&self, buf: &mut [u8]) -> Io {
        loop {
            match self.try_recv(buf) {
                Ok(None) => {
                    self.drained.set(true);
                    return Io::WouldBlock;
                }
                Ok(Some(got)) if !got.cut && got.from == self.peer.get().at() => {
                    return Io::Done(got.len)
                }
                Ok(Some(_)) => {}
                Err(error) => {
                    self.failed.set(Some(error));
                    return Io::Failed;
                }
            }
        }
    }

    /// Take the socket's next datagram, from any address, into the inbound one: the address, and the
    /// one it was sent to, or `None` when the socket holds none. A datagram cut to the buffer is
    /// dropped.
    fn fetch_any(&self) -> Result<Option<(SocketAddr, Destination)>, S::Error> {
        let mut inbound = self.inbound.borrow_mut();
        inbound.len = 0;
        loop {
            let Some(got) = self.try_recv(&mut inbound.bytes)? else {
                return Ok(None);
            };
            if !got.cut {
                inbound.len = got.len;
                return Ok(Some((got.from, got.to)));
            }
        }
    }

    /// Whether the inbound datagram is a client hello of a handshake's first flight: a record of
    /// the handshake (22) at epoch 0 whose message is a ClientHello (1), RFC 6347 sections 4.1
    /// and 4.2.2. Only such a datagram begins a session at a port.
    fn holds_client_hello(&self) -> bool {
        let inbound = self.inbound.borrow();
        let held = inbound.bytes.get(..inbound.len).unwrap_or_default();
        matches!(held, [22, _, _, 0, 0, _, _, _, _, _, _, _, _, 1, ..])
    }

    /// The stamp of the cookie the inbound client hello carries, milliseconds of the port's clock,
    /// or `None` for one that carries no cookie of the port's form (`cookie_write` in
    /// `csrc/wz_tls.c`), whether or not its MAC holds: past the record's header (13 bytes), the
    /// message's (12), the version (2) and the random (32), the session id and the cookie, each
    /// behind its length (RFC 6347 sections 4.1, 4.2.1 and 4.2.2).
    fn hello_stamp(&self) -> Option<u32> {
        let inbound = self.inbound.borrow();
        let id = inbound.bytes.get(..inbound.len)?.get(59..)?;
        let (&id_len, id) = id.split_first()?;
        let (&len, cookie) = id.get(usize::from(id_len)..)?.split_first()?;
        let stamp = cookie.get(..usize::from(len))?.first_chunk()?;
        Some(u32::from_be_bytes(*stamp))
    }

    /// Whether the inbound datagram is a protected record (of an epoch past 0) of an alert (21)
    /// or of application data (23), RFC 6347 section 4.1.
    fn holds_protected_data(&self) -> bool {
        let inbound = self.inbound.borrow();
        let held = inbound.bytes.get(..inbound.len).unwrap_or_default();
        matches!(held, [21 | 23, _, _, high, low, ..] if (*high, *low) != (0, 0))
    }

    /// Hold `datagram` as the inbound one, in place of any held.
    fn hold(&self, datagram: &[u8]) {
        let mut inbound = self.inbound.borrow_mut();
        let len = datagram.len().min(HELD);
        if let (Some(to), Some(from)) = (inbound.bytes.get_mut(..len), datagram.get(..len)) {
            to.copy_from_slice(from);
        }
        inbound.len = len;
    }

    /// Let the inbound datagram go, read or not.
    fn drop_inbound(&self) {
        self.inbound.borrow_mut().len = 0;
    }

    fn holds(&self) -> bool {
        self.inbound.borrow().len != 0
    }
}

/// The most bytes of a frame one record carries: a datagram of [`DTLS_DATAGRAM_MAX`] bytes less
/// what the one suite's record adds to it, its header (13 bytes), its explicit nonce (8) and its
/// tag (16), RFC 6347 section 4.1 and RFC 5288 section 3.
pub const DTLS_PAYLOAD_MAX: usize = DTLS_DATAGRAM_MAX - 37;

/// What a link over a sealed socket is: a `dtls/` link of the frame one record carries.
const SEALED: DatagramLink = DatagramLink {
    kind: LinkKind::Dtls,
    mtu: DTLS_PAYLOAD_MAX,
};

/// A datagram socket whose datagrams leave and arrive as DTLS 1.2 records of one session with one
/// peer, sealed with a pre-shared key ([`Session::dial_dtls_psk`]).
pub struct DtlsSocket<S: DatagramSocket, C: ClockSource> {
    // Held by value in the place every link of a stack is held in, which a datagram of its own
    // would make a record long: its session reads the socket itself (`DialBelow`).
    below: DialBelow<S, C>,
    session: RefCell<Session<'static, DialBelow<S, C>>>,
    /// How long a waiting read waits for the socket, in milliseconds: [`SERVICE_WAIT_MS`], or
    /// what the link bounded the socket's reads by (`DatagramSocket::set_receive_timeout`).
    wait_ms: Cell<c_int>,
}

impl<S: DatagramSocket, C: ClockSource> DtlsSocket<S, C> {
    /// The dialling end over `socket`, bound already, to `peer`, its handshake begun and not
    /// waited for: its owner steps it until it says it is sealed (`DatagramSocket::sealed`), and
    /// bounds how long that may take. Its first flight is sent here, its timers run on `clock`.
    pub fn begin_dial(
        socket: S,
        peer: SocketAddr,
        psk: &Psk,
        clock: C,
    ) -> Result<Self, LinkOpenError> {
        let session = Session::dial_dtls_psk(psk).map_err(TlsError::link_open)?;
        let mut below = MaybeUninit::uninit();
        // SAFETY: a place of the frame's own, whole once written.
        let below = unsafe {
            DialBelow::write_at(below.as_mut_ptr(), socket, peer, clock);
            below.assume_init()
        };
        let dial = Self {
            below,
            session: RefCell::new(session),
            wait_ms: Cell::new(SERVICE_WAIT_MS),
        };
        dial.turn().map_err(TlsError::link_open)?;
        Ok(dial)
    }

    /// One turn of the handshake: the session reads each datagram of the peer the socket holds,
    /// and sends what it answers or what its timer says to send again. `Ok(true)` once done. A
    /// step that sent its flight again on its timer reads nothing, so the turn steps again until
    /// the session found the socket holding nothing: a datagram that came meanwhile is read in
    /// this turn, not left for a wait that may not wake for it.
    fn turn(&self) -> Result<bool, TlsError> {
        let _turn = self.below.turns.take();
        loop {
            self.below.drained.set(false);
            let turn = self.session.borrow_mut().handshake(&self.below);
            match turn {
                Ok(Step::Done(())) => return Ok(true),
                Ok(Step::Wait(_)) if self.below.drained.get() => return Ok(false),
                Ok(Step::Wait(_)) => {}
                Err(error) => return Err(error),
            }
        }
    }

    /// The failure of a call into the session: the socket's, when the session's transport failed.
    fn failure(&self, error: TlsError) -> DtlsError<S::Error> {
        match error {
            TlsError::Transport => self
                .below
                .failed
                .take()
                .map_or(DtlsError::Channel(TlsError::Transport), DtlsError::Socket),
            error => DtlsError::Channel(error),
        }
    }

    /// The most bytes one datagram the link sends carries ([`Session::payload_max`]): the link's
    /// MTU over this socket.
    pub fn payload_max(&self) -> usize {
        let _turn = self.below.turns.take();
        let session = self.session.borrow();
        session.payload_max()
    }

    /// The socket below.
    pub fn below(&self) -> &S {
        &self.below.socket
    }

    /// Open the next record the session holds or the socket's next datagrams carry into `buf`:
    /// `None` once the socket holds none. Called on a turn.
    fn open(&self, buf: &mut [u8]) -> Result<Option<Received>, DtlsError<S::Error>> {
        let mut session = self.session.borrow_mut();
        match session.read(&self.below, buf) {
            Ok(Step::Done(0)) => Err(DtlsError::Closed),
            Ok(Step::Done(n)) => {
                // A record longer than the link's buffer: its head, told cut, and the rest
                // dropped, as a datagram longer than the read is.
                if n == buf.len() && session.pending() {
                    let mut rest = [0u8; 64];
                    while session.pending() {
                        if !matches!(session.read(&self.below, &mut rest), Ok(Step::Done(_))) {
                            break;
                        }
                    }
                    return Ok(Some(Received::cut_to(n, self.below.peer.get())));
                }
                Ok(Some(Received::whole(n, self.below.peer.get())))
            }
            Ok(Step::Wait(_)) => Ok(None),
            Err(error) => Err(self.failure(error)),
        }
    }
}

/// The transport address a server binds its cookies to: the address's bytes and the port's.
fn transport_id(peer: SocketAddr) -> ([u8; 18], usize) {
    let mut id = [0u8; 18];
    let port = peer.port().to_be_bytes();
    let len = match peer.ip() {
        IpAddr::V4(v4) => {
            id[..4].copy_from_slice(&v4.octets());
            id[4..6].copy_from_slice(&port);
            6
        }
        IpAddr::V6(v6) => {
            id[..16].copy_from_slice(&v6.octets());
            id[16..].copy_from_slice(&port);
            18
        }
    };
    (id, len)
}

impl<S: DatagramSocket, C: ClockSource> DatagramSocket for DtlsSocket<S, C> {
    type Error = DtlsError<S::Error>;

    type Net = S::Net;

    const LINK: DatagramLink = SEALED;

    type Carried = S::Carried;

    const IPV6: bool = S::IPV6;

    const CAN_SET_RECEIVE_TIMEOUT: bool = S::CAN_SET_RECEIVE_TIMEOUT;

    fn bind(_net: &S::Net, _at: SocketAddr) -> Result<Self, Self::Error> {
        Err(DtlsError::Unbound)
    }

    fn local(&self) -> SocketAddr {
        self.below.socket.local()
    }

    fn local_toward(&self, peer: SocketAddr) -> SocketAddr {
        self.below.socket.local_toward(peer)
    }

    fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        self.below.socket.interfaces_of(address, each)
    }

    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), Self::Error> {
        if to != self.below.peer.get() {
            return Err(DtlsError::Unbound);
        }
        let _turn = self.below.turns.take();
        let mut session = self.session.borrow_mut();
        self.below.failed.set(None);
        match session.write(&self.below, bytes) {
            Ok(Step::Done(_)) => self.below.left(),
            // The session is never told that the socket below cannot take a datagram now
            // (`Below::send`).
            Ok(Step::Wait(_)) => Err(DtlsError::Channel(TlsError::State)),
            Err(error) => Err(self.failure(error)),
        }
    }

    // A handshake gives up on no time of its own: the session's bound on its link's opening, which
    // the link's owner keeps, does.
    fn sealed(&self) -> Result<bool, Self::Error> {
        self.turn().map_err(|error| self.failure(error))
    }

    // A handshake under way sends its lost flight again once its timer falls due, which no datagram
    // wakes the owner for. The library cancels its timer once the handshake is done, and the
    // socket names none after.
    fn step_due_ms(&self) -> Option<u64> {
        let _turn = self.below.turns.take();
        let mut session = self.session.borrow_mut();
        session.timer_ms(&self.below)
    }

    fn keeps_timer(&self) -> bool {
        true
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        if !self.holds_datagram() {
            self.below.socket.wait_readable(timeout_ms);
        }
    }

    fn times_out(&self) -> bool {
        self.below.socket.times_out()
    }

    // A hold takes nothing off the socket below, so a sealed socket holds as that one does.
    #[cfg(feature = "fragment-pacing")]
    const HOLDS: bool = S::HOLDS;

    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        self.below.socket.hold_for(timeout_us)
    }

    // A record is sent by the socket below, whose room it takes.
    fn wait_to_send(&self, timeout_us: u64) -> (bool, u64) {
        self.below.socket.wait_to_send(timeout_us)
    }

    // The bound a waiting read waits by, which the sealed socket's own wait reads.
    fn set_receive_timeout(&self, ms: c_int) -> bool {
        let took = self.below.socket.set_receive_timeout(ms);
        if took {
            self.wait_ms.set(ms);
        }
        took
    }

    fn lost_cause_of(error: &Self::Error) -> Option<LostCause> {
        match error {
            DtlsError::Socket(error) => S::lost_cause_of(error),
            DtlsError::Closed => Some(LostCause::PeerClosed),
            DtlsError::Channel(_) | DtlsError::Unbound => None,
        }
    }

    // The library's own transport failure is the socket below's, which gave no error of its own.
    fn unsealed_cause_of(error: &Self::Error) -> LostCause {
        match error {
            DtlsError::Channel(why) if *why != TlsError::Transport => {
                LostCause::of_channel(why.code())
            }
            error => Self::lost_cause_of(error).unwrap_or(LostCause::OsError(0)),
        }
    }

    fn lost_datagram(error: &Self::Error) -> Option<wz_runtime_coop::datagram_loss::DatagramLoss> {
        match error {
            DtlsError::Socket(error) => S::lost_datagram(error),
            DtlsError::Channel(error) if *error == TOO_LONG => {
                Some(wz_runtime_coop::datagram_loss::DatagramLoss::Oversize)
            }
            DtlsError::Channel(_) | DtlsError::Closed | DtlsError::Unbound => None,
        }
    }

    // The wait holds no turn: a sender goes on while the read waits for the network, bounded as
    // the socket's own waiting read is.
    fn recv_waiting_by(
        &self,
        mut right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, Self::Error> {
        if let Some(got) = self.try_recv_by(right.lend(), buf)? {
            return Ok(Some(got));
        }
        self.below.socket.wait_readable(self.wait_ms.get());
        self.try_recv_by(right, buf)
    }

    // As a turn of the handshake: the session reads until it opened a record or found the socket
    // holding nothing.
    fn try_recv_by(
        &self,
        _right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, Self::Error> {
        let _turn = self.below.turns.take();
        loop {
            self.below.drained.set(false);
            if let Some(got) = self.open(buf)? {
                return Ok(Some(got));
            }
            if self.below.drained.get() {
                return Ok(None);
            }
        }
    }

    fn holds_datagram(&self) -> bool {
        let held = {
            let _turn = self.below.turns.take();
            let session = self.session.borrow();
            session.pending()
        };
        held || self.below.socket.holds_datagram()
    }

    const RESOLVES: bool = S::RESOLVES;

    fn resolve(
        name: &wz_runtime_coop::locator_text::NamedHost<'_>,
        found: &mut [SocketAddr],
    ) -> usize {
        S::resolve(name, found)
    }

    // What another thread waits on is the heap profile's alone, as the link this socket is
    // under is.
    wz_runtime_coop::with_heap_link_seams! {
        type Waits = S::Waits;

        fn input_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            self.below.socket.input_wait()
        }

        fn send_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            self.below.socket.send_wait()
        }
    }
}

/// A dial's link closed: its session's end is told to the peer (close_notify), which reads it as
/// its peer closing. A dial whose handshake never finished has none to send.
impl<S: DatagramSocket, C: ClockSource> Drop for DtlsSocket<S, C> {
    fn drop(&mut self) {
        let _turn = self.below.turns.take();
        self.session.get_mut().close_notify(&self.below);
    }
}

// SAFETY: every reach of the session's cells is made on a turn, which one thread holds at a time with `host-lock` (`Turns`); the socket below and the clock
// are reached from any thread as `S` and `C` are, each `Sync`, a socket's failure crosses as its
// error does, and a session is `Send` in this build.
#[cfg(feature = "host-lock")]
unsafe impl<S, C> Sync for DtlsSocket<S, C>
where
    S: DatagramSocket + Send + Sync,
    S::Error: Send,
    C: ClockSource + Send + Sync,
{
}

/// A session of a port's peer: whose it is, the session, whether its handshake is done, and when
/// the port last heard from the peer.
struct Peer<S: DatagramSocket, C> {
    end: Reached,
    session: Session<'static, PortBelow<S, C>>,
    open: bool,
    /// When the port made the cookie its hello carried (`DtlsPort::hello_asked_ms`), which tells a
    /// session of its address from another: a client carries one cookie in every copy of a hello.
    asked_ms: u64,
    heard_ms: u64,
}

/// The places of a port's peers' sessions, each empty or held. A peer holds at most two: its open
/// session, and beside it a handshake a hello of its address began, which takes the open one's
/// place only once it is done (RFC 6347 section 4.2.8).
struct Peers<S: DatagramSocket, C, const PEERS: usize> {
    /// Let go of by this table's own drop.
    held: ManuallyDrop<[Option<Peer<S, C>>; PEERS]>,
    /// A handshake's alone, for when an open session is in every place of `held`: a peer that
    /// proved no key ends none of them.
    waiting: Option<Peer<S, C>>,
}

impl<S: DatagramSocket, C, const PEERS: usize> Peers<S, C, PEERS> {
    /// No peer's session, written at `at`, the place of one ([`WrittenCell::write_at`]).
    fn write_at(at: *mut Self) {
        write_fields!(at, Peers { waiting: None } in_place {
            held => |held: *mut ManuallyDrop<[Option<Peer<S, C>>; PEERS]>| {
                for place in 0..PEERS {
                    // SAFETY: one of the array's places, each written once.
                    unsafe { held.cast::<Option<Peer<S, C>>>().add(place).write(None) };
                }
            },
        });
    }

    fn iter(&self) -> impl Iterator<Item = &Option<Peer<S, C>>> {
        self.held.iter().chain(core::iter::once(&self.waiting))
    }

    fn iter_mut(&mut self) -> impl Iterator<Item = &mut Option<Peer<S, C>>> {
        self.held
            .iter_mut()
            .chain(core::iter::once(&mut self.waiting))
    }

    /// The place at `index` of [`Self::iter`].
    fn place(&mut self, index: usize) -> Option<&mut Option<Peer<S, C>>> {
        self.iter_mut().nth(index)
    }

    /// Where the session of `at` is: its open one, or its handshake under way.
    fn position(&self, at: SocketAddr, open: bool) -> Option<usize> {
        self.iter().position(|place| {
            place
                .as_ref()
                .is_some_and(|peer| peer.end.at == at && peer.open == open)
        })
    }

    /// Whether a session of `at`, open or under way, began by a cookie made at `asked_ms` or since.
    fn asked_since(&self, at: SocketAddr, asked_ms: u64) -> bool {
        self.iter()
            .flatten()
            .any(|peer| peer.end.at == at && peer.asked_ms >= asked_ms)
    }

    /// Where a handshake begins: an empty place, or that of the handshake heard from longest ago.
    fn room(&self) -> Option<usize> {
        let mut oldest: Option<(u64, usize)> = None;
        for (index, place) in self.iter().enumerate() {
            let Some(peer) = place else {
                return Some(index);
            };
            if !peer.open && oldest.is_none_or(|(heard_ms, _)| peer.heard_ms < heard_ms) {
                oldest = Some((peer.heard_ms, index));
            }
        }
        oldest.map(|(_, index)| index)
    }

    /// The handshake at `index` is done: its session takes the place of its peer's open one,
    /// which is over. With none, and an open session in every place, the one heard from longest
    /// ago gives way to it.
    fn settle(&mut self, index: usize) {
        let Some(mut done) = self.place(index).and_then(Option::take) else {
            return;
        };
        let to = self
            .position(done.end.at, true)
            .or_else(|| self.held.iter().position(Option::is_none))
            .or_else(|| {
                self.held
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, place)| place.as_ref().map(|peer| (peer.open, peer.heard_ms)))
                    .map(|(index, _)| index)
            });
        done.open = true;
        if let Some(place) = to.and_then(|to| self.held.get_mut(to)) {
            *place = Some(done);
        }
    }
}

impl<S: DatagramSocket, C, const PEERS: usize> Drop for Peers<S, C, PEERS> {
    fn drop(&mut self) {
        // The count is kept from the compiler, which writes a walk of a count it knows out place by
        // place, as it does the drop of an array.
        let places = core::hint::black_box(PEERS);
        for place in self.held.iter_mut().take(places) {
            *place = None;
        }
    }
}

/// A datagram socket a port listens on, every datagram of which is a DTLS 1.2 record of the
/// session of the peer that sent it, sealed with a pre-shared key: at most `PEERS` peers' sessions
/// at once, each made of a client hello that carried the cookie this port made for the peer's
/// address ([`Session::accept_dtls_psk`]). A reader is handed each record of application data
/// opened, from the address it came from, and the datagram it sends to a peer goes sealed by that
/// peer's session; the records of a handshake never reach it.
///
/// A hello without a cookie is answered with a cookie request by a session that is let go of at
/// once, so a hello from a forged address holds nothing. A hello with a good cookie from a peer
/// whose session is open begins a handshake beside it, and the new session takes the old one's
/// place once that handshake is done: a peer that restarted on its address is not shut out, and
/// a hello that comes late or is sent again by another ends nothing. Of the hellos of one address
/// the port takes only one whose cookie is newer than those its sessions began by: a peer that
/// restarts beside the handshake it left is served at once, and a copy of a hello its open session
/// or its handshake began by is dropped, the lost answer of the latter being sent again on its
/// session's timer. A session the peer ended, or one an alert ended, is
/// let go of. With every place held a handshake begins in the place of the
/// one heard from longest ago, never in an open session's, and once done takes that of the open
/// session heard from longest ago.
///
/// What it serves its peers with is the memory `M` points to ([`PortMemory`]), which whoever
/// opens the port lends it, so the port is a pointer and a key in the place every link of a stack
/// is held in, which a table of sessions would make that long. The key its cookies are made with
/// is the port's own, made with it and destroyed when it goes.
pub struct DtlsPort<S: DatagramSocket, C: ClockSource, const PEERS: usize, M> {
    // The peers' sessions go before the key their cookies are made with.
    memory: M,
    cookies: Cookies,
    _memory: core::marker::PhantomData<fn() -> PortMemory<S, C, PEERS>>,
}

/// What a [`DtlsPort`] serves its peers with: the socket below and the one datagram it reads
/// before it knows whose session it is for, the key its sessions prove, and the places of at most
/// `PEERS` peers' sessions. Made by whoever opens the port: a place an image keeps, lent as a
/// `&'static`, or a box of a host's heap.
pub struct PortMemory<S: DatagramSocket, C, const PEERS: usize> {
    below: PortBelow<S, C>,
    psk: Psk,
    peers: WrittenCell<Peers<S, C, PEERS>>,
    /// Whose turn it is to reach the record lent: a lend's, held while its reader reads, which
    /// may send through the port and so takes the sessions' turn (`Below::turns`) on its own.
    lends: Turns,
    /// The record a lend opened and its reader has not taken, kept at the head
    /// (`DtlsPort::lend_recv`).
    lent: WrittenCell<Lent>,
    /// How many bytes the record lent holds, 0 when none is: read without a lend's turn by a wait
    /// that asks whether the port holds a record.
    lent_len: AtomicUsize,
}

/// A record a port opened and lent, and the peer whose session it is of.
struct Lent {
    bytes: [u8; DTLS_PAYLOAD_MAX],
    from: SocketAddr,
}

impl<S: DatagramSocket, C: ClockSource, const PEERS: usize> PortMemory<S, C, PEERS> {
    /// The memory of a port over `socket`, bound already, whose sessions prove `psk` and time
    /// their handshakes on `clock`, written whole at `at`, where the port is lent it: it holds
    /// thousands of bytes, which no frame is asked to. Answers what it wrote, as
    /// [`MaybeUninit::write`] does.
    pub fn write_at(at: &mut MaybeUninit<Self>, socket: S, psk: Psk, clock: C) -> &mut Self {
        let any = SocketAddr::new(IpAddr::V4(core::net::Ipv4Addr::UNSPECIFIED), 0);
        let nobody = Reached {
            at: any,
            own: Destination::UNTOLD,
        };
        write_fields!(at.as_mut_ptr(), PortMemory {
            psk: psk,
            lends: Turns::new(),
            lent_len: AtomicUsize::new(0),
        } in_place {
            below => |below| {
                // SAFETY: a field of the place written here.
                unsafe { PortBelow::write_at(below, socket, nobody, clock) }
            },
            peers => |peers| {
                // SAFETY: as `below`'s, reached once the whole is written.
                unsafe { WrittenCell::write_at(peers, Peers::write_at) }
            },
            lent => |lent| {
                let empty = |at: *mut Lent| write_fields!(at, Lent { from: any } in_place {
                    bytes => |bytes: *mut [u8; DTLS_PAYLOAD_MAX]| {
                        // SAFETY: a field of the place, whose bytes are each written.
                        unsafe { bytes.write_bytes(0, 1) }
                    },
                });
                // SAFETY: as `peers`'s.
                unsafe { WrittenCell::write_at(lent, empty) }
            },
        });
        // SAFETY: every field was written just above.
        unsafe { at.assume_init_mut() }
    }
}

// SAFETY: the memory's cells are reached by the port it is lent to alone, each on a turn
// (`Turns`), which one thread holds at a time with `host-lock`: the sessions' on the sessions'
// turn, the record lent on a lend's; its length is an atomic. It has no reach of them of its
// own. The socket below and the clock are reached from any thread as `S` and `C` are, each
// `Sync`, a socket's failure crosses as its error does, and a session is `Send` in this build.
#[cfg(feature = "host-lock")]
unsafe impl<S, C, const PEERS: usize> Sync for PortMemory<S, C, PEERS>
where
    S: DatagramSocket + Send + Sync,
    S::Error: Send,
    C: ClockSource + Send + Sync,
{
}

impl<S, C, const PEERS: usize, M> DtlsPort<S, C, PEERS, M>
where
    S: DatagramSocket,
    C: ClockSource,
    M: Deref<Target = PortMemory<S, C, PEERS>>,
{
    /// The port over `memory`, whose sessions check the cookies of a key the port makes:
    /// [`TlsError::State`] before the library is started, and the key store's refusal when it has
    /// no room for the key.
    pub fn new(memory: M) -> Result<Self, TlsError> {
        Ok(Self {
            memory,
            cookies: Cookies::new()?,
            _memory: core::marker::PhantomData,
        })
    }

    /// How many peers' sessions the port holds, their handshakes done or under way.
    pub fn sessions(&self) -> usize {
        let _turn = self.memory.below.turns.take();
        let peers = self.memory.peers.borrow();
        peers.iter().flatten().count()
    }

    /// The socket below.
    pub fn below(&self) -> &S {
        &self.memory.below.socket
    }

    /// The failure of a call into a session: the socket's, when the session's transport failed.
    fn failure(&self, error: TlsError) -> DtlsError<S::Error> {
        match error {
            TlsError::Transport => self
                .memory
                .below
                .failed
                .take()
                .map_or(DtlsError::Channel(TlsError::Transport), DtlsError::Socket),
            error => DtlsError::Channel(error),
        }
    }

    /// Open the next record a session holds already, of a datagram that carried several, into
    /// `buf`. Called on a turn, as every helper here that reaches a session is.
    fn open_held(&self, buf: &mut [u8]) -> Result<Option<Received>, DtlsError<S::Error>> {
        let mut peers = self.memory.peers.borrow_mut();
        for place in peers.iter_mut() {
            let Some(peer) = place
                .as_mut()
                .filter(|peer| peer.open && peer.session.pending())
            else {
                continue;
            };
            self.memory.below.peer.set(peer.end);
            match self.read(peer, buf) {
                Ok(Some(got)) => return Ok(Some(got)),
                Ok(None) => {}
                Err(Ended) => *place = None,
            }
        }
        Ok(None)
    }

    /// Read a record of `peer`'s session into `buf`: `Err(Ended)` once the session ended.
    fn read(&self, peer: &mut Peer<S, C>, buf: &mut [u8]) -> Result<Option<Received>, Ended> {
        match peer.session.read(&self.memory.below, buf) {
            Ok(Step::Done(0)) => Err(Ended),
            Ok(Step::Done(n)) => {
                if n == buf.len() && peer.session.pending() {
                    let mut rest = [0u8; 64];
                    while peer.session.pending() {
                        if !matches!(
                            peer.session.read(&self.memory.below, &mut rest),
                            Ok(Step::Done(_))
                        ) {
                            break;
                        }
                    }
                    return Ok(Some(Received::cut_to(n, peer.end.at)));
                }
                Ok(Some(Received::whole(n, peer.end.at)))
            }
            Ok(Step::Wait(_)) => Ok(None),
            Err(_) => Err(Ended),
        }
    }

    /// When the port made the cookie the inbound client hello carries, on its clock, which reads
    /// `now`; `None` for a hello without one. The stamp is the low half of that time
    /// (`Below::hello_stamp`), so it is read as the last time it was this one.
    fn hello_asked_ms(&self, now: u64) -> Option<u64> {
        let stamp = self.memory.below.hello_stamp()?;
        let age = (now as u32).wrapping_sub(stamp);
        Some(now.saturating_sub(u64::from(age)))
    }

    /// Hand the inbound datagram, from `from` to `to`, to the session it is for: a record of application
    /// data opened into `buf`, or `None` for a record of a handshake, one dropped, or one that
    /// ended a session.
    fn take(&self, from: SocketAddr, to: Destination, buf: &mut [u8]) -> Option<Received> {
        let end = Reached { at: from, own: to };
        self.memory.below.peer.set(end);
        let now = self.memory.below.now_ms();
        let hello = self.memory.below.holds_client_hello();
        let mut peers = self.memory.peers.borrow_mut();
        let under_way = peers.position(from, false);
        // Beside a handshake the open session's are the protected records of data and alerts: its
        // peer sends none of the new session's before that one's handshake is done.
        let of_open = !hello && (under_way.is_none() || self.memory.below.holds_protected_data());
        if let Some(index) = peers.position(from, true).filter(|_| of_open) {
            let place = peers.place(index)?;
            let peer = place.as_mut()?;
            peer.heard_ms = now;
            return match self.read(peer, buf) {
                Ok(got) => got,
                Err(Ended) => {
                    *place = None;
                    None
                }
            };
        }
        if let Some(index) = under_way.filter(|_| !hello) {
            let place = peers.place(index)?;
            let peer = place.as_mut()?;
            peer.heard_ms = now;
            match peer.session.handshake(&self.memory.below) {
                Ok(Step::Done(())) => peers.settle(index),
                Ok(Step::Wait(_)) => {}
                Err(_) => *place = None,
            }
            return None;
        }
        if !hello {
            return None;
        }
        // Read before the session takes the datagram.
        let asked_ms = self.hello_asked_ms(now);
        // A hello of no newer cookie than a session of its address began by is a copy of that one's
        // or of one before it.
        if asked_ms.is_some_and(|asked_ms| peers.asked_since(from, asked_ms)) {
            return None;
        }
        let (bytes, len) = transport_id(from);
        let mut session =
            Session::accept_dtls_psk(&self.memory.psk, &self.cookies, bytes.get(..len)?).ok()?;
        session.handshake(&self.memory.below).ok()?;
        // A hello that drew a cookie request holds nothing: the client's next hello carries the
        // cookie and begins the session that stays.
        if session.cookie_requests() != 0 {
            return None;
        }
        // A server's session waits for its client's flight after the hello, so it is open at none.
        let index = under_way.or_else(|| peers.room())?;
        *peers.place(index)? = Some(Peer {
            end,
            session,
            open: false,
            asked_ms: asked_ms?,
            heard_ms: now,
        });
        self.memory.below.began.set(true);
        None
    }
}

impl<S, C, const PEERS: usize, M> DtlsPort<S, C, PEERS, M>
where
    S: DatagramSocket,
    C: ClockSource,
    M: Deref<Target = PortMemory<S, C, PEERS>>,
{
    /// The next record of application data of any peer, opened into `buf`: one a session holds
    /// already, then the socket's datagrams in turn, each handed to its peer's session, whose
    /// handshakes are stepped first. `None` once the socket holds none. Called on a turn, as
    /// every helper here that reaches a session is: the one read of the port, which a copying
    /// read and a lend both make.
    fn next_record(&self, buf: &mut [u8]) -> Result<Option<Received>, DtlsError<S::Error>> {
        self.step_due();
        if let Some(got) = self.open_held(buf)? {
            return Ok(Some(got));
        }
        while let Some((from, to)) = self.memory.below.fetch_any().map_err(DtlsError::Socket)? {
            let got = self.take(from, to, buf);
            self.memory.below.drop_inbound();
            if got.is_some() {
                return Ok(got);
            }
        }
        Ok(None)
    }

    /// Step the handshake of every peer whose retransmission timer fell due, with no datagram of
    /// its own: the session sends its flight again or, once the library's last delay has passed
    /// too, fails the handshake (`vendor/mbedtls/library/ssl_msg.c` @ `"handshake timeout"`), and
    /// the peer's place is freed. Called on a turn, before a read, with no datagram held.
    fn step_due(&self) {
        let mut peers = self.memory.peers.borrow_mut();
        for index in 0..=PEERS {
            let Some(place) = peers.place(index) else {
                continue;
            };
            let Some(peer) = place.as_mut().filter(|peer| !peer.open) else {
                continue;
            };
            if peer.session.timer_ms(&self.memory.below) != Some(0) {
                continue;
            }
            self.memory.below.peer.set(peer.end);
            match peer.session.handshake(&self.memory.below) {
                Ok(Step::Done(())) => peers.settle(index),
                Ok(Step::Wait(_)) => {}
                Err(_) => *place = None,
            }
        }
    }
}

/// A peer's session ended: the peer closed it, or an alert did.
struct Ended;

impl<S, C, const PEERS: usize, M> DatagramSocket for DtlsPort<S, C, PEERS, M>
where
    S: DatagramSocket,
    C: ClockSource,
    M: Deref<Target = PortMemory<S, C, PEERS>>,
{
    type Error = DtlsError<S::Error>;

    type Net = S::Net;

    const LINK: DatagramLink = SEALED;

    type Carried = S::Carried;

    const IPV6: bool = S::IPV6;

    const CAN_SET_RECEIVE_TIMEOUT: bool = S::CAN_SET_RECEIVE_TIMEOUT;

    fn bind(_net: &S::Net, _at: SocketAddr) -> Result<Self, Self::Error> {
        Err(DtlsError::Unbound)
    }

    fn local(&self) -> SocketAddr {
        self.memory.below.socket.local()
    }

    // The end the peer's session was reached at, where the socket below told it: the records the
    // port hands on tell none.
    fn local_toward(&self, peer: SocketAddr) -> SocketAddr {
        let below = &self.memory.below;
        let reached = {
            let _turn = below.turns.take();
            let peers = self.memory.peers.borrow();
            let open = peers
                .iter()
                .flatten()
                .find(|held| held.open && held.end.at == peer);
            open.and_then(|held| held.end.own.address())
        };
        reached.map_or_else(
            || below.socket.local_toward(peer),
            |own| SocketAddr::new(own, below.socket.local().port()),
        )
    }

    fn tell_destinations(&self) {
        self.memory.below.socket.tell_destinations();
    }

    fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        self.memory.below.socket.interfaces_of(address, each)
    }

    // What the socket below holds. A datagram opened is shorter than it came, so a peer is judged
    // silent no sooner for it.
    fn receive_room(&self) -> ReceiveRoom {
        self.memory.below.socket.receive_room()
    }

    // A datagram to a peer the port holds no session with, or one whose handshake is under way,
    // has no session to seal it.
    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), Self::Error> {
        let _turn = self.memory.below.turns.take();
        let mut peers = self.memory.peers.borrow_mut();
        let peer = peers
            .iter_mut()
            .flatten()
            .find(|peer| peer.open && peer.end.at == to)
            .ok_or(DtlsError::Unbound)?;
        self.memory.below.peer.set(peer.end);
        self.memory.below.failed.set(None);
        match peer.session.write(&self.memory.below, bytes) {
            Ok(Step::Done(_)) => self.memory.below.left(),
            Ok(Step::Wait(_)) => Err(DtlsError::Channel(TlsError::State)),
            Err(error) => Err(self.failure(error)),
        }
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        if !self.holds_datagram() {
            self.memory.below.socket.wait_readable(timeout_ms);
        }
    }

    fn times_out(&self) -> bool {
        self.memory.below.socket.times_out()
    }

    // A hold takes nothing off the socket below, so a sealed socket holds as that one does.
    #[cfg(feature = "fragment-pacing")]
    const HOLDS: bool = S::HOLDS;

    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        self.memory.below.socket.hold_for(timeout_us)
    }

    // As a session's own sealed socket.
    fn wait_to_send(&self, timeout_us: u64) -> (bool, u64) {
        self.memory.below.socket.wait_to_send(timeout_us)
    }

    fn set_receive_timeout(&self, ms: c_int) -> bool {
        self.memory.below.socket.set_receive_timeout(ms)
    }

    fn lost_cause_of(error: &Self::Error) -> Option<LostCause> {
        DtlsSocket::<S, C>::lost_cause_of(error)
    }

    fn unsealed_cause_of(error: &Self::Error) -> LostCause {
        DtlsSocket::<S, C>::unsealed_cause_of(error)
    }

    fn lost_datagram(error: &Self::Error) -> Option<wz_runtime_coop::datagram_loss::DatagramLoss> {
        DtlsSocket::<S, C>::lost_datagram(error)
    }

    fn recv_waiting_by(
        &self,
        mut right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, Self::Error> {
        if let Some(got) = self.try_recv_by(right.lend(), buf)? {
            return Ok(Some(got));
        }
        // The wait holds no turn: a reply goes on while the read waits for the network.
        let below = &self.memory.below;
        let held = {
            let _turn = below.turns.take();
            below.right.take()
        };
        let Some(mut below_right) = held else {
            return Ok(None);
        };
        let mut datagram = [0u8; DTLS_DATAGRAM_MAX];
        let got = below
            .socket
            .recv_waiting_by(below_right.lend(), &mut datagram);
        {
            let _turn = below.turns.take();
            below.right.set(Some(below_right));
        }
        let got = got.map_err(DtlsError::Socket)?;
        let Some((from, to, held)) = got
            .filter(|got| !got.cut)
            .and_then(|got| Some((got.from, got.to, datagram.get(..got.len)?)))
        else {
            return Ok(None);
        };
        let _turn = self.memory.below.turns.take();
        self.memory.below.hold(held);
        let got = self.take(from, to, buf);
        self.memory.below.drop_inbound();
        Ok(got)
    }

    fn try_recv_by(
        &self,
        _right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, Self::Error> {
        let _turn = self.memory.below.turns.take();
        self.next_record(buf)
    }

    const LENT_CAPACITY: Option<usize> = Some(DTLS_PAYLOAD_MAX);

    // The next record of application data is opened into the port's own room for one and lent
    // from there, and stays there until its reader takes it; a record cut to that room, longer
    // than a frame of this link's MTU, is dropped. `f` reads holding no session's turn, so it may
    // send through the port.
    fn lend_recv(&self, mut f: OnDatagram<'_>) -> Result<bool, Self::Error> {
        let _lend = self.memory.lends.take();
        if self.memory.lent_len.load(Ordering::Acquire) == 0 {
            let mut lent = self.memory.lent.borrow_mut();
            let _turn = self.memory.below.turns.take();
            let got = loop {
                match self.next_record(&mut lent.bytes)? {
                    None => return Ok(false),
                    Some(got) if got.cut => {}
                    Some(got) => break got,
                }
            };
            lent.from = got.from;
            self.memory.lent_len.store(got.len, Ordering::Release);
        }
        let taken = {
            let lent = self.memory.lent.borrow();
            let len = self.memory.lent_len.load(Ordering::Acquire);
            f.call(lent.bytes.get(..len).unwrap_or_default(), lent.from)
        };
        if taken {
            self.memory.lent_len.store(0, Ordering::Release);
        }
        Ok(true)
    }

    fn holds_datagram(&self) -> bool {
        if self.memory.lent_len.load(Ordering::Acquire) != 0 {
            return true;
        }
        let held = {
            let _turn = self.memory.below.turns.take();
            let peers = self.memory.peers.borrow();
            self.memory.below.holds()
                || peers
                    .iter()
                    .flatten()
                    .any(|peer| peer.open && peer.session.pending())
        };
        held || self.memory.below.socket.holds_datagram()
    }

    const RESOLVES: bool = S::RESOLVES;

    fn resolve(
        name: &wz_runtime_coop::locator_text::NamedHost<'_>,
        found: &mut [SocketAddr],
    ) -> usize {
        S::resolve(name, found)
    }

    wz_runtime_coop::with_heap_link_seams! {
        type Waits = S::Waits;

        fn input_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            self.memory.below.socket.input_wait()
        }

        fn send_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            self.memory.below.socket.send_wait()
        }
    }

    // A handshake under way sends its lost flight again once its timer falls due, which no
    // datagram on the socket wakes the owner for: the earliest of those timers, which the read
    // that follows runs (`Self::step_due`).
    fn step_due_ms(&self) -> Option<u64> {
        let _turn = self.memory.below.turns.take();
        let mut peers = self.memory.peers.borrow_mut();
        peers
            .iter_mut()
            .flatten()
            .filter(|peer| !peer.open)
            .filter_map(|peer| peer.session.timer_ms(&self.memory.below))
            .min()
    }

    fn keeps_timer(&self) -> bool {
        true
    }

    fn began_timer(&self) -> bool {
        let _turn = self.memory.below.turns.take();
        self.memory.below.began.take()
    }

    // The link over `peer` closed: its open session's end is told to the peer (close_notify) and
    // its place is freed for another. A handshake of its address is a next link's, and stays.
    fn forget_peer(&self, peer: SocketAddr) {
        let _turn = self.memory.below.turns.take();
        let mut peers = self.memory.peers.borrow_mut();
        let Some(place) = peers.iter_mut().find(|place| {
            place
                .as_ref()
                .is_some_and(|held| held.open && held.end.at == peer)
        }) else {
            return;
        };
        if let Some(held) = place.as_mut() {
            self.memory.below.peer.set(held.end);
            held.session.close_notify(&self.memory.below);
        }
        *place = None;
    }
}

/// The port of a node that listens on no `dtls/` port ([`PskDial`]): no value of it is made, so a
/// stack whose links may hold one compiles none of a port's reads.
pub struct NoDtlsPort<S, C> {
    never: core::convert::Infallible,
    _of: core::marker::PhantomData<fn() -> (S, C)>,
}

impl<S, C> NoDtlsPort<S, C> {
    fn never(&self) -> ! {
        match self.never {}
    }
}

impl<S: DatagramSocket, C: ClockSource> DatagramSocket for NoDtlsPort<S, C> {
    type Error = DtlsError<S::Error>;

    type Net = S::Net;

    const LINK: DatagramLink = SEALED;

    type Carried = S::Carried;

    const IPV6: bool = S::IPV6;

    const RESOLVES: bool = S::RESOLVES;

    fn bind(_net: &S::Net, _at: SocketAddr) -> Result<Self, Self::Error> {
        Err(DtlsError::Unbound)
    }

    fn local(&self) -> SocketAddr {
        self.never()
    }

    fn send_to(&self, _to: SocketAddr, _bytes: &[u8]) -> Result<(), Self::Error> {
        self.never()
    }

    fn wait_readable(&self, _timeout_ms: c_int) {
        self.never()
    }

    fn times_out(&self) -> bool {
        self.never()
    }

    fn recv_waiting_by(
        &self,
        _right: ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<Received>, Self::Error> {
        self.never()
    }

    fn try_recv_by(
        &self,
        _right: ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<Received>, Self::Error> {
        self.never()
    }

    fn resolve(
        name: &wz_runtime_coop::locator_text::NamedHost<'_>,
        found: &mut [SocketAddr],
    ) -> usize {
        S::resolve(name, found)
    }

    wz_runtime_coop::with_heap_link_seams! {
        type Waits = S::Waits;
    }

    fn lost_cause_of(_: &DtlsError<S::Error>) -> Option<wz_session_core::link::LostCause> {
        None
    }

    fn lost_datagram(
        _: &DtlsError<S::Error>,
    ) -> Option<wz_runtime_coop::datagram_loss::DatagramLoss> {
        None
    }

    fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
        self.never()
    }

    fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
        self.never()
    }
}

/// The `dtls/` sessions of a node that dials with one pre-shared key and listens on no `dtls/`
/// port: what an image of the slot profile hands its stack to dial a router over DTLS
/// (`wz_runtime_coop::dtls_slot::DtlsStack`). Each dial binds a socket of its own in the network
/// `net` at `local` (of the peer's family, `wz_runtime_coop::udp_link::dial_bind`) and begins
/// there a session that proves `psk`, its flights timed on `clock` and its handshake bounded by
/// the session that opens over its link. Every `dtls/` endpoint is dialled with the one key; a
/// listen is refused as unsupported. The key is lent, so the value is copied with the stack that
/// holds it, as a `tls/` dial lends its identity.
pub struct PskDial<'k, S: DatagramSocket, C> {
    net: S::Net,
    local: IpAddr,
    psk: &'k Psk,
    clock: C,
}

impl<'k, S: DatagramSocket, C: ClockSource + Clone> PskDial<'k, S, C> {
    /// The dials of a node at `local` in `net` that prove `psk`, timed on `clock`.
    pub fn new(net: S::Net, local: IpAddr, psk: &'k Psk, clock: C) -> Self {
        Self {
            net,
            local,
            psk,
            clock,
        }
    }
}

impl<S: DatagramSocket<Net: Copy>, C: Copy> Clone for PskDial<'_, S, C> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S: DatagramSocket<Net: Copy>, C: Copy> Copy for PskDial<'_, S, C> {}

impl<S, C> DtlsOpen for PskDial<'_, S, C>
where
    S: DatagramSocket + 'static,
    C: ClockSource + Clone + 'static,
{
    type Session = DtlsSocket<S, C>;

    type Port = NoDtlsPort<S, C>;

    fn dial(&self, at: SocketAddr, _peer: DialPeer<'_>) -> Result<Self::Session, LinkOpenError> {
        let socket = dialled_socket::<S>(&self.net, self.local, at)?;
        DtlsSocket::begin_dial(socket, at, self.psk, self.clock.clone())
    }

    fn listen(
        &self,
        _at: SocketAddr,
        _endpoint: &str,
        _row: Option<usize>,
    ) -> Result<Self::Port, LinkOpenError> {
        Err(LinkOpenError::Unsupported)
    }
}

#[cfg(all(test, feature = "vendored", feature = "host-lock"))]
mod tests {
    use std::boxed::Box;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::vec::Vec;

    use wz_runtime_coop::datagram_loss::DatagramLoss;

    use super::*;
    use crate::tests::library;

    const KEY: [u8; 16] = *b"0123456789abcdef";
    pub(super) const CLIENT: SocketAddr =
        SocketAddr::new(IpAddr::V4(core::net::Ipv4Addr::LOCALHOST), 40_001);
    pub(super) const SERVER: SocketAddr =
        SocketAddr::new(IpAddr::V4(core::net::Ipv4Addr::LOCALHOST), 40_002);

    /// The datagrams queued for one address, and the longest that was.
    #[derive(Default)]
    pub(super) struct Queue {
        datagrams: Mutex<VecDeque<(SocketAddr, Vec<u8>)>>,
        /// Every datagram sent to the address, in order, as one who listens on the network keeps it.
        kept: Mutex<Vec<(SocketAddr, Vec<u8>)>>,
        /// The source each of `kept` was told to leave from, `None` where none was named.
        sources: Mutex<Vec<Option<IpAddr>>>,
        /// The address of its node each datagram read of the queue reached, where one is told.
        reached: Mutex<Option<IpAddr>>,
        longest: AtomicU64,
        /// Whether a socket has no room for a datagram to the address.
        full: AtomicBool,
    }

    /// A socket bound to `at` whose datagrams go to `to`'s queue and come from its own, on the
    /// clock of its pair.
    pub(super) struct Mem {
        at: SocketAddr,
        own: Arc<Queue>,
        to: Arc<Queue>,
        time: Ticks,
        /// The peer a dial connected it to.
        connected: Arc<Mutex<Option<SocketAddr>>>,
    }

    impl Mem {
        /// Queue `bytes` for the other end, told to leave from `own`, where there is room.
        fn sent(&self, own: Option<IpAddr>, bytes: &[u8]) -> Result<(), ()> {
            if self.to.full.load(Ordering::Relaxed) {
                return Err(());
            }
            self.to
                .longest
                .fetch_max(bytes.len() as u64, Ordering::Relaxed);
            let sent = (self.at, bytes.to_vec());
            self.to.sources.lock().unwrap().push(own);
            self.to.kept.lock().unwrap().push(sent.clone());
            self.to.datagrams.lock().unwrap().push_back(sent);
            Ok(())
        }
    }

    impl DatagramSocket for Mem {
        type Error = ();
        wz_runtime_coop::with_heap_link_seams! {
            type Waits = wz_runtime_coop::session_drive::NoWaits;
        }
        // A network of at most one socket left to bind, which a bind takes whatever its address.
        type Net = Arc<Mutex<Option<Mem>>>;
        type Carried = wz_runtime_coop::erased_socket::Present;

        fn bind(net: &Arc<Mutex<Option<Mem>>>, _at: SocketAddr) -> Result<Self, ()> {
            net.lock().unwrap().take().ok_or(())
        }
        const CONNECTS: bool = true;
        fn connect(&self, peer: SocketAddr) -> Result<(), ()> {
            *self.connected.lock().unwrap() = Some(peer);
            Ok(())
        }
        fn local(&self) -> SocketAddr {
            self.at
        }
        fn send_to(&self, _to: SocketAddr, bytes: &[u8]) -> Result<(), ()> {
            self.sent(None, bytes)
        }
        fn send_from(&self, own: IpAddr, _to: SocketAddr, bytes: &[u8]) -> Result<(), ()> {
            self.sent(Some(own), bytes)
        }
        // A wait passes the whole bound on the pair's clock when nothing came, as a host's
        // wait would.
        fn wait_readable(&self, timeout_ms: c_int) {
            if self.own.datagrams.lock().unwrap().is_empty() {
                let waited = u64::try_from(timeout_ms).unwrap_or(0);
                self.time.0.fetch_add(waited * 1_000, Ordering::Relaxed);
            }
        }
        fn times_out(&self) -> bool {
            false
        }
        // Every bound is taken, and a wait reads it from its caller.
        const CAN_SET_RECEIVE_TIMEOUT: bool = true;
        fn set_receive_timeout(&self, _ms: c_int) -> bool {
            true
        }
        #[cfg(feature = "fragment-pacing")]
        const HOLDS: bool = true;
        // A hold takes one microsecond more than it was asked.
        #[cfg(feature = "fragment-pacing")]
        fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
            (true, timeout_us + 1)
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
            let Some((from, datagram)) = self.own.datagrams.lock().unwrap().pop_front() else {
                return Ok(None);
            };
            let got = Received::copied(datagram.len(), buf.len(), from);
            buf[..got.len].copy_from_slice(&datagram[..got.len]);
            let reached = *self.own.reached.lock().unwrap();
            Ok(Some(got.sent_to(Destination::told(reached))))
        }

        fn lost_cause_of(_: &()) -> Option<wz_session_core::link::LostCause> {
            None
        }

        // A send fails for want of room alone (`Queue::full`).
        fn lost_datagram(_: &()) -> Option<wz_runtime_coop::datagram_loss::DatagramLoss> {
            Some(DatagramLoss::NoRoom)
        }

        fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
            DatagramSocket::local(self)
        }

        fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
            false
        }
    }

    /// The time of a pair of sockets, in microseconds, as a session's clock: it stands still but
    /// for the waits its sockets make, so a run is the same on every run.
    #[derive(Clone, Default)]
    pub(super) struct Ticks(Arc<AtomicU64>);

    impl ClockSource for Ticks {
        fn now_us(&self) -> u64 {
            self.0.load(Ordering::Relaxed)
        }
    }

    /// The two queues and the sockets over them, on one clock.
    fn pair() -> (Mem, Mem, Arc<Queue>, Arc<Queue>) {
        let (to_client, to_server) = (Arc::new(Queue::default()), Arc::new(Queue::default()));
        let time = Ticks::default();
        let client = Mem {
            at: CLIENT,
            own: to_client.clone(),
            to: to_server.clone(),
            time: time.clone(),
            connected: Arc::default(),
        };
        let server = Mem {
            at: SERVER,
            own: to_server.clone(),
            to: to_client.clone(),
            time,
            connected: Arc::default(),
        };
        (client, server, to_client, to_server)
    }

    pub(super) type Sealed = DtlsSocket<Mem, Ticks>;

    /// A dial of the test's key stepped against a port until its handshake is done: the dial's
    /// socket, the port, and the queues of the two ends.
    pub(super) fn meet() -> (Sealed, Port, Arc<Queue>, Arc<Queue>) {
        let (client, server, to_client, to_server) = pair();
        let wall = client.time.clone();
        let mut port = port(server, wall.clone());
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let dial = DtlsSocket::begin_dial(client, SERVER, &psk, wall).expect("the dial begins");
        (stepped(&mut port, dial), port, to_client, to_server)
    }

    /// A dial whose link closes tells the port (close_notify), which reads it as its peer closing
    /// and frees the peer's place; a dial whose handshake never finished sends nothing as it goes.
    /// The CONTROL is the session the port holds before. Turned red by a dial that goes without a
    /// word (`Drop for DtlsSocket`), or a port that keeps a peer that closed (`DtlsPort::take`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_dial_whose_link_closes_frees_its_place_at_the_port() {
        let _library = library();
        let (sealed, mut port, _to_client, to_server) = meet();
        assert_eq!(port.sessions(), 1, "CONTROL: the dial's session");
        let sent = || to_server.datagrams.lock().unwrap().len();
        let before = sent();
        drop(sealed);
        assert_eq!(sent(), before + 1, "the close_notify");
        let mut buf = [0u8; 2048];
        assert_eq!(
            port.try_recv(&mut buf),
            Ok(None),
            "no datagram for the reader"
        );
        assert_eq!(port.sessions(), 0, "the closed peer's place freed");

        let (client, _server, _to_client, to_server) = pair();
        let time = client.time.clone();
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let dial = DtlsSocket::begin_dial(client, SERVER, &psk, time).unwrap();
        assert_eq!(to_server.datagrams.lock().unwrap().len(), 1, "the hello");
        drop(dial);
        assert_eq!(
            to_server.datagrams.lock().unwrap().len(),
            1,
            "a handshake under way has no session to end"
        );
    }

    /// A port told that the link over a peer closed tells the peer (close_notify), which its dial
    /// reads as the peer closing, and frees the peer's place; told again, it holds nothing to
    /// free. The CONTROL is the session the port holds before. Turned red by a port that keeps
    /// the place, or frees it without a word (`DtlsPort::forget_peer`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_port_told_a_peers_link_closed_tells_the_peer_and_frees_its_place() {
        let _library = library();
        let (mut sealed, port, to_client, _to_server) = meet();
        assert_eq!(port.sessions(), 1, "CONTROL: the dial's session");
        to_client.datagrams.lock().unwrap().clear();
        port.forget_peer(CLIENT);
        assert_eq!(port.sessions(), 0, "the peer's place freed");
        assert_eq!(
            to_client.datagrams.lock().unwrap().len(),
            1,
            "the close_notify"
        );
        let mut buf = [0u8; 2048];
        assert_eq!(sealed.try_recv(&mut buf), Err(DtlsError::Closed));
        port.forget_peer(CLIENT);
        assert_eq!(to_client.datagrams.lock().unwrap().len(), 0, "nothing more");
    }

    /// A dial whose timer fell due while the peer's answer waited reads the answer in the same
    /// turn as it sends its flight again: the CONTROL turn, with no timer due, sends the hello
    /// that carries the cookie alone. Turned red by a turn that stops at the step that sent the
    /// flight again (`DtlsSocket::turn`), which leaves the answer for a wait that may not wake.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_dial_reads_the_answer_waiting_when_its_timer_falls_due() {
        let _library = library();
        for (waited_ms, sent) in [(0u64, 1), (2_000, 2)] {
            let (client, server, _to_client, to_server) = pair();
            let wall = client.time.clone();
            let mut port = port(server, wall.clone());
            let psk = Psk::new(&KEY, b"wz-node").unwrap();
            let dial = DtlsSocket::begin_dial(client, SERVER, &psk, wall.clone()).unwrap();
            let mut buf = [0u8; 2048];
            assert_eq!(port.try_recv(&mut buf), Ok(None), "the cookie request");
            wall.0.fetch_add(waited_ms * 1_000, Ordering::Relaxed);
            assert_eq!(dial.sealed(), Ok(false));
            assert_eq!(
                to_server.datagrams.lock().unwrap().len(),
                sent,
                "after {waited_ms} ms"
            );
            assert_eq!(port.try_recv(&mut buf), Ok(None));
            assert_eq!(port.sessions(), 1, "the hello with the cookie read");
        }
    }

    /// A hello that carries a cookie the port made longer ago than a cookie lives, on the port's
    /// clock, begins no session: the port asks for a cookie again. One within that time begins
    /// the session (the CONTROL). Turned red by cookies whose life is counted in cookies made
    /// rather than time, or never ends (`cookie_check` in `csrc/wz_tls.c`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_cookie_older_than_its_life_on_the_ports_clock_begins_no_session() {
        let _library = library();
        // The life is the library's default, 60 s (`COOKIE_LIFE_MS`).
        for (waited_s, held) in [(59u64, 1), (61, 0)] {
            let (client, server, _to_client, _to_server) = pair();
            let wall = client.time.clone();
            let mut port = port(server, wall.clone());
            let psk = Psk::new(&KEY, b"wz-node").unwrap();
            let dial = DtlsSocket::begin_dial(client, SERVER, &psk, wall.clone()).unwrap();
            let mut buf = [0u8; 2048];
            assert_eq!(port.try_recv(&mut buf), Ok(None), "the cookie request");
            wall.0.fetch_add(waited_s * 1_000_000, Ordering::Relaxed);
            assert_eq!(dial.sealed(), Ok(false), "the hello again, with its cookie");
            assert_eq!(port.try_recv(&mut buf), Ok(None));
            assert_eq!(port.sessions(), held, "a cookie {waited_s} s old");
        }
    }

    /// A dial and a port over two datagram sockets finish their handshake, and each datagram one
    /// sends is one datagram the other reads, from the peer's address, no datagram on the wire
    /// longer than the MTU. Turned red by a socket that hands the link a record's bytes still
    /// sealed (`DtlsSocket::open`), or a session opened without its MTU.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_dial_and_a_port_carry_one_datagram_for_each_the_link_sends() {
        let _library = library();
        let (mut client, mut server, to_client, to_server) = meet();
        assert_eq!(client.payload_max(), DTLS_PAYLOAD_MAX);
        assert_eq!(<Sealed as DatagramSocket>::LINK.mtu, DTLS_PAYLOAD_MAX);
        let sent = [0x42u8; 500];
        client
            .send_to(SERVER, &sent)
            .expect("a datagram sealed and sent");
        let mut buf = [0u8; 2048];
        assert_eq!(
            server.try_recv(&mut buf),
            Ok(Some(Received::whole(500, CLIENT)))
        );
        assert_eq!(&buf[..500], &sent[..]);
        server.send_to(CLIENT, b"back").unwrap();
        assert_eq!(
            client.try_recv(&mut buf),
            Ok(Some(Received::whole(4, SERVER)))
        );
        assert_eq!(&buf[..4], b"back");
        assert_eq!(server.try_recv(&mut buf), Ok(None), "nothing more to read");
        for queue in [&to_client, &to_server] {
            assert!(queue.longest.load(Ordering::Relaxed) <= DTLS_DATAGRAM_MAX as u64);
        }
    }

    /// A datagram sealed for a socket with no room is told its sender as one a plain socket has no
    /// room for, so the link waits for the room and seals it again: the bytes then arrive once, in a
    /// record of their own, from a dial's end and from a port's. The loss ends nothing: the read
    /// behind it finds nothing queued, and a handshake whose flight was lost goes on. Turned red by a
    /// record answered as sent that never left (`Below::left`), or by a loss read as the failure of
    /// a later call.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_record_the_socket_had_no_room_for_is_told_its_sender() {
        let _library = library();
        let (mut client, mut server, to_client, to_server) = meet();
        let no_room = Some(DatagramLoss::NoRoom);
        let mut buf = [0u8; 2048];

        to_server.full.store(true, Ordering::Relaxed);
        let refused = client.send_to(SERVER, b"put").expect_err("no room");
        assert_eq!(<Sealed as DatagramSocket>::lost_datagram(&refused), no_room);
        assert_eq!(client.try_recv(&mut buf), Ok(None), "nothing failed");
        to_server.full.store(false, Ordering::Relaxed);
        client.send_to(SERVER, b"put").expect("room again");
        let got = server.try_recv(&mut buf);
        assert_eq!(got, Ok(Some(Received::whole(3, CLIENT))));
        assert_eq!(&buf[..3], b"put");

        to_client.full.store(true, Ordering::Relaxed);
        let refused = server.send_to(CLIENT, b"back").expect_err("no room");
        assert_eq!(<Port as DatagramSocket>::lost_datagram(&refused), no_room);
        assert_eq!(server.try_recv(&mut buf), Ok(None), "nothing failed");
        to_client.full.store(false, Ordering::Relaxed);
        server.send_to(CLIENT, b"back").expect("room again");
        let got = client.try_recv(&mut buf);
        assert_eq!(got, Ok(Some(Received::whole(4, SERVER))));

        let (dialling, _, _, to_port) = pair();
        to_port.full.store(true, Ordering::Relaxed);
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let time = dialling.time.clone();
        let dial = DtlsSocket::begin_dial(dialling, SERVER, &psk, time);
        assert!(dial.is_ok(), "a lost flight ends no handshake");
    }

    /// A datagram longer than one record carries is refused whole and read by the link as that
    /// datagram lost for its length, the next going as it would have; a plain datagram from
    /// another address reaches no link. Turned red by a refusal read as the socket's end
    /// (`DtlsSocket::lost_datagram`), or a socket that hands on another source's datagram.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_datagram_past_the_mtu_is_lost_alone_and_another_source_never_reaches_the_link() {
        let _library = library();
        let (client, mut server, _to_client, to_server) = meet();
        let over = std::vec![0u8; client.payload_max() + 1];
        let refused = client
            .send_to(SERVER, &over)
            .expect_err("too long for one record");
        assert_eq!(
            <Sealed as DatagramSocket>::lost_datagram(&refused),
            Some(DatagramLoss::Oversize)
        );
        client.send_to(SERVER, b"next").unwrap();
        let elsewhere = SocketAddr::new(IpAddr::V4(core::net::Ipv4Addr::LOCALHOST), 40_009);
        to_server
            .datagrams
            .lock()
            .unwrap()
            .push_front((elsewhere, std::vec![23, 254, 253, 0, 1]));
        let mut buf = [0u8; 2048];
        assert_eq!(
            server.try_recv(&mut buf),
            Ok(Some(Received::whole(4, CLIENT)))
        );
        assert_eq!(&buf[..4], b"next");
    }

    /// A dial names when its handshake's timer falls due, `Some(0)` once it has fallen due, and
    /// nothing once its handshake is done. Turned red by a dial that names no time
    /// (`DtlsSocket::step_due_ms`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_dial_names_its_timer_until_its_handshake_is_done() {
        let _library = library();
        let (client, _server, _to_client, _to_server) = pair();
        let time = client.time.clone();
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let dial = DtlsSocket::begin_dial(client, SERVER, &psk, time.clone()).unwrap();
        let due = dial.step_due_ms().expect("the hello's timer runs");
        assert!(
            (1..=1_000).contains(&due),
            "the library's first delay: {due}"
        );
        time.0.fetch_add(due * 1_000, Ordering::Relaxed);
        assert_eq!(dial.step_due_ms(), Some(0), "fallen due");

        let (sealed, _port, _to_client, _to_server) = meet();
        assert_eq!(sealed.step_due_ms(), None, "a handshake done runs no timer");
    }

    /// A dial no peer answers sends its hello again only once its timer has fallen due on its
    /// clock, never on a look before, and is not refused at a time of its own: the session's bound
    /// on its link's opening gives it up, not the socket. Turned red by a dial that waits, sends on
    /// every look, or refuses at a time of its own (`DatagramSocket::sealed`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_dial_no_peer_answers_sends_again_at_its_timer_and_gives_up_on_no_time_of_its_own() {
        let _library = library();
        let (client, _server, _to_client, to_server) = pair();
        let time = client.time.clone();
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let hellos = || to_server.datagrams.lock().unwrap().len();
        let dial = DtlsSocket::begin_dial(client, SERVER, &psk, time.clone()).unwrap();
        assert_eq!(hellos(), 1, "the first hello");
        assert_eq!(dial.sealed(), Ok(false));
        assert_eq!(hellos(), 1, "no hello again before the timer");
        // The library's first delay is 1 s (`MBEDTLS_SSL_DTLS_TIMEOUT_DFL_MIN`).
        time.0.fetch_add(1_000_000, Ordering::Relaxed);
        assert_eq!(dial.sealed(), Ok(false));
        assert_eq!(hellos(), 2, "the hello again once the timer fell due");
        time.0.fetch_add(600_000_000, Ordering::Relaxed);
        assert_eq!(dial.sealed(), Ok(false), "under way, whatever time passed");
    }

    /// A dial says it carries the session's datagrams once its handshake is done and not before.
    /// Turned red by `sealed` left as provided, or sealed from the start
    /// (`DatagramSocket::sealed`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_dial_is_sealed_once_its_handshake_is_done() {
        let _library = library();
        let (client, server, _to_client, _to_server) = pair();
        let time = client.time.clone();
        let mut port = port(server, time.clone());
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let dial = DtlsSocket::begin_dial(client, SERVER, &psk, time.clone()).unwrap();
        assert_eq!(dial.sealed(), Ok(false), "the hello sent, nothing answered");
        let mut buf = [0u8; 2048];
        let mut turns = 0;
        while dial.sealed() != Ok(true) {
            assert_eq!(port.try_recv(&mut buf), Ok(None), "a handshake's records");
            turns += 1;
            assert!(turns < 64, "the handshake is done within a few turns");
        }
        assert_eq!(dial.sealed(), Ok(true), "and stays so");
        assert_eq!(dial.step_due_ms(), None, "with no timer of its own");
    }

    pub(super) type Port = DtlsPort<Mem, Ticks, 2, Box<PortMemory<Mem, Ticks, 2>>>;

    fn crosses<T: Send + Sync>() {}

    /// A sealed socket and a port move to another thread and are shared between threads, as a
    /// link whose regions' flags are atomic asks of the socket it holds. Turned red by the `Sync`
    /// of `DtlsSocket` or of `DtlsPort` left out, or a field of either that is not `Send`.
    #[test]
    fn a_sealed_socket_and_a_port_cross_threads() {
        crosses::<Mem>();
        crosses::<Sealed>();
        crosses::<Port>();
    }

    /// A dial whose session is not made is told as the session's own failure with its number, and a
    /// failure of the socket below as that socket's; the CONTROL is a link that stands, which a
    /// refused call of its session does not end. Turned red by a failed handshake that names no
    /// number (`DtlsSocket::unsealed_cause_of`), or by the library's word for a failure of the
    /// socket below told as its own.
    #[test]
    fn a_session_that_is_not_made_is_told_with_the_librarys_number() {
        let refused = DtlsError::Channel(TlsError::Code(-0x2700));
        assert_eq!(Sealed::lost_cause_of(&refused), None);
        for (error, cause) in [
            (refused, LostCause::of_channel(-0x2700)),
            (
                DtlsError::Channel(TlsError::NoPeerCertificate),
                LostCause::of_channel(0),
            ),
            (
                DtlsError::Channel(TlsError::Transport),
                LostCause::OsError(0),
            ),
            (DtlsError::Socket(()), LostCause::OsError(0)),
            (DtlsError::Closed, LostCause::PeerClosed),
        ] {
            assert_eq!(Sealed::unsealed_cause_of(&error), cause, "{error:?}");
            assert_eq!(
                Port::unsealed_cause_of(&error),
                cause,
                "at a port: {error:?}"
            );
        }
    }

    /// A sealed socket is its socket, its clock and a few words, holding no datagram, and a port
    /// of many peers is two words, whatever sessions it serves: each is moved into the place every
    /// link of a stack is held in, which is as long as the longest socket. Turned red by a dial
    /// that holds a datagram of its own (`DialBelow`), or a port that holds its peers' table or
    /// its key in itself and not in the memory it is lent (`PortMemory`).
    #[test]
    fn a_sealed_socket_and_a_port_are_a_few_words() {
        let word = core::mem::size_of::<usize>();
        let below = core::mem::size_of::<Mem>() + core::mem::size_of::<Ticks>();
        assert!(core::mem::size_of::<Sealed>() <= below + 16 * word);
        type Many = DtlsPort<Mem, Ticks, 32, Box<PortMemory<Mem, Ticks, 32>>>;
        assert!(core::mem::size_of::<Many>() <= 2 * word);
        type Kept = DtlsPort<Mem, Ticks, 32, &'static PortMemory<Mem, Ticks, 32>>;
        assert!(core::mem::size_of::<Kept>() <= 2 * word);
    }

    /// A dial's waiting read waits on its socket for the bound the link gave it, then reads the
    /// datagram that came, as its own read does; the CONTROL is the bound it waits before the
    /// link gives one. Turned red by a waiting read that waits by another bound than the one it
    /// was given (`DtlsSocket::recv_waiting`, `wait_ms`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_dials_waiting_read_waits_the_bound_it_was_given() {
        let _library = library();
        let (mut sealed, port, _to_client, _to_server) = meet();
        let mut buf = [0u8; 2048];
        let clock = sealed.below().time.clone();
        let before = clock.now_us();
        assert_eq!(sealed.recv_waiting(&mut buf), Ok(None));
        assert_eq!(clock.now_us() - before, 1_000, "CONTROL: the service wait");
        assert!(sealed.set_receive_timeout(250));
        let before = clock.now_us();
        assert_eq!(sealed.recv_waiting(&mut buf), Ok(None));
        assert_eq!(clock.now_us() - before, 250_000, "the bound it was given");
        port.send_to(CLIENT, b"after the wait").unwrap();
        let got = sealed
            .recv_waiting(&mut buf)
            .unwrap()
            .expect("the datagram");
        assert_eq!(&buf[..got.len], b"after the wait");
    }

    /// A port over the server's socket, of the test's key.
    fn port(server: Mem, wall: Ticks) -> Port {
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        DtlsPort::new(memory(server, psk, wall)).expect("the port's key")
    }

    /// The memory of a port in a box of its own, written there.
    fn memory<const PEERS: usize>(
        server: Mem,
        psk: Psk,
        time: Ticks,
    ) -> Box<PortMemory<Mem, Ticks, PEERS>> {
        let mut at = Box::new_uninit();
        PortMemory::write_at(&mut at, server, psk, time);
        // SAFETY: written whole just above.
        unsafe { at.assume_init() }
    }

    /// A dial begun without waiting, stepped against the port in turn until its handshake is done.
    fn stepped<P: DatagramSocket<Error = DtlsError<()>>>(port: &mut P, client: Sealed) -> Sealed {
        let mut buf = [0u8; 2048];
        for _ in 0..64 {
            if client.sealed().expect("a handshake under way") {
                return client;
            }
            assert_eq!(port.try_recv(&mut buf), Ok(None), "a handshake's records");
        }
        panic!("the handshake is done within a few turns")
    }

    /// A sealed socket and a port hold a sender that waits for its paced fragments as the socket
    /// below does, and answer what that hold took. Turned red by either left with the provided
    /// hold, which holds nobody (`DatagramSocket::hold_for`).
    #[cfg(feature = "fragment-pacing")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_sealed_socket_and_a_port_hold_a_sender_as_the_socket_below_does() {
        let _library = library();
        assert_eq!(
            [
                <Sealed as DatagramSocket>::HOLDS,
                <Port as DatagramSocket>::HOLDS
            ],
            [true; 2]
        );
        let (client, server, _to_client, _to_server) = pair();
        let wall = client.time.clone();
        let port = port(server, wall.clone());
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let dial = DtlsSocket::begin_dial(client, SERVER, &psk, wall).expect("a dial");
        assert_eq!(dial.hold_for(40), (true, 41));
        assert_eq!(port.hold_for(70), (true, 71));
    }

    /// A hello without the cookie the port made for its address is answered with a cookie request
    /// and leaves the port holding no session; the hello that carries the cookie begins the one
    /// that stays. Turned red by a port that keeps the session that asked for the cookie
    /// (`DtlsPort::take`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_hello_without_its_cookie_leaves_the_port_holding_nothing() {
        let _library = library();
        let (client, server, to_client, _to_server) = pair();
        let wall = client.time.clone();
        let mut port = port(server, wall.clone());
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let dial = DtlsSocket::begin_dial(client, SERVER, &psk, wall).expect("a dial");
        let mut buf = [0u8; 2048];
        assert_eq!(port.try_recv(&mut buf), Ok(None));
        assert_eq!(
            port.sessions(),
            0,
            "the hello without a cookie holds nothing"
        );
        assert_eq!(
            to_client.datagrams.lock().unwrap().len(),
            1,
            "the cookie request"
        );
        assert_eq!(dial.sealed(), Ok(false), "the hello again, with its cookie");
        assert_eq!(port.try_recv(&mut buf), Ok(None));
        assert_eq!(port.sessions(), 1, "the session the cookie began");
    }

    /// A dial begun without waiting is stepped to its end against a port; the port hands each
    /// record of the dial opened, from the dial's address, seals its reply by that peer's
    /// session, and refuses a datagram to a peer it holds no session with. Turned red by a port that hands up a record's
    /// bytes still sealed, or one that seals a reply with no peer's session.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_port_opens_each_peers_records_and_seals_its_replies() {
        let _library = library();
        let (client, server, _to_client, _to_server) = pair();
        let wall = client.time.clone();
        let mut port = port(server, wall.clone());
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let dial = DtlsSocket::begin_dial(client, SERVER, &psk, wall.clone()).unwrap();
        let mut client = stepped(&mut port, dial);
        assert_eq!(port.sessions(), 1);
        client.send_to(SERVER, b"hello").unwrap();
        let mut buf = [0u8; 2048];
        assert_eq!(
            port.try_recv(&mut buf),
            Ok(Some(Received::whole(5, CLIENT)))
        );
        assert_eq!(&buf[..5], b"hello");
        port.send_to(CLIENT, b"back").unwrap();
        assert_eq!(
            client.try_recv(&mut buf),
            Ok(Some(Received::whole(4, SERVER)))
        );
        assert_eq!(&buf[..4], b"back");
        let elsewhere = SocketAddr::new(IpAddr::V4(core::net::Ipv4Addr::LOCALHOST), 40_009);
        assert_eq!(port.send_to(elsewhere, b"x"), Err(DtlsError::Unbound));
        assert_eq!(<Port as DatagramSocket>::LINK.kind, LinkKind::Dtls);
    }

    /// A node's one-key dial binds a socket of its own in the network it was given, connects it to
    /// its peer and begins its session there, which a port of that key seals; a network with no
    /// socket left refuses the next dial, and the node listens on no port. Turned red by a dial
    /// that proves another key or binds outside its network (`PskDial::dial`), one that leaves its
    /// socket unconnected, or one whose refused bind is not refused.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_one_key_dial_binds_its_own_socket_and_is_sealed_by_a_port_of_its_key() {
        let _library = library();
        let (client, server, _to_client, _to_server) = pair();
        let (wall, connected) = (client.time.clone(), client.connected.clone());
        let mut port = port(server, wall.clone());
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let dials =
            PskDial::<Mem, Ticks>::new(Arc::new(Mutex::new(Some(client))), CLIENT.ip(), &psk, wall);
        let dial = dials
            .dial(SERVER, DialPeer::NONE)
            .expect("a dial of the network's socket");
        assert_eq!(dial.local(), CLIENT);
        assert_eq!(*connected.lock().unwrap(), Some(SERVER), "as a `udp/` dial");
        let dial = stepped(&mut port, dial);
        assert_eq!(dial.sealed(), Ok(true));
        assert_eq!(port.sessions(), 1);
        assert!(
            dials.dial(SERVER, DialPeer::NONE).is_err(),
            "the network has no socket left"
        );
        assert!(matches!(
            dials.listen(SERVER, "", None),
            Err(LinkOpenError::Unsupported)
        ));
        assert_eq!(
            <NoDtlsPort<Mem, Ticks> as DatagramSocket>::LINK.kind,
            LinkKind::Dtls
        );
    }

    /// A port lends each record of application data it opened, a handshake's never, and keeps it at
    /// the head, unchanged, until its reader takes it, then lends the next; its reader may answer
    /// through the port while it reads, and a record lent and not taken keeps the port's waits
    /// short. Turned red by a lend that takes what its reader kept (`DtlsPort::lend_recv`), one
    /// that lends a handshake's record, or one that holds the sessions' turn while its reader reads,
    /// which the answer would wait on for ever with `host-lock`.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_port_lends_each_opened_record_until_its_reader_takes_it() {
        let _library = library();
        let (mut client, port, _to_client, _to_server) = meet();
        assert_eq!(
            port.lend_recv(OnDatagram::new(&mut |_: &[u8], _: SocketAddr| panic!(
                "a handshake's records are lent nothing"
            ))),
            Ok(false)
        );
        assert_eq!(
            <Port as DatagramSocket>::LENT_CAPACITY,
            Some(DTLS_PAYLOAD_MAX)
        );
        client.send_to(SERVER, b"one").unwrap();
        client.send_to(SERVER, b"two").unwrap();
        let mut lent = Vec::new();
        for take in [false, false, true, true] {
            assert_eq!(
                port.lend_recv(OnDatagram::new(&mut |bytes: &[u8], from: SocketAddr| {
                    lent.push((bytes.to_vec(), from));
                    if take {
                        port.send_to(from, b"back")
                            .expect("an answer while it reads");
                    }
                    take
                })),
                Ok(true)
            );
            if !take {
                assert!(port.holds_datagram(), "a record kept is held");
            }
        }
        let expected: [(&[u8], SocketAddr); 4] = [
            (b"one", CLIENT),
            (b"one", CLIENT),
            (b"one", CLIENT),
            (b"two", CLIENT),
        ];
        assert_eq!(
            lent.iter()
                .map(|(bytes, from)| (bytes.as_slice(), *from))
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(
            port.lend_recv(OnDatagram::new(&mut |_: &[u8], _: SocketAddr| panic!(
                "nothing is left"
            ))),
            Ok(false)
        );
        let mut buf = [0u8; 16];
        for _ in 0..2 {
            assert_eq!(
                client.try_recv(&mut buf),
                Ok(Some(Received::whole(4, SERVER)))
            );
            assert_eq!(&buf[..4], b"back");
        }
    }

    /// A dial of `client` begun against `port` until the port holds its session and has sent its
    /// flight: the dial.
    fn half_open(port: &mut Port, client: Mem) -> Sealed {
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let wall = client.time.clone();
        let dial = DtlsSocket::begin_dial(client, SERVER, &psk, wall).unwrap();
        let mut buf = [0u8; 2048];
        assert_eq!(port.step_due_ms(), None, "CONTROL: no handshake under way");
        assert_eq!(port.try_recv(&mut buf), Ok(None), "the cookie request");
        assert_eq!(dial.sealed(), Ok(false), "the hello again, with its cookie");
        assert_eq!(port.try_recv(&mut buf), Ok(None), "the port's flight");
        assert_eq!(port.sessions(), 1);
        dial
    }

    /// A port tells once that a read placed a peer's handshake, whose timer runs from then on, and
    /// not of the hello it answered with a cookie request, nor of that handshake's end. Turned red
    /// by a port that notes none (`DtlsPort::take`), or tells it again (`DtlsPort::began_timer`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_port_tells_once_that_a_handshake_began_its_timer() {
        let _library = library();
        let (client, server, _to_client, _to_server) = pair();
        let wall = client.time.clone();
        let mut port = port(server, wall.clone());
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let dial = DtlsSocket::begin_dial(client, SERVER, &psk, wall).unwrap();
        let mut buf = [0u8; 2048];
        assert_eq!(port.try_recv(&mut buf), Ok(None), "the cookie request");
        assert!(!port.began_timer(), "a cookie request holds nothing");
        assert_eq!(dial.sealed(), Ok(false), "the hello again, with its cookie");
        assert_eq!(port.try_recv(&mut buf), Ok(None), "the port's flight");
        assert!(port.step_due_ms().is_some(), "CONTROL: its timer runs");
        assert!(port.began_timer());
        assert!(!port.began_timer(), "told once");
        let dial = stepped(&mut port, dial);
        assert!(!port.began_timer(), "a handshake's end begins none");
        assert!(!dial.began_timer(), "a dial tells of none");
    }

    /// A port whose flight the network lost names the time its timer falls due, sends nothing
    /// before it, and sends the flight again once it has fallen due with no datagram of the peer
    /// to wake it; the dial then ends its handshake. Turned red by a port that steps a handshake
    /// only on its peer's datagrams (`DtlsPort::step_due`), or one that names no time
    /// (`DtlsPort::step_due_ms`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_port_sends_a_lost_flight_again_once_its_timer_falls_due() {
        let _library = library();
        let (client, server, to_client, _to_server) = pair();
        let wall = client.time.clone();
        let mut port = port(server, wall.clone());
        let dial = half_open(&mut port, client);
        let lost = to_client.datagrams.lock().unwrap().drain(..).count();
        assert!(lost >= 1, "the port's flight, lost");
        let due = port.step_due_ms().expect("the handshake's timer runs");
        assert!(due > 0, "not due yet");
        let mut buf = [0u8; 2048];
        assert_eq!(port.try_recv(&mut buf), Ok(None));
        assert!(
            to_client.datagrams.lock().unwrap().is_empty(),
            "nothing sent before the timer"
        );
        wall.0.fetch_add(due * 1_000, Ordering::Relaxed);
        assert_eq!(port.step_due_ms(), Some(0));
        assert_eq!(port.try_recv(&mut buf), Ok(None));
        assert!(
            !to_client.datagrams.lock().unwrap().is_empty(),
            "the flight sent again"
        );
        let _dialled = stepped(&mut port, dial);
    }

    /// What a port sends a peer leaves from the address of the node the peer's hello reached, where
    /// the socket below tells it: the cookie request, the flight and the flight sent again, a sealed
    /// datagram and the word of the close. Of a socket that tells none, each is sent with no source
    /// named (the CONTROL). Turned red by a call of a session made for its peer with the address it
    /// reached left out (`Reached`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_port_answers_its_peer_from_the_address_the_peer_reached() {
        let _library = library();
        let own = IpAddr::V4(core::net::Ipv4Addr::new(127, 77, 0, 5));
        for reached in [Some(own), None] {
            let (client, server, to_client, to_server) = pair();
            *to_server.reached.lock().unwrap() = reached;
            let wall = client.time.clone();
            let mut port = port(server, wall.clone());
            let sent = |least: usize, what: &str| {
                let sources = std::mem::take(&mut *to_client.sources.lock().unwrap());
                assert!(sources.len() >= least, "{what}: {sources:?}");
                assert!(
                    sources.iter().all(|from| *from == reached),
                    "{what}: {sources:?}"
                );
            };
            let dial = half_open(&mut port, client);
            sent(2, "the cookie request and the flight");
            to_client.datagrams.lock().unwrap().clear();
            let due = port.step_due_ms().expect("the handshake's timer runs");
            wall.0.fetch_add(due * 1_000, Ordering::Relaxed);
            assert_eq!(port.try_recv(&mut [0u8; 2048]), Ok(None));
            sent(1, "the flight sent again");
            let _dialled = stepped(&mut port, dial);
            sent(1, "the handshake's end");
            port.send_to(CLIENT, b"back").unwrap();
            sent(1, "a sealed datagram");
            port.forget_peer(CLIENT);
            sent(1, "the close_notify");
        }
    }

    /// A port whose peer went silent mid-handshake sends its flight again at each of the
    /// library's delays, then gives the handshake up: the peer's place is freed and no time is
    /// named after. Turned red by a port that keeps a silent peer's place (`DtlsPort::step_due`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_port_frees_the_place_of_a_handshake_its_peer_left() {
        let _library = library();
        let (client, server, to_client, _to_server) = pair();
        let wall = client.time.clone();
        let mut port = port(server, wall.clone());
        drop(half_open(&mut port, client));
        to_client.datagrams.lock().unwrap().clear();
        let mut buf = [0u8; 2048];
        let mut steps = 0;
        while let Some(due) = port.step_due_ms() {
            steps += 1;
            assert!(steps <= 16, "the library's delays end");
            wall.0.fetch_add(due * 1_000, Ordering::Relaxed);
            assert_eq!(port.try_recv(&mut buf), Ok(None));
        }
        assert_eq!(port.sessions(), 0, "the silent peer's place freed");
        assert!(
            to_client.datagrams.lock().unwrap().len() >= 2,
            "the flight sent again before the handshake was given up"
        );
    }

    /// A port of at most one peer's session, and one more place where a handshake waits.
    type Single = DtlsPort<Mem, Ticks, 1, Box<PortMemory<Mem, Ticks, 1>>>;

    /// A dial from `at` begun on a socket of its own, which holds nothing of what came to `at`
    /// before it, as a host's new socket holds none.
    fn begun(at: SocketAddr, (own, to): (&Arc<Queue>, &Arc<Queue>), time: &Ticks) -> Sealed {
        own.datagrams.lock().unwrap().clear();
        let socket = Mem {
            at,
            own: own.clone(),
            to: to.clone(),
            time: time.clone(),
            connected: Arc::default(),
        };
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        DtlsSocket::begin_dial(socket, SERVER, &psk, time.clone()).unwrap()
    }

    /// A dial from `at` over `pair`'s queues, stepped until `port` holds its handshake and has
    /// sent its flight: the dial, and the hello with its cookie as the network carried it.
    fn under_way<P: DatagramSocket<Error = DtlsError<()>>>(
        port: &mut P,
        at: SocketAddr,
        (to_client, to_server): (&Arc<Queue>, &Arc<Queue>),
        time: &Ticks,
    ) -> (Sealed, Vec<u8>) {
        let dial = begun(at, (to_client, to_server), time);
        let mut buf = [0u8; 2048];
        assert_eq!(port.try_recv(&mut buf), Ok(None), "the cookie request");
        assert_eq!(dial.sealed(), Ok(false), "the hello again, with its cookie");
        let hello = {
            let queued = to_server.datagrams.lock().unwrap();
            assert_eq!(queued.len(), 1, "CONTROL: the hello alone");
            queued.front().expect("the hello").1.clone()
        };
        assert_eq!(port.try_recv(&mut buf), Ok(None), "the port's flight");
        (dial, hello)
    }

    /// `client` and `port` each read the one datagram the other sends now.
    fn carries<P: DatagramSocket<Error = DtlsError<()>>>(client: &mut Sealed, port: &mut P) {
        let mut buf = [0u8; 2048];
        client.send_to(SERVER, b"up").unwrap();
        let at = client.local();
        assert_eq!(port.try_recv(&mut buf), Ok(Some(Received::whole(2, at))));
        assert_eq!(&buf[..2], b"up");
        port.send_to(at, b"down").unwrap();
        assert_eq!(
            client.try_recv(&mut buf),
            Ok(Some(Received::whole(4, SERVER)))
        );
        assert_eq!(&buf[..4], b"down");
    }

    /// A copy of a peer's hello that comes once its session is open, as a network that is late or
    /// anyone who kept the datagram sends one, ends nothing: the port holds that session alone,
    /// answers nothing, and the session carries datagrams both ways, long after the cookie's stamp
    /// went round too. Turned red by a port that begins a session for a hello of the cookie its open
    /// one began by (`Peers::asked_since`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_late_copy_of_a_peers_hello_does_nothing() {
        let _library = library();
        let (client, server, to_client, to_server) = pair();
        let time = client.time.clone();
        let mut port = port(server, time.clone());
        let (dial, hello) = under_way(&mut port, CLIENT, (&to_client, &to_server), &time);
        let mut client = stepped(&mut port, dial);
        carries(&mut client, &mut port);
        let mut buf = [0u8; 2048];
        for waited_ms in [0, 1, 59_000, 1 << 31, 1 << 32] {
            time.0.fetch_add(waited_ms * 1_000, Ordering::Relaxed);
            let sent = to_client.kept.lock().unwrap().len();
            let copy = (CLIENT, hello.clone());
            to_server.datagrams.lock().unwrap().push_back(copy);
            assert_eq!(port.try_recv(&mut buf), Ok(None));
            assert_eq!(port.sessions(), 1, "the open session alone");
            if waited_ms < 1 << 31 {
                assert_eq!(to_client.kept.lock().unwrap().len(), sent, "no answer");
            }
            carries(&mut client, &mut port);
        }
    }

    /// A handshake begun beside a peer's open session and left by whoever began it costs the
    /// session nothing: it carries datagrams both ways at each time the port sends that handshake's
    /// flight again, and once it is given up the port holds the open session alone. Turned red by a
    /// port that gives a peer's place to a handshake not done (`DtlsPort::take`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn an_open_session_carries_beside_a_handshake_never_done() {
        let _library = library();
        let (mut open, mut port, to_client, to_server) = meet();
        let time = open.below.clock.clone();
        time.0.fetch_add(1_000, Ordering::Relaxed);
        drop(under_way(
            &mut port,
            CLIENT,
            (&to_client, &to_server),
            &time,
        ));
        assert_eq!(port.sessions(), 2, "the open session beside one handshake");
        to_client.datagrams.lock().unwrap().clear();
        carries(&mut open, &mut port);
        let mut steps = 0;
        while let Some(due) = port.step_due_ms() {
            steps += 1;
            assert!(steps <= 16, "the library's delays end");
            time.0.fetch_add(due * 1_000, Ordering::Relaxed);
            carries(&mut open, &mut port);
        }
        assert!(steps > 0, "CONTROL: a handshake was under way");
        assert_eq!(port.sessions(), 1, "the handshake is let go of");
        carries(&mut open, &mut port);
    }

    /// Whatever the network carried until a session opened, sent again once it is open, ends
    /// nothing: each datagram alone, each way, and all of them in their order, after each of which
    /// the session carries datagrams both ways and the port holds it alone. Turned red by a port
    /// that gives an open session's place to a hello sent again (`DtlsPort::take`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn no_datagram_of_a_handshake_sent_again_ends_its_open_session() {
        let _library = library();
        let (mut client, mut port, to_client, to_server) = meet();
        let sent = [&to_client, &to_server].map(|queue| queue.kept.lock().unwrap().clone());
        assert!(sent.iter().all(|sent| sent.len() >= 2), "CONTROL: {sent:?}");
        let mut buf = [0u8; 2048];
        let mut again = |copies: [&[(SocketAddr, Vec<u8>)]; 2]| {
            to_client
                .datagrams
                .lock()
                .unwrap()
                .extend(copies[0].iter().cloned());
            to_server
                .datagrams
                .lock()
                .unwrap()
                .extend(copies[1].iter().cloned());
            assert_eq!(port.try_recv(&mut buf), Ok(None), "nothing for the reader");
            assert_eq!(
                client.try_recv(&mut buf),
                Ok(None),
                "nothing for the reader"
            );
            // What either answers a copy is read by the other before the next.
            assert_eq!(port.try_recv(&mut buf), Ok(None));
            assert_eq!(client.try_recv(&mut buf), Ok(None));
            assert_eq!(port.sessions(), 1);
            carries(&mut client, &mut port);
        };
        for one in &sent[0] {
            again([core::slice::from_ref(one), &[]]);
        }
        for one in &sent[1] {
            again([&[], core::slice::from_ref(one)]);
        }
        again([&sent[0], &sent[1]]);
    }

    /// A network that carries every datagram twice, the copy behind as many others as each run
    /// says, opens a session as one that carries each once does, with no timer waited for, and each
    /// datagram the link then sends is read once. Turned red by a port that begins a session for a
    /// hello's copy, which ends the one its peer proved (`DtlsPort::take`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_session_opens_and_carries_over_a_network_that_repeats_every_datagram() {
        let _library = library();
        for behind in 0..8 {
            let (client, server, to_client, to_server) = pair();
            let time = client.time.clone();
            let began = time.now_us();
            let mut port = port(server, time.clone());
            let mut client = begun(CLIENT, (&to_client, &to_server), &time);
            let mut repeated = [0; 2];
            // The copies of a datagram's own copy are none: only what an end sent is kept.
            let mut repeat = |all: bool| {
                for (queue, done) in [&to_client, &to_server].into_iter().zip(&mut repeated) {
                    let kept = queue.kept.lock().unwrap();
                    let until = if all {
                        kept.len()
                    } else {
                        kept.len().saturating_sub(behind)
                    };
                    let copies = kept.get(*done..until).unwrap_or_default();
                    queue
                        .datagrams
                        .lock()
                        .unwrap()
                        .extend(copies.iter().cloned());
                    *done = until.max(*done);
                }
            };
            let mut buf = [0u8; 2048];
            let mut turns = 0;
            while !client.sealed().expect("the one dial stands") {
                turns += 1;
                assert!(turns <= 32, "done within a few turns, {behind} behind");
                repeat(false);
                assert_eq!(port.try_recv(&mut buf), Ok(None));
                repeat(false);
            }
            assert_eq!(time.now_us(), began, "no timer waited for");
            let mut heard = [Vec::new(), Vec::new()];
            for value in 0..16u8 {
                client.send_to(SERVER, &[value]).unwrap();
                repeat(value == 15);
                while let Some(got) = port.try_recv(&mut buf).expect("the port reads on") {
                    heard[0].extend_from_slice(&buf[..got.len]);
                }
                port.send_to(CLIENT, &[value]).expect("the session stands");
                repeat(value == 15);
                while let Some(got) = client.try_recv(&mut buf).expect("the dial reads on") {
                    heard[1].extend_from_slice(&buf[..got.len]);
                }
            }
            let each: Vec<u8> = (0..16).collect();
            assert_eq!(heard, [each.clone(), each], "each once, {behind} behind");
            assert_eq!(port.sessions(), 1);
        }
    }

    /// A peer that closes beside a handshake begun on its address ends its open session, and the
    /// handshake stays until its own time ends it. Turned red by a port that hands the close to
    /// the handshake (`DtlsPort::take`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_peers_close_beside_a_handshake_ends_its_open_session() {
        let _library = library();
        let (open, mut port, to_client, to_server) = meet();
        let time = open.below.clock.clone();
        time.0.fetch_add(1_000, Ordering::Relaxed);
        drop(under_way(
            &mut port,
            CLIENT,
            (&to_client, &to_server),
            &time,
        ));
        assert_eq!(port.sessions(), 2, "CONTROL: both held");
        drop(open);
        let mut buf = [0u8; 2048];
        assert_eq!(port.try_recv(&mut buf), Ok(None));
        assert_eq!(port.sessions(), 1, "the handshake alone");
        assert_eq!(port.send_to(CLIENT, b"x"), Err(DtlsError::Unbound));
    }

    /// A peer that begins again on its address, as one restarted there, is served its old session
    /// until the new one's handshake is done, and the new one alone from then on. Turned red by a
    /// port that ends the old session at the new one's hello, or keeps both (`Peers::settle`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_peer_that_begins_again_changes_session_once_its_handshake_is_done() {
        let _library = library();
        let (old, mut port, to_client, to_server) = meet();
        let time = old.below.clock.clone();
        time.0.fetch_add(1_000, Ordering::Relaxed);
        let (dial, _) = under_way(&mut port, CLIENT, (&to_client, &to_server), &time);
        assert_eq!(port.sessions(), 2, "the old session beside the handshake");
        let mut buf = [0u8; 2048];
        old.send_to(SERVER, b"old").unwrap();
        assert_eq!(
            port.try_recv(&mut buf),
            Ok(Some(Received::whole(3, CLIENT))),
            "the old session's datagram"
        );
        let mut new = stepped(&mut port, dial);
        assert_eq!(port.sessions(), 1, "the new session in the old one's place");
        carries(&mut new, &mut port);
        old.send_to(SERVER, b"old").unwrap();
        assert_eq!(port.try_recv(&mut buf), Ok(None), "the old session is over");
        carries(&mut new, &mut port);
    }

    /// A port let go of gives back every session it held: one comes and goes with an open session
    /// as many times as the library's arena has KiB, each session more than one. Turned red by a
    /// table that goes with a session in a place of it (`Peers`'s drop).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_port_let_go_of_gives_its_sessions_back() {
        let _library = library();
        for _ in 0..512 {
            let (_client, port, _to_client, _to_server) = meet();
            assert_eq!(port.sessions(), 1, "CONTROL: an open session goes");
        }
    }

    /// A port whose every place holds an open session gives none of them to a peer that proved no
    /// key: its handshake waits beside them, the one heard from longest ago gives way to the
    /// next, and only the one that is done takes the place of the session heard from longest ago.
    /// Turned red by a handshake that takes an open session's place (`Peers::room`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_full_port_gives_an_open_sessions_place_to_a_finished_handshake_alone() {
        let _library = library();
        let (client, server, to_client, to_server) = pair();
        let time = client.time.clone();
        let psk = Psk::new(&KEY, b"wz-node").unwrap();
        let mut port: Single =
            DtlsPort::new(memory(server, psk, time.clone())).expect("the port's key");
        let queues = (&to_client, &to_server);
        let (dial, _) = under_way(&mut port, CLIENT, queues, &time);
        let mut client = stepped(&mut port, dial);
        carries(&mut client, &mut port);
        let from = |port| SocketAddr::new(CLIENT.ip(), port);
        let mut waiting = Vec::new();
        for at in [from(40_011), from(40_012)] {
            time.0.fetch_add(1_000, Ordering::Relaxed);
            waiting.push(under_way(&mut port, at, queues, &time).0);
            assert_eq!(port.sessions(), 2, "the open session and one handshake");
        }
        let last = waiting.pop().expect("the second handshake");
        let mut last = stepped(&mut port, last);
        assert_eq!(port.sessions(), 1, "the one place");
        carries(&mut last, &mut port);
        assert_eq!(port.send_to(CLIENT, b"x"), Err(DtlsError::Unbound));
    }

    /// A peer that restarts on its address while a handshake it left stands there is served at
    /// once: its hello, whose cookie is the newer, takes that handshake's place, with no timer of
    /// either waited for. Turned red by a port that hands every hello of an address to the
    /// handshake under way there (`DtlsPort::take`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_peer_restarted_beside_the_handshake_it_left_is_served_at_once() {
        let _library = library();
        let (client, server, to_client, to_server) = pair();
        let time = client.time.clone();
        let mut port = port(server, time.clone());
        let queues = (&to_client, &to_server);
        let (left, _) = under_way(&mut port, CLIENT, queues, &time);
        drop(left);
        assert_eq!(port.sessions(), 1, "CONTROL: the handshake left");
        time.0.fetch_add(1_000, Ordering::Relaxed);
        let began = time.now_us();
        let (dial, _) = under_way(&mut port, CLIENT, queues, &time);
        assert_eq!(
            port.sessions(),
            1,
            "the new handshake in the left one's place"
        );
        let mut restarted = stepped(&mut port, dial);
        assert_eq!(time.now_us(), began, "no timer waited for");
        carries(&mut restarted, &mut port);
        assert_eq!(port.sessions(), 1);
    }

    /// Copies of a peer's old hello that keep coming, before and after each datagram of the peer
    /// that restarted on its address, hold neither its old session nor its new one up: the old one
    /// carries datagrams until the new handshake is done, the new one is done with no timer waited
    /// for. Turned red by a port whose handshake under
    /// way gives way to a hello of an older cookie (`Peers::asked_since`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn copies_of_an_old_hello_hold_up_no_peer_that_restarts() {
        let _library = library();
        let (client, server, to_client, to_server) = pair();
        let time = client.time.clone();
        let mut port = port(server, time.clone());
        let (dial, hello) = under_way(&mut port, CLIENT, (&to_client, &to_server), &time);
        let mut old = stepped(&mut port, dial);
        carries(&mut old, &mut port);
        let copy = || {
            let copy = (CLIENT, hello.clone());
            to_server.datagrams.lock().unwrap().push_back(copy);
        };
        let mut buf = [0u8; 2048];
        time.0.fetch_add(1_000, Ordering::Relaxed);
        let began = time.now_us();
        copy();
        let dial = begun(CLIENT, (&to_client, &to_server), &time);
        let mut turns = 0;
        while !dial.sealed().expect("the new handshake stands") {
            turns += 1;
            assert!(turns <= 8, "done within a few turns");
            copy();
            assert_eq!(port.try_recv(&mut buf), Ok(None));
            if port.sessions() == 2 {
                old.send_to(SERVER, b"old").unwrap();
                let got = Ok(Some(Received::whole(3, CLIENT)));
                assert_eq!(port.try_recv(&mut buf), got, "the old session carries");
            }
        }
        assert_eq!(time.now_us(), began, "no timer waited for");
        let mut new = dial;
        carries(&mut new, &mut port);
        copy();
        assert_eq!(port.try_recv(&mut buf), Ok(None));
        carries(&mut new, &mut port);
    }

    /// The first copy of the hello a peer's open session began by comes at each point of the
    /// handshake of that peer, restarted on its address: its old session carries until the new one is
    /// done, and its first dial is done with no timer waited for. Turned red by a port that answers
    /// the copy between its cookie request and the hello that carries it (`Peers::asked_since`),
    /// whose flight the peer reads as the answer to its own, as nothing in a ServerHello tells it.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test runs the vendored C TLS library, which the interpreter cannot call"
    )]
    fn a_copy_at_any_point_of_a_restarted_peers_handshake_holds_nothing_up() {
        let _library = library();
        for at in 0..4 {
            let (client, server, to_client, to_server) = pair();
            let time = client.time.clone();
            let mut port = port(server, time.clone());
            let (dial, hello) = under_way(&mut port, CLIENT, (&to_client, &to_server), &time);
            let mut old = stepped(&mut port, dial);
            carries(&mut old, &mut port);
            time.0.fetch_add(1_000, Ordering::Relaxed);
            let began = time.now_us();
            let mut new = begun(CLIENT, (&to_client, &to_server), &time);
            let mut buf = [0u8; 2048];
            let mut turn = 0;
            while !new.sealed().expect("the one dial stands") {
                if turn == at {
                    let copy = (CLIENT, hello.clone());
                    to_server.datagrams.lock().unwrap().push_back(copy);
                }
                turn += 1;
                assert!(turn <= 32, "done within a few turns");
                assert_eq!(port.try_recv(&mut buf), Ok(None));
                if port.sessions() == 2 {
                    old.send_to(SERVER, b"old").unwrap();
                    let got = Ok(Some(Received::whole(3, CLIENT)));
                    assert_eq!(port.try_recv(&mut buf), got, "the old session carries");
                }
            }
            assert_eq!(time.now_us(), began, "no timer waited for");
            carries(&mut new, &mut port);
        }
    }
}

/// The turns of a session between threads of the host.
#[cfg(all(test, feature = "vendored", feature = "host-lock"))]
mod turn_tests {
    use std::sync::mpsc;

    use super::tests::{meet, CLIENT, SERVER};
    use super::*;
    use crate::tests::library;

    /// Whom a thread says each turn it lets go of to, and who answers once it has done with it.
    struct Handover {
        went: mpsc::Sender<()>,
        answered: mpsc::Receiver<()>,
    }

    std::thread_local! {
        static HANDOVER: RefCell<Option<Handover>> = const { RefCell::new(None) };
    }

    /// This thread let a turn go: where it hands its turns over, the other thread reaches the
    /// session now, before this one goes on. A thread that panicked answers nothing, and its join
    /// tells.
    pub(super) fn turn_went() {
        HANDOVER.with_borrow(|handover| {
            if let Some(handover) = handover {
                if handover.went.send(()).is_ok() {
                    let _ = handover.answered.recv();
                }
            }
        });
    }

    /// The right to read a socket of the test's own, which one call at a time reads.
    fn own() -> ReadRight<'static> {
        // SAFETY: the caller reads a socket nothing else reads, for the one call it is lent to.
        unsafe { ReadRight::of_one_socket() }
    }

    /// `reach` made on this thread, and `other` on another at the moment each turn of `reach` went:
    /// what `reach` answers.
    fn handed_over<R>(reach: impl FnOnce() -> R, other: impl Fn() + Send) -> R {
        let (went, turns) = mpsc::channel();
        let (answer, answered) = mpsc::channel();
        std::thread::scope(|threads| {
            let other = threads.spawn(move || {
                turns
                    .into_iter()
                    .map(|()| {
                        other();
                        answer.send(()).expect("the first thread waits");
                    })
                    .count()
            });
            HANDOVER.set(Some(Handover { went, answered }));
            let out = reach();
            HANDOVER.set(None);
            let reached = other
                .join()
                .expect("the session is free once its turn went");
            assert!(reached >= 1, "CONTROL: the call took a turn");
            out
        })
    }

    /// A turn goes after every reach of a session made on it: at the moment each call of a dial's
    /// socket and of a port lets its turn go, another thread, as a link's read is to its sender,
    /// takes the turn and reaches the session. Turned red by a borrow that outlives its turn, as
    /// one taken in the last expression of a block does (`DtlsSocket::send_to`,
    /// `DtlsPort::holds_datagram`): the other thread finds the session borrowed.
    #[test]
    fn a_turn_goes_after_every_reach_made_on_it() {
        let _library = library();
        let (dial, port, _to_client, _to_server) = meet();
        let mut buf = [0u8; 64];

        let reader = || assert_eq!(dial.step_due_ms(), None, "no handshake of the dial's");
        assert_eq!(handed_over(|| dial.sealed(), reader), Ok(true));
        assert_eq!(handed_over(|| dial.payload_max(), reader), DTLS_PAYLOAD_MAX);
        assert!(!handed_over(|| dial.holds_datagram(), reader));
        assert_eq!(handed_over(|| dial.step_due_ms(), reader), None);
        assert_eq!(handed_over(|| dial.send_to(SERVER, b"to"), reader), Ok(()));

        let reader = || assert_eq!(port.step_due_ms(), None, "no handshake of the port's");
        assert_eq!(handed_over(|| port.sessions(), reader), 1);
        assert_eq!(
            handed_over(|| port.try_recv_by(own(), &mut buf), reader),
            Ok(Some(Received::whole(2, CLIENT)))
        );
        assert!(!handed_over(|| port.holds_datagram(), reader));
        assert_eq!(handed_over(|| port.step_due_ms(), reader), None);
        assert_eq!(handed_over(|| port.send_to(CLIENT, b"fro"), reader), Ok(()));

        let reader = || assert_eq!(dial.step_due_ms(), None, "no handshake of the dial's");
        assert_eq!(
            handed_over(|| dial.try_recv_by(own(), &mut buf), reader),
            Ok(Some(Received::whole(3, SERVER)))
        );
        let reader = || assert_eq!(port.step_due_ms(), None, "no handshake of the port's");
        handed_over(|| port.forget_peer(CLIENT), reader);
        assert_eq!(port.sessions(), 0, "the peer's place freed");
    }
}
