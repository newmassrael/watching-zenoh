// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A secure channel as a stream over a stream, whatever library seals its records: [`TlsStream`]
//! is a [`StreamSocket`] over another one, [`TlsDial`] the [`StreamDial`] that connects the
//! stream under it and completes the handshake before the link sees a byte, and [`TlsListener`]
//! the [`StreamListen`] that takes a connection and completes the handshake as the accepting end.
//! A dial begun without waiting ([`StreamDial::dial_started`]) runs the same handshake one step
//! for each ask of [`StreamSocket::connected`], so whoever holds the session while it asks never
//! waits on the peer's records. The stream link's framing, loss handling and lent-slot send
//! ([`crate::stream_link`]) stay written once: they run over this stream as over a plain
//! connection.
//!
//! What a library does is behind two traits: [`SealedChannel`], one session that moves its records
//! through the stream below, and [`ChannelPolicy`], what makes one for a dial or an accept and says
//! who the peer is. Each channel call is handed the stream below as a [`Transport`] for that call
//! alone, and reaches it only by calls that do not wait: a stream with no room is a want-write and
//! one with nothing to read a want-read, which the call returns with. The waits between calls are
//! the stream below's, made outside every channel call. A channel that keeps its session under a
//! lock holds that lock across its calls on the stream below, each one system call that does not
//! wait: a send on one thread waits for a read another thread is making, for as long as the host
//! takes to answer it and never for the peer, so two peers whose streams fill each other at once
//! each go on reading what the other sent.

use core::cell::{Cell, RefCell};
use core::ffi::c_int;
use core::fmt::Debug;
use core::net::{IpAddr, SocketAddr};

use wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES;
use wz_session_core::link::{LinkCause, LinkCauseKind};
use wz_session_core::transport_refusal::LinkOpenError;

use crate::read_right::ReadRight;
use crate::session_drive::LinkProto;
use crate::stream_link::{
    made_in_waits, DialPeer, StreamDial, StreamEnds, StreamListen, StreamSocket, Taken, WriteWake,
};
#[cfg(feature = "link-expiry")]
use crate::stream_link::{ms_until_unix, WallClock};
use crate::ClockSource;

/// The zid a peer's key names it by (decision D1).
pub type Zid = [u8; CREDENTIAL_ZID_BYTES];

/// Which end of the handshake a session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The end that dialled.
    Client,
    /// The end that accepted.
    Server,
}

/// A call that cannot finish until the transport moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    /// The call needs bytes from the peer.
    Read,
    /// The call needs the transport to take bytes.
    Write,
}

/// What a session call came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step<T> {
    /// Done, with this result.
    Done(T),
    /// Call again once the transport can move.
    Wait(Want),
}

/// What a call on the stream below did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Io {
    /// This many bytes were taken or read; a read of 0 is the end of the stream.
    Done(usize),
    /// Nothing can move now: the stream has no room, or no byte to read.
    WouldBlock,
    /// The stream failed. Whoever handed it keeps the reason; the channel states its own
    /// transport failure ([`ChannelError::TRANSPORT`]).
    Failed,
}

/// The stream below as a channel call reaches it: calls that never wait.
pub trait Transport {
    /// Take up to `buf.len()` bytes.
    fn send(&self, buf: &[u8]) -> Io;
    /// Read up to `buf.len()` bytes.
    fn recv(&self, buf: &mut [u8]) -> Io;
}

/// A channel's failure, as the stream over it needs to read it.
pub trait ChannelError: Copy + Debug {
    /// The failure the channel states when the stream under it failed.
    const TRANSPORT: Self;
    /// The channel's memory ran out: what a listener records for a connection it had no room for.
    const OUT_OF_MEMORY: Self;
    /// The end certificate the peer presented cannot be read as a certificate
    /// (`wz_session_core::credential_identity::UnreadCertificate`): a stream whose link reads its
    /// peer's name is refused at its handshake's end over it ([`TlsStream`]'s opening).
    const UNREAD_CERTIFICATE: Self;

    /// The failure as a stack's dial states it: memory with no room is worth a later try as a full
    /// table is, a policy that cannot make a session is permanent, anything else is the other end
    /// not taking the link.
    fn link_open(self) -> LinkOpenError;

    /// The channel's own number for the failure, told beside its kind; 0 where it has none, the
    /// provided answer.
    fn code(self) -> i32 {
        0
    }
}

/// One session of a secure channel, which moves its records through the stream below: each call
/// is handed that stream as a [`Transport`] and reaches it only by calls that do not wait. The
/// calls take `&self` because a link's read and a send on it reach the channel from two threads
/// at once; an implementation keeps two calls from overlapping, and a build of one thread may
/// refuse a call made inside another.
pub trait SealedChannel {
    /// Why a call failed.
    type Error: ChannelError;

    /// Advance the handshake through `io`: done once the session is open and its last flight has
    /// reached the stream below, which the peer waits for; otherwise what the call waits for. A
    /// call after the session is done only moves what is left of that flight.
    fn handshake<T: Transport>(&self, io: &T) -> Result<Step<()>, Self::Error>;

    /// Send `bytes` through `io` as far as the stream below takes them now: how many of them are
    /// taken, counting only bytes whose records have reached the stream below. A record that
    /// reached it in part is finished by the next call, which is handed the bytes this one did not
    /// take, from the first.
    fn write<T: Transport>(&self, io: &T, bytes: &[u8]) -> Result<usize, Self::Error>;

    /// Open application data into `buf`, reading the stream below through `io` as far as it has
    /// bytes now: how many bytes, 0 when the peer ended the session.
    fn read<T: Transport>(&self, io: &T, buf: &mut [u8]) -> Result<Step<usize>, Self::Error>;

    /// Whether the channel holds bytes a read can use without the stream below: opened data not
    /// read, or ciphertext not opened.
    fn holds_unread(&self) -> bool;

    /// Send the notice that the session ends through `io`, as far as the stream below takes it
    /// now; best effort.
    fn close_notify<T: Transport>(&self, io: &T);

    /// The zid of the key the peer's certificate carries, once the handshake is done.
    fn peer_zid(&self) -> Result<Zid, Self::Error>;

    /// The first instant, in seconds since the Unix epoch, at which a certificate of the chain the
    /// peer presented is no longer valid (the least `notAfter` of the chain), once the handshake
    /// is done: `None` for a peer that presented no chain, and a chain whose dates cannot be read
    /// is the channel's failure, as upstream zenoh reads the expiry of a link
    /// (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @ `fn get_cert_chain_expiration(`). The
    /// provided form is a channel that reads no dates, whose streams close at none.
    fn peer_chain_expiry(&self) -> Result<Option<u64>, Self::Error> {
        Ok(None)
    }

    /// Lend `read` the DER of the end certificate the peer presented, the first of its chain,
    /// once the handshake is done; nothing for a peer that presented none. Upstream zenoh reads
    /// the name a link reports off that certificate (`io/zenoh-links/zenoh-link-tls/src/unicast.rs`
    /// @ `fn get_server_cert_common_name(`), which [`TlsStream`] does through
    /// [`StreamSocket::peer_common_name`]. The provided form is a channel that keeps no
    /// certificate.
    fn lend_peer_end(&self, read: &mut dyn FnMut(&[u8])) {
        let _ = read;
    }

    /// The negotiated cipher suite, once the handshake is done.
    fn suite(&self) -> Option<&'static str>;
}

/// The error of a policy's channel.
pub type PolicyError<P> = <<P as ChannelPolicy>::Channel as SealedChannel>::Error;

/// Why a policy made no channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused<E> {
    /// The memory the channel's ciphertext lies in was not there, as a stack's dial states it.
    Link(LinkOpenError),
    /// The library refused the session.
    Channel(E),
}

impl<E: ChannelError> Refused<E> {
    /// The refusal as a stack's dial states it.
    pub fn link_open(self) -> LinkOpenError {
        match self {
            Refused::Link(e) => e,
            Refused::Channel(e) => e.link_open(),
        }
    }
}

/// What makes the session of a dial or an accept, and how it answers "who is the peer".
pub trait ChannelPolicy {
    /// The session it makes.
    type Channel: SealedChannel;

    /// A session of `role`, for a dial of the server `name` when it is the client. The memory
    /// the session needs is claimed first, so a dial with no room for a stream never connects.
    fn open(
        &self,
        role: Role,
        name: Option<DialName<'_>>,
    ) -> Result<Self::Channel, Refused<PolicyError<Self>>>;

    /// Whether the peer is known by its key alone: then a handshake that names no key is no
    /// handshake. Where it is not, the peer's chain was verified, and it may present none.
    fn pinned(&self) -> bool;
}

/// Why a [`TlsStream`] call failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsStreamError<E, C> {
    /// The stream under the channel failed, for this reason.
    Transport(E),
    /// The channel failed.
    Tls(C),
    /// The channel or the stream below answered a length past the buffer it was handed (bytes it
    /// holds to write, or bytes it read): it broke its contract, and nothing past the buffer is
    /// read.
    Overlong,
}

/// The stream below as a channel call of a [`TlsStream`] reaches it: its failure, or a length it
/// answered past the buffer it was handed, kept for the error the stream answers.
struct Below<'a, S: StreamSocket, C: SealedChannel> {
    socket: &'a S,
    /// The right to read the stream below, of a call that may: one made for a write reads nothing,
    /// since the channel's reader may be reading the stream beside it.
    right: Cell<Option<ReadRight<'a>>>,
    fault: Cell<Option<TlsStreamError<S::Error, C::Error>>>,
}

impl<S: StreamSocket, C: SealedChannel> Below<'_, S, C> {
    /// Keep `fault` and answer the call failed.
    fn failed(&self, fault: TlsStreamError<S::Error, C::Error>) -> Io {
        self.fault.set(Some(fault));
        Io::Failed
    }
}

impl<S: StreamSocket, C: SealedChannel> Transport for Below<'_, S, C> {
    fn send(&self, buf: &[u8]) -> Io {
        match self.socket.write(buf) {
            Ok(0) => Io::WouldBlock,
            Ok(n) if n <= buf.len() => Io::Done(n),
            Ok(_) => self.failed(TlsStreamError::Overlong),
            Err(e) => self.failed(TlsStreamError::Transport(e)),
        }
    }

    fn recv(&self, buf: &mut [u8]) -> Io {
        let len = buf.len();
        let Some(mut right) = self.right.take() else {
            return Io::WouldBlock;
        };
        let read = self.socket.try_read_by(right.lend(), buf);
        self.right.set(Some(right));
        match read {
            Ok(None) => Io::WouldBlock,
            Ok(Some(n)) if n <= len => Io::Done(n),
            Ok(Some(_)) => self.failed(TlsStreamError::Overlong),
            Err(e) => self.failed(TlsStreamError::Transport(e)),
        }
    }
}

/// The stream below once it failed: what came before is read and no more is waited for, and what the
/// channel still writes goes nowhere.
#[cfg(feature = "call-cause")]
struct Came<'a, T>(&'a T);

#[cfg(feature = "call-cause")]
impl<T: Transport> Transport for Came<'_, T> {
    fn send(&self, buf: &[u8]) -> Io {
        Io::Done(buf.len())
    }

    // The end of the stream says nothing the failure did not.
    fn recv(&self, buf: &mut [u8]) -> Io {
        match self.0.recv(buf) {
            Io::Done(n) if n > 0 => Io::Done(n),
            _ => Io::WouldBlock,
        }
    }
}

/// The channel's failure as the channel states it: the stream below failing is its transport's.
fn tls_error<E, C: ChannelError>(e: TlsStreamError<E, C>) -> C {
    match e {
        TlsStreamError::Tls(e) => e,
        // A length past the buffer is the stream the link stands on broken, as a failing one is.
        TlsStreamError::Transport(_) | TlsStreamError::Overlong => C::TRANSPORT,
    }
}

/// A secure channel over the connected stream `S`, its handshake done: the bytes the link
/// writes leave as records the channel `C` sealed and the bytes it reads arrive from them, and
/// the peer is the holder of the key whose zid [`TlsStream::peer_zid`] names.
///
/// It moves to another thread and is shared between threads wherever `S` and `C` are, as a
/// link whose regions' flags are atomic asks of the socket it holds.
pub struct TlsStream<S: StreamSocket + 'static, C: SealedChannel> {
    socket: S,
    channel: C,
    /// The zid of the key the peer's certificate carries: always there for a pinned stream, and
    /// for a chain stream whenever the peer presented a certificate (a server that asked for no
    /// client certificate has none to name).
    peer_zid: Option<Zid>,
    /// Whether a handshake that named no key is refused ([`TlsPolicy::pinned`]).
    pinned: bool,
    /// How far a stream begun without waiting is in its opening; `Open` for one handed out whole.
    opening: Opening,
    /// The wall clock the peer's expiry is read against, for a stream told to close at it
    /// ([`TlsDial::closing_at_expiry`]); `None` for one that closes at no date.
    #[cfg(feature = "link-expiry")]
    expiry_clock: Option<WallClock>,
    /// When the chain the peer presented expires, in seconds since the Unix epoch
    /// ([`SealedChannel::peer_chain_expiry`]): read once the handshake is done, and only by a
    /// stream told to close at it.
    #[cfg(feature = "link-expiry")]
    expires_at_unix: Option<u64>,
}

/// Where a [`TlsStream`] is in its opening.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Opening {
    /// The stream under the channel is still connecting.
    Connecting,
    /// Connected; the handshake has not finished, and its last turn waits for this.
    Handshaking(Want),
    /// The handshake is done and the peer is known.
    Open,
}

impl<S: StreamSocket + 'static, C: SealedChannel> TlsStream<S, C> {
    /// The channel over `socket` whose session is `channel`, made under a policy that is
    /// `pinned` or not, at `opening`.
    fn over(socket: S, channel: C, pinned: bool, opening: Opening) -> Self {
        Self {
            socket,
            channel,
            peer_zid: None,
            pinned,
            opening,
            #[cfg(feature = "link-expiry")]
            expiry_clock: None,
            #[cfg(feature = "link-expiry")]
            expires_at_unix: None,
        }
    }

    /// The stream told to close when the chain its peer presents expires on `wall`; `None`
    /// leaves it closing at no date. Told before the handshake ends, which is when the date is
    /// read.
    #[cfg(feature = "link-expiry")]
    fn closing_at(mut self, wall: Option<WallClock>) -> Self {
        self.expiry_clock = wall;
        self
    }

    /// The channel `channel` over the connected `socket`, its handshake not begun: it runs one
    /// turn for each ask of [`StreamSocket::connected`], as a dial begun without waiting does once
    /// its stream is connected.
    pub fn handshaking(socket: S, channel: C, pinned: bool) -> Self {
        Self::over(socket, channel, pinned, Opening::Handshaking(Want::Read))
    }

    /// The stream under the channel.
    pub fn below(&self) -> &S {
        &self.socket
    }

    /// The zid of the key the peer proved in the handshake (decision D1).
    pub fn peer_zid(&self) -> Option<Zid> {
        self.peer_zid
    }

    /// The negotiated cipher suite.
    pub fn suite(&self) -> Option<&'static str> {
        self.channel.suite()
    }

    /// `call` on the channel, handed the stream below: a failure of that stream, or a length it
    /// answered past the buffer it was handed, is the stream's error and not the channel's.
    fn through<U>(
        &self,
        right: Option<ReadRight<'_>>,
        call: impl FnOnce(&C, &Below<'_, S, C>) -> Result<U, C::Error>,
    ) -> Result<U, TlsStreamError<S::Error, C::Error>> {
        let below: Below<'_, S, C> = Below {
            socket: &self.socket,
            right: Cell::new(right),
            fault: Cell::new(None),
        };
        let out = call(&self.channel, &below);
        match (out, below.fault.into_inner()) {
            (Ok(out), _) => Ok(out),
            (Err(_), Some(fault)) => Err(fault),
            (Err(e), None) => Err(TlsStreamError::Tls(e)),
        }
    }

    /// One turn of the handshake, as far as it goes without waiting: done once the session is and
    /// its last flight has reached the stream below; otherwise what the turn waits for.
    fn open_turn(&mut self) -> Result<Step<()>, TlsStreamError<S::Error, C::Error>> {
        // SAFETY: the stream is borrowed alone for the turn, and the one below it is its own.
        let right = unsafe { ReadRight::of_one_socket() };
        let turn = self.through(Some(right), |channel, io| channel.handshake(io));
        #[cfg(feature = "call-cause")]
        if let Err(TlsStreamError::Transport(lost)) = turn {
            return Err(self.told_by_peer(lost));
        }
        turn
    }

    /// Why the handshake ended, its stream below having failed for `lost`: what the peer said of it
    /// in the records that came before, an alert as a rule, else `lost`. A peer that refuses this
    /// end closes behind its alert, and the write that finds it closed fails with the alert unread.
    ///
    /// The session is run on over a stream that carries nothing more, since the alert is under the
    /// keys of a handshake this end may not have finished.
    #[cfg(feature = "call-cause")]
    #[cold]
    #[inline(never)]
    fn told_by_peer(&mut self, lost: S::Error) -> TlsStreamError<S::Error, C::Error> {
        // SAFETY: as in `Self::open_turn`, whose right is gone.
        let right = unsafe { ReadRight::of_one_socket() };
        let told = self.through(Some(right), |channel, io| {
            let came = Came(io);
            if let Step::Done(()) = channel.handshake(&came)? {
                channel.read(&came, &mut [0])?;
            }
            Ok(())
        });
        match told {
            Err(TlsStreamError::Tls(why)) => TlsStreamError::Tls(why),
            _ => TlsStreamError::Transport(lost),
        }
    }

    /// Keep the peer the finished handshake names, and open: refused when it is not who the policy
    /// needs, the stream still not open.
    fn learn_peer(&mut self) -> Result<(), C::Error> {
        self.peer_zid = if self.pinned {
            // A pinned peer is known by its key: a handshake that gave none is no handshake.
            Some(self.channel.peer_zid()?)
        } else {
            // A chain peer was verified by its chain; the key is only named when it presented one.
            self.channel.peer_zid().ok()
        };
        // Only a stream told to close at its peer's expiry reads the date, and one that cannot
        // read it is refused, as upstream's accept skips a link whose expiry it cannot read
        // (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @ `if tls_close_link_on_expiration {`).
        // A peer that presented no chain (a client of a listener that asks for none) has no date.
        #[cfg(feature = "link-expiry")]
        if self.expiry_clock.is_some() {
            self.expires_at_unix = self.channel.peer_chain_expiry()?;
        }
        // A stream whose link names its peer by its certificate reads that certificate whole, and
        // one it cannot read is refused here, before the link is made, as upstream's dial fails
        // and its accept skips the connection (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @
        // `let auth_identifier = get_server_cert_common_name(tls_conn)?;` and
        // `tracing::warn!("Error getting client cert common name: {e}");`). One whose common name
        // is longer than a link keeps is refused the same way, so no link stands whose name a
        // snapshot of it could not hold.
        #[cfg(all(
            feature = "peer-cert-names",
            feature = "secure-stream",
            feature = "alloc",
            not(feature = "session-slot")
        ))]
        {
            let mut read = true;
            self.channel.lend_peer_end(&mut |der| {
                read = wz_session_core::credential_identity::link_common_name(der).is_ok();
            });
            if !read {
                return Err(C::Error::UNREAD_CERTIFICATE);
            }
        }
        self.opening = Opening::Open;
        Ok(())
    }
}

impl<S: StreamSocket + 'static, C: SealedChannel> StreamSocket for TlsStream<S, C> {
    type Error = TlsStreamError<S::Error, C::Error>;
    type Carried = crate::erased_socket::Present;

    /// The stream under the channel tells its own number, and the channel its own.
    fn lost_cause_of(error: &Self::Error) -> wz_session_core::link::LostCause {
        match error {
            TlsStreamError::Transport(below) => S::lost_cause_of(below),
            TlsStreamError::Tls(why) => wz_session_core::link::LostCause::of_channel(why.code()),
            TlsStreamError::Overlong => wz_session_core::link::LostCause::found(
                wz_session_core::link::LinkCauseKind::Overread,
                wz_session_core::link::LostCause::OsError(0),
            ),
        }
    }

    // The channel takes what the stream below takes: over one that writes without waiting, a
    // record it has no room for waits in the session, and the write answers what reached the
    // stream below before it.
    const WRITES_NOW: bool = S::WRITES_NOW;

    // The channel is let go of as the connection under it is.
    const CLOSE_WITH_UNREAD_RESETS: bool = S::CLOSE_WITH_UNREAD_RESETS;

    // What the channel sealed is the stream's below to hold for the peer.
    fn holds_sent(&self) -> bool {
        self.socket.holds_sent()
    }

    // What the channel sealed is acknowledged and comes in as a plain stream's bytes are.
    fn peer_counts(&self) -> Option<crate::session_drive::PeerCounts> {
        self.socket.peer_counts()
    }

    // A record the stream below took in part is the channel's to finish, and no byte of it is
    // answered until it is.
    const TAKES_UNCOUNTED: bool = true;

    // The channel hands out one record a read.
    const READS_RECORDS: bool = true;

    // The channel's ends are the connection's, under its own protocol.
    fn ends(&self) -> StreamEnds<'_> {
        self.socket.ends().speaking(LinkProto::Tls)
    }

    // The channel is on the NICs of the connection under it.
    fn interfaces_of(&self, address: core::net::IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        self.socket.interfaces_of(address, each)
    }

    // The channel's link is sized by the connection under it, as upstream's TLS link reads the
    // MSS of its TCP socket.
    fn tcp_connection(&self) -> Option<wz_session_core::session_init_params::TcpConnection> {
        self.socket.tcp_connection()
    }

    // The peer is named once the handshake has made it known, by its end certificate.
    fn peer_common_name(&self, read: &mut dyn FnMut(&str)) {
        if self.opening != Opening::Open {
            return;
        }
        self.channel.lend_peer_end(&mut |der| {
            if let Ok(Some(name)) = wz_session_core::credential_identity::end_common_name(der) {
                read(name);
            }
        });
    }

    // A write's bytes are taken once the records they were sealed into have reached the stream
    // below, so the link keeps what it owes, and asks for room, as over a plain connection.
    // Out of line: the link writes every kind of stream in one frame, which would hold what this
    // one lends its channel under a plain connection's write too.
    #[inline(never)]
    fn write(&self, bytes: &[u8]) -> Result<usize, Self::Error> {
        self.through(None, |channel, io| channel.write(io, bytes))
    }

    // Bytes the session opened and the link has not read, and ciphertext the stream delivered
    // that the session has not opened, lie in the channel where the socket's wait does not see
    // them: the socket is waited on only when there are none.
    fn wait_readable(&self, timeout_ms: c_int) {
        if !self.channel.holds_unread() {
            self.socket.wait_readable(timeout_ms);
        }
    }

    // A write takes bytes only as far as their records reach the stream below, so that stream's
    // room is the channel's.
    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        self.socket.wait_writable(timeout_us)
    }

    // The input the channel has read is the link's to take with its next read; the stream below
    // tells of what comes after it.
    fn wait_to_write(&self, timeout_us: u64, input: bool) -> (WriteWake, u64) {
        self.socket.wait_to_write(timeout_us, input)
    }

    // The same room, waited on from another thread: the stream's own wait, handed out.
    crate::with_heap_link_seams! {
        fn room_wait(&self) -> Option<crate::session_drive::WaitOn> {
            self.socket.room_wait()
        }

        // The records the stream below delivers are waited for there; what the channel holds of
        // them already is told apart (`Self::holds_unread`), as the stream's own wait reads it.
        fn input_wait(&self) -> Option<crate::session_drive::WaitOn> {
            self.socket.input_wait()
        }

        fn holds_unread(&self) -> bool {
            self.channel.holds_unread()
        }

    }

    /// A stream begun without waiting connects the stream under it, then runs one turn of its
    /// handshake for each ask: a turn that waits for the peer's records (or for room) answers
    /// `Ok(false)` and is taken up again at the next ask. The stream keeps no deadline of its
    /// own; whoever asks gives the dial up (the engine at its open deadline), and dropping the
    /// stream ends the connection.
    fn connected(&mut self) -> Result<bool, Self::Error> {
        if self.opening == Opening::Connecting {
            match self.socket.connected() {
                Ok(false) => return Ok(false),
                Ok(true) => self.opening = Opening::Handshaking(Want::Read),
                Err(e) => return Err(TlsStreamError::Transport(e)),
            }
        }
        if let Opening::Handshaking(_) = self.opening {
            if let Step::Wait(want) = self.open_turn()? {
                self.opening = Opening::Handshaking(want);
                return Ok(false);
            }
            // Done, but the peer is not who the policy needs.
            if let Err(e) = self.learn_peer() {
                self.socket.shutdown();
                return Err(TlsStreamError::Tls(e));
            }
        }
        Ok(true)
    }

    // The channel's own reason where it has one: a memory with no room is worth a later try, a
    // policy that makes no session is not. A connection the stream below did not make is told as
    // that stream tells it.
    fn open_refused(why: Self::Error) -> LinkOpenError {
        match why {
            TlsStreamError::Transport(below) => S::open_refused(below),
            TlsStreamError::Tls(why) => why
                .link_open()
                .told_by(|| LinkCause::new(LinkCauseKind::Secure, why.code())),
            TlsStreamError::Overlong => tls_error(why).link_open(),
        }
    }

    // A wait for the peer's records tells no time, so it is counted whole.
    fn wait_opening(&self, timeout_us: u64) -> u64 {
        match self.opening {
            Opening::Handshaking(Want::Read) => {
                let wait_us = timeout_us.min(HANDSHAKE_READ_WAIT_US);
                let wait_ms = c_int::try_from(wait_us.div_ceil(1_000)).unwrap_or(c_int::MAX);
                self.socket.wait_readable(wait_ms);
                wait_us
            }
            Opening::Handshaking(Want::Write) => self.socket.wait_writable(timeout_us).1,
            Opening::Connecting | Opening::Open => self.socket.wait_opening(timeout_us),
        }
    }

    crate::with_heap_link_seams! {
        // While the stream below connects its wait is that stream's; a handshake waits for the
        // peer's records, or for room for its own.
        fn opening_wait(&self) -> Option<crate::session_drive::LinkWait> {
            let below = self.socket.opening_wait()?;
            Some(match self.opening {
                Opening::Handshaking(Want::Read) => crate::session_drive::LinkWait::input(below.on),
                Opening::Handshaking(Want::Write) => crate::session_drive::LinkWait::room(below.on),
                Opening::Connecting | Opening::Open => below,
            })
        }

        const NAMES_OPENING: bool = S::NAMES_OPENING;
    }

    // The session reads the stream below without waiting: nothing until a whole record came.
    fn try_read_by(
        &self,
        right: ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, Self::Error> {
        Ok(
            match self.through(Some(right), |channel, io| channel.read(io, buf))? {
                Step::Done(n) => Some(n),
                Step::Wait(_) => None,
            },
        )
    }

    // The notice is sealed as any record is and leaves as far as the stream below takes it now;
    // it is not waited for.
    fn shutdown(&self) {
        let _ = self.through(None, |channel, io| {
            channel.close_notify(io);
            Ok(())
        });
        self.socket.shutdown();
    }

    fn peer_credential_zid(&self) -> Option<Zid> {
        // The handshake had the peer sign with the key, under either trust. Whether the zid the
        // peer states is the one this names is the session's to judge (`zid_is_bound`): a peer
        // vouched for by an authority may state another, which is then only a claim.
        self.peer_zid
    }

    #[cfg(feature = "link-expiry")]
    fn expiry_left_ms(&self) -> Option<u64> {
        let wall = self.expiry_clock?;
        Some(ms_until_unix(self.expires_at_unix?, wall))
    }
}

/// The most one wait for a handshake's records takes, in microseconds, the time a dial gives up in
/// being read between waits: a wait for the peer's records tells no time, so it is counted whole.
const HANDSHAKE_READ_WAIT_US: u64 = 100_000;

/// How long a dial made in the call ([`StreamDial::dial`]) waits for the peer: `waits` waits of
/// `wait_ms` each, for its connection, its records or the room it makes by reading, after which the
/// peer is taken as not answering and the dial is refused. A dial begun without waiting is given up
/// by whoever asks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandshakeBudget {
    /// One wait on the stream, in milliseconds.
    pub wait_ms: c_int,
    /// How many waits the handshake may spend on the peer.
    pub waits: u32,
}

impl HandshakeBudget {
    /// Ten seconds in waits of 100 ms: zenoh's own link open timeout, and well past a software
    /// P-256 handshake on the kit (about 1.5 s per role, Round 3495).
    pub const DEFAULT: Self = Self {
        wait_ms: 100,
        waits: 100,
    };
}

/// The name a dial knows its server by: the host name its endpoint writes, which is the server's
/// at every address the name resolved to, as zenoh-pico sets it
/// (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @
/// `mbedret = mbedtls_ssl_set_hostname(&sock->_tls_ctx->_ssl, hostname);`); or the address it
/// connects to, for an endpoint that writes an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialName<'a> {
    /// The host name the endpoint writes.
    Host(&'a str),
    /// The address the dial connects to.
    Address(IpAddr),
}

impl<'a> DialName<'a> {
    /// The name of a dial of `to` as an address of `peer`.
    pub fn of(to: SocketAddr, peer: DialPeer<'a>) -> Self {
        peer.host_name()
            .map_or(DialName::Address(to.ip()), DialName::Host)
    }
}

/// How a listener times one inbound handshake: the time now, on the clock the deadline is kept
/// on, and how long a handshake may take on that clock. The accept never blocks on the network
/// (the node's loop is what waits), so a handshake that is waiting for its peer is looked at
/// again on the next accept and ends by this deadline, not by a count of waits.
///
/// The clock is the one the listener's sessions run on, so that a program that moves its
/// session's time itself (paused, or faster than the wall) moves this deadline with it:
/// [`AcceptBudget`] reads a clock an image supplies as a function, [`ClockedAccept`] reads the
/// clock source a session of the cooperative runtime is driven by.
pub trait AcceptTimer: Clone {
    /// The time now, in milliseconds of a monotonic clock.
    fn now_ms(&self) -> u64;

    /// The time one inbound handshake may take, in milliseconds of that clock.
    fn timeout_ms(&self) -> u64;
}

/// How long a listener lets one inbound handshake take before it drops the connection, on a
/// clock the deploy supplies as a function: an image whose sessions run on the platform's own
/// monotonic clock.
#[derive(Clone, Copy)]
pub struct AcceptBudget {
    /// A monotonic clock, in milliseconds.
    pub clock: fn() -> u64,
    /// The time one inbound handshake may take, in milliseconds.
    pub timeout_ms: u64,
}

impl AcceptTimer for AcceptBudget {
    fn now_ms(&self) -> u64 {
        (self.clock)()
    }

    fn timeout_ms(&self) -> u64 {
        self.timeout_ms
    }
}

/// How long a listener lets one inbound handshake take, on the clock source its sessions are
/// driven by: the same clock their lease, keepalive and handshake deadlines read, whether the
/// host's or one a program moves.
#[derive(Clone, Copy)]
pub struct ClockedAccept<C> {
    /// The sessions' clock source.
    pub clock: C,
    /// The time one inbound handshake may take, in milliseconds of that clock.
    pub timeout_ms: u64,
}

impl<C: ClockSource + Clone> AcceptTimer for ClockedAccept<C> {
    fn now_ms(&self) -> u64 {
        self.clock.now_us() / 1_000
    }

    fn timeout_ms(&self) -> u64 {
        self.timeout_ms
    }
}

/// The dial of a secure channel: the stream `D` connects, then a handshake under the policy `P`
/// the dial was made with. The link sees the stream only once the peer is known by it. The same
/// value listens (`StreamDial::listen`, which a build without the heap link seams does not have,
/// and [`TlsDial::listener`]) once it has an [`AcceptTimer`] (`A`), an [`AcceptBudget`] unless
/// it was given another.
#[derive(Clone, Copy)]
pub struct TlsDial<D, P, A = AcceptBudget> {
    inner: D,
    policy: P,
    budget: HandshakeBudget,
    accept: Option<A>,
    /// The wall clock the streams of the dial, and of the listener it makes, read their peers'
    /// expiry against ([`Self::closing_at_expiry`]); `None` for streams that close at no date.
    #[cfg(feature = "link-expiry")]
    expiry_clock: Option<WallClock>,
}

impl<D, P> TlsDial<D, P> {
    /// The channel `policy` makes, over the streams `inner` connects.
    pub const fn new(inner: D, policy: P) -> Self {
        Self {
            inner,
            policy,
            budget: HandshakeBudget::DEFAULT,
            accept: None,
            #[cfg(feature = "link-expiry")]
            expiry_clock: None,
        }
    }
}

impl<D, P, A> TlsDial<D, P, A> {
    /// The dial with another handshake budget.
    #[must_use]
    pub const fn with_budget(mut self, budget: HandshakeBudget) -> Self {
        self.budget = budget;
        self
    }

    /// The dial that can also listen, dropping an inbound handshake that outlasts `accept`.
    #[must_use]
    pub fn with_accept<B: AcceptTimer>(self, accept: B) -> TlsDial<D, P, B> {
        TlsDial {
            inner: self.inner,
            policy: self.policy,
            budget: self.budget,
            accept: Some(accept),
            #[cfg(feature = "link-expiry")]
            expiry_clock: self.expiry_clock,
        }
    }

    /// The dial whose streams, and those of the listener it makes, close when the certificate
    /// chain their peer presented expires on `wall`
    /// (`transport/link/tls/close_link_on_expiration`): each says how long is left
    /// ([`StreamSocket::expiry_left_ms`]) to the session of the link over it, which ends the
    /// link there. `None`, as a dial is made, keeps no date and reads no clock.
    #[cfg(feature = "link-expiry")]
    #[must_use]
    pub const fn closing_at_expiry(mut self, wall: Option<WallClock>) -> Self {
        self.expiry_clock = wall;
        self
    }
}

impl<D, P: ChannelPolicy + Clone, A: AcceptTimer> TlsDial<D, P, A> {
    /// The listener over the one `inner` a platform opened, under this dial's policy. A dial with
    /// no [`AcceptTimer`] does not listen: [`LinkOpenError::Unsupported`].
    pub fn listener<L: StreamListen>(&self, inner: L) -> Result<TlsListener<L, P, A>, LinkOpenError>
    where
        L::Stream: 'static,
    {
        let accept = self.accept.clone().ok_or(LinkOpenError::Unsupported)?;
        Ok(TlsListener {
            inner,
            policy: self.policy.clone(),
            accept,
            pending: RefCell::new(None),
            dropped: Cell::new(0),
            last_drop: Cell::new(None),
            #[cfg(feature = "link-expiry")]
            expiry_clock: self.expiry_clock,
        })
    }
}

impl<D: StreamDial, P: ChannelPolicy + Clone + 'static, A: AcceptTimer + 'static> StreamDial
    for TlsDial<D, P, A>
where
    D::Stream: 'static,
{
    type Stream = TlsStream<D::Stream, P::Channel>;

    // A secure listener over the listener of the dial it wraps, held by value as that one is.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    type Listener = CountedTlsListener<D::Listener, P, A>;

    // The channel connects over the dial it wraps, so it reaches the families that dial does.
    const IPV6: bool = D::IPV6;

    /// The stream waited for in the call, its connection and its handshake held together to the
    /// dial's [`HandshakeBudget`].
    fn dial(&self, to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
        let wait_us = u64::try_from(self.budget.wait_ms)
            .unwrap_or(0)
            .saturating_mul(1_000);
        made_in_waits(
            self.dial_started(to)?,
            wait_us.saturating_mul(u64::from(self.budget.waits)),
            wait_us,
        )
    }

    fn dial_started(&self, to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
        self.dial_for(to, DialPeer::NONE)
    }

    /// The server is named by the host name `peer` writes, at whichever of its addresses `to`
    /// is, or else by `to`'s address. The session is made under the policy and the stream under the
    /// channel begun, and the stream returned at once: it connects and completes its handshake as
    /// it is asked ([`StreamSocket::connected`]), given up by whoever asks it.
    fn dial_for(&self, to: SocketAddr, peer: DialPeer<'_>) -> Result<Self::Stream, LinkOpenError> {
        // The session first: a dial with no room for a stream, or a policy that cannot make a
        // session, never connects.
        let channel = self
            .policy
            .open(Role::Client, Some(DialName::of(to, peer)))
            .map_err(Refused::link_open)?;
        // The stream under the channel is a dial of the same endpoint, so the dial it wraps finds
        // what that endpoint states of its own.
        let stream = TlsStream::over(
            self.inner.dial_for(to, peer)?,
            channel,
            self.policy.pinned(),
            Opening::Connecting,
        );
        #[cfg(feature = "link-expiry")]
        let stream = stream.closing_at(self.expiry_clock);
        Ok(stream)
    }

    // The trait declares the method where the runtime has its heap link layer, and this module's
    // own form of it is the typed `listen_counted`.
    crate::with_heap_link_seams! {
        fn listen(&self, at: SocketAddr) -> Result<Self::Listener, LinkOpenError> {
            self.listen_counted(at)
        }

        // The port the channel listens over is its dial's, sized by the endpoint as that dial
        // sizes one.
        fn listen_for(
            &self,
            at: SocketAddr,
            endpoint: &str,
            row: Option<usize>,
        ) -> Result<Self::Listener, LinkOpenError> {
            self.listen_counted_for(at, endpoint, row)
        }
    }
}

/// The listener [`TlsDial::listen_counted`] hands out: a secure listener over the listener `L`
/// of the dial it wraps, typed so its counts can be read.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type CountedTlsListener<L, P, A> = TlsListener<L, P, A>;

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<D: StreamDial, P: ChannelPolicy + Clone + 'static, A: AcceptTimer + 'static> TlsDial<D, P, A>
where
    D::Stream: 'static,
{
    /// [`StreamDial::listen`] of this dial, named apart for a program that reads the listener's
    /// [`TlsListener::dropped`] and [`TlsListener::last_drop`].
    pub fn listen_counted(
        &self,
        at: SocketAddr,
    ) -> Result<CountedTlsListener<D::Listener, P, A>, LinkOpenError> {
        self.listen_counted_for(at, "", None)
    }

    /// [`Self::listen_counted`] for `endpoint`, the port listened over handed it
    /// (`StreamDial::listen_for`).
    pub fn listen_counted_for(
        &self,
        at: SocketAddr,
        endpoint: &str,
        row: Option<usize>,
    ) -> Result<CountedTlsListener<D::Listener, P, A>, LinkOpenError> {
        // Checked before the port is bound, so a dial that cannot accept does not take the port.
        if self.accept.is_none() {
            return Err(LinkOpenError::Unsupported);
        }
        let inner = self.inner.listen_for(at, endpoint, row)?;
        self.listener(inner)
    }
}

/// An inbound connection whose handshake is not done.
struct Pending<S: StreamSocket + 'static, C: SealedChannel> {
    stream: TlsStream<S, C>,
    /// The listener's clock when the connection was taken.
    since_ms: u64,
    /// What the handshake's last turn waited for: the peer's records, or room for its flight.
    want: Want,
}

/// The listening end of a secure channel over the listener `L`: a connection `L` takes is not
/// handed on until its handshake is done, so the link above sees only streams whose peer the
/// policy accepted.
///
/// One handshake runs at a time, and each [`StreamListen::accept`] advances it without blocking
/// on the network: a connection arriving behind it waits in `L`'s own queue, the channel holds
/// one inbound session and not a table of them, and a peer that stalls is dropped by the
/// [`AcceptTimer`]. A handshake that fails (a peer that is not trusted, a plain TCP client, a
/// reset) is dropped and is not the listener's failure, but it is counted: [`Self::dropped`] and
/// [`Self::last_drop`] are how a program sees that the channel had no room for a handshake,
/// which the caller of `accept` otherwise sees only as nothing to accept.
pub struct TlsListener<L: StreamListen, P: ChannelPolicy, A = AcceptBudget>
where
    L::Stream: 'static,
{
    inner: L,
    policy: P,
    accept: A,
    pending: RefCell<Option<Pending<L::Stream, P::Channel>>>,
    dropped: Cell<u32>,
    last_drop: Cell<Option<PolicyError<P>>>,
    /// The wall clock of the dial the listener was made by ([`TlsDial::closing_at_expiry`]).
    #[cfg(feature = "link-expiry")]
    expiry_clock: Option<WallClock>,
}

impl<L: StreamListen, P: ChannelPolicy, A> TlsListener<L, P, A>
where
    L::Stream: 'static,
{
    /// End the inbound connection and look for the next.
    fn drop_pending(&self, pending: Pending<L::Stream, P::Channel>, why: Option<PolicyError<P>>) {
        pending.stream.socket.shutdown();
        self.dropped.set(self.dropped.get().saturating_add(1));
        self.last_drop.set(why);
    }

    /// The listener the connections are taken from.
    pub fn inner(&self) -> &L {
        &self.inner
    }

    /// How many inbound connections this listener took and ended without a stream: a handshake
    /// that failed, a peer the policy did not accept, a peer that stalled past the
    /// [`AcceptTimer`]. Saturates at `u32::MAX`.
    pub fn dropped(&self) -> u32 {
        self.dropped.get()
    }

    /// The channel's error for the latest drop, `None` when that drop had none (a stall past the
    /// budget) or when there has been none. Memory the channel had no room in is
    /// [`ChannelError::OUT_OF_MEMORY`].
    pub fn last_drop(&self) -> Option<PolicyError<P>> {
        self.last_drop.get()
    }
}

impl<L: StreamListen, P: ChannelPolicy, A: AcceptTimer> StreamListen for TlsListener<L, P, A>
where
    L::Stream: 'static,
{
    type Stream = TlsStream<L::Stream, P::Channel>;

    fn local(&self) -> SocketAddr {
        self.inner.local()
    }

    // The connection whose handshake runs is waited on for the peer's records, which its accept
    // reads; with none under way, the queue of the listener it takes them from.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn input_wait(&self) -> Option<crate::session_drive::WaitOn> {
        match self.pending.try_borrow() {
            Ok(pending) => match pending.as_ref() {
                Some(pending) => pending.stream.socket.input_wait(),
                None => self.inner.input_wait(),
            },
            Err(_) => None,
        }
    }

    // A handshake under way is stepped by each accept, at the session's every step, so its
    // deadline is read on time; with none, a connection is taken once the queue's wait finds one.
    #[cfg(feature = "secure-stream")]
    fn asked_when_ready(&self) -> bool {
        self.pending
            .try_borrow()
            .is_ok_and(|pending| pending.is_none())
    }

    // A flight the stream below had no room for moves on only once it has: the wait on the
    // connection's socket ends for that room too.
    #[cfg(feature = "secure-stream")]
    fn waits_for_room(&self) -> bool {
        self.pending.try_borrow().is_ok_and(|pending| {
            pending
                .as_ref()
                .is_some_and(|pending| pending.want == Want::Write)
        })
    }

    fn accept(&self, into: &mut Option<Self::Stream>) -> Taken {
        let Ok(mut slot) = self.pending.try_borrow_mut() else {
            return Taken::Gone;
        };
        if slot.is_none() {
            let socket = match self.inner.accepted() {
                Ok(Some(socket)) => socket,
                Ok(None) => return Taken::Nothing,
                Err(refused) => return Taken::of(refused),
            };
            match self.policy.open(Role::Server, None) {
                Ok(channel) => {
                    let stream = TlsStream::over(
                        socket,
                        channel,
                        self.policy.pinned(),
                        Opening::Handshaking(Want::Read),
                    );
                    #[cfg(feature = "link-expiry")]
                    let stream = stream.closing_at(self.expiry_clock);
                    *slot = Some(Pending {
                        stream,
                        since_ms: self.accept.now_ms(),
                        want: Want::Read,
                    });
                }
                Err(refused) => {
                    // Taken off the port and not served, as a node with no buffer for a link
                    // closes it: the peer sees the close. The caller is told by the error, and the
                    // drop is counted as any other is. No room for the stream's ciphertext (every
                    // cell of its table lent) is the channel's memory running out, as a session
                    // the library had no room for is.
                    socket.shutdown();
                    self.dropped.set(self.dropped.get().saturating_add(1));
                    self.last_drop.set(match refused {
                        Refused::Link(e) => (e == LinkOpenError::Exhausted)
                            .then_some(<PolicyError<P> as ChannelError>::OUT_OF_MEMORY),
                        Refused::Channel(e) => Some(e),
                    });
                    return Taken::of(refused.link_open());
                }
            }
        }
        let Some(mut pending) = slot.take() else {
            return Taken::Nothing;
        };
        match pending.stream.open_turn() {
            Ok(Step::Done(())) => match pending.stream.learn_peer() {
                Ok(()) => {
                    *into = Some(pending.stream);
                    Taken::Link
                }
                // Done, but the peer is not who the policy needs.
                Err(e) => {
                    self.drop_pending(pending, Some(e));
                    Taken::Nothing
                }
            },
            // Waiting for the peer's records, or for the room it makes by reading.
            Ok(Step::Wait(want)) => {
                let waited = self.accept.now_ms().saturating_sub(pending.since_ms);
                if waited > self.accept.timeout_ms() {
                    self.drop_pending(pending, None);
                } else {
                    pending.want = want;
                    *slot = Some(pending);
                }
                Taken::Nothing
            }
            Err(e) => {
                self.drop_pending(pending, Some(tls_error(e)));
                Taken::Nothing
            }
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use core::net::Ipv4Addr;
    use wz_session_core::session_init_params::{TcpConnection, TcpMss};

    /// A dial knows its server by the host name its endpoint writes, at every address the name
    /// resolved to, and by the address it connects to when the endpoint writes an address or no
    /// endpoint is given.
    #[test]
    fn a_dial_names_its_server_by_its_endpoints_host_name_else_its_address() {
        let to = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447);
        let at = DialName::Address(to.ip());
        for (peer, named) in [
            (
                DialPeer::of("tls/router.example:7447"),
                DialName::Host("router.example"),
            ),
            (DialPeer::of("tls/127.0.0.1:7447"), at),
            (DialPeer::of("tls/[::1]:7447"), at),
            (DialPeer::NONE, at),
        ] {
            assert_eq!(DialName::of(to, peer), named, "{peer:?}");
        }
    }

    /// A clock source that stands at the microsecond it was made with.
    #[derive(Clone, Copy)]
    struct At(u64);

    impl ClockSource for At {
        fn now_us(&self) -> u64 {
            self.0
        }
    }

    /// A listener's deadline reads the clock its timer was given: an image's function as it
    /// answers, and a session's clock source in whole milliseconds of its microseconds, so a
    /// handshake is timed on the clock the session runs on and on no other.
    #[test]
    fn an_accept_timer_reads_the_clock_it_was_given() {
        fn seven() -> u64 {
            7
        }
        let budget = AcceptBudget {
            clock: seven,
            timeout_ms: 30,
        };
        assert_eq!(budget.now_ms(), 7);
        assert_eq!(AcceptTimer::timeout_ms(&budget), 30);

        let clocked = ClockedAccept {
            clock: At(2_500_999),
            timeout_ms: 40,
        };
        assert_eq!(
            clocked.now_ms(),
            2_500,
            "microseconds read as whole milliseconds"
        );
        assert_eq!(AcceptTimer::timeout_ms(&clocked), 40);
        let later = ClockedAccept {
            clock: At(2_541_000),
            ..clocked
        };
        assert_eq!(
            later.now_ms() - clocked.now_ms(),
            41,
            "the time waited is the session clock's"
        );
    }

    /// A channel's failure, the one it states.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Fault;

    impl ChannelError for Fault {
        const TRANSPORT: Self = Fault;
        const OUT_OF_MEMORY: Self = Fault;
        const UNREAD_CERTIFICATE: Self = Fault;

        fn link_open(self) -> LinkOpenError {
            LinkOpenError::Refused
        }
    }

    /// A channel whose records are the bytes themselves: a write sends them through the stream
    /// below as they are, and a read reads them so. Each step of its handshake answers `.0`.
    struct Passing(Step<()>);

    impl SealedChannel for Passing {
        type Error = Fault;

        fn handshake<T: Transport>(&self, _io: &T) -> Result<Step<()>, Fault> {
            Ok(self.0)
        }

        fn write<T: Transport>(&self, io: &T, bytes: &[u8]) -> Result<usize, Fault> {
            match io.send(bytes) {
                Io::Done(n) => Ok(n),
                Io::WouldBlock => Ok(0),
                Io::Failed => Err(Fault),
            }
        }

        fn read<T: Transport>(&self, io: &T, buf: &mut [u8]) -> Result<Step<usize>, Fault> {
            match io.recv(buf) {
                Io::Done(n) => Ok(Step::Done(n)),
                Io::WouldBlock => Ok(Step::Wait(Want::Read)),
                Io::Failed => Err(Fault),
            }
        }

        fn holds_unread(&self) -> bool {
            false
        }

        fn close_notify<T: Transport>(&self, _io: &T) {}

        fn peer_zid(&self) -> Result<Zid, Fault> {
            Err(Fault)
        }

        fn suite(&self) -> Option<&'static str> {
            None
        }
    }

    /// A stream below that answers each write and each read `.0` bytes past the buffer it was
    /// handed.
    struct OverlongBelow(usize);

    impl StreamSocket for OverlongBelow {
        type Error = Fault;
        type Carried = crate::erased_socket::Present;

        fn lost_cause_of(_: &Fault) -> wz_session_core::link::LostCause {
            wz_session_core::link::LostCause::OsError(0)
        }

        fn ends(&self) -> StreamEnds<'_> {
            StreamEnds::Ip {
                proto: LinkProto::Tcp,
                local: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 40_000),
                peer: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447),
            }
        }

        fn write(&self, bytes: &[u8]) -> Result<usize, Fault> {
            Ok(bytes.len().saturating_add(self.0))
        }

        fn wait_readable(&self, _timeout_ms: c_int) {}

        fn try_read_by(
            &self,
            _right: crate::read_right::ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<usize>, Fault> {
            Ok(Some(buf.len().saturating_add(self.0)))
        }

        fn shutdown(&self) {}
    }

    /// A policy that opens a [`Passing`] channel of its answer for every session.
    #[derive(Clone)]
    struct Opens(Step<()>);

    impl ChannelPolicy for Opens {
        type Channel = Passing;

        fn open(
            &self,
            _role: Role,
            _name: Option<DialName<'_>>,
        ) -> Result<Passing, Refused<Fault>> {
            Ok(Passing(self.0))
        }

        fn pinned(&self) -> bool {
            false
        }
    }

    /// A dial below the channel that keeps the row of the endpoint it was last asked to dial for,
    /// and refuses every dial.
    struct Below(Cell<Option<usize>>);

    impl StreamDial for Below {
        type Stream = OverlongBelow;
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Listener = crate::stream_link::NoListen<OverlongBelow>;

        fn dial(&self, _to: SocketAddr) -> Result<OverlongBelow, LinkOpenError> {
            Err(LinkOpenError::Exhausted)
        }

        fn dial_for(
            &self,
            to: SocketAddr,
            peer: DialPeer<'_>,
        ) -> Result<OverlongBelow, LinkOpenError> {
            self.0.set(peer.row());
            self.dial(to)
        }
    }

    /// The stream under a channel is dialled as an address of the endpoint the channel's dial is
    /// of, waited for or begun, so the dial below finds what that endpoint states of its own; the
    /// CONTROL is a dial of no endpoint. Turned red by the stream below dialled by its address
    /// alone.
    #[test]
    fn the_stream_under_a_channel_is_dialled_for_its_endpoint() {
        let to = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447);
        let dial = TlsDial::new(Below(Cell::new(Some(9))), Opens(Step::Done(())));
        assert_eq!(dial.dial(to).err(), Some(LinkOpenError::Exhausted));
        assert_eq!(dial.inner.0.get(), None, "CONTROL: a dial of no endpoint");
        assert_eq!(
            dial.dial_for(to, DialPeer::in_row("tls/127.0.0.1:7447", 5))
                .err(),
            Some(LinkOpenError::Exhausted)
        );
        assert_eq!(dial.inner.0.get(), Some(5));
    }

    /// The failure of a channel its memory had no room for.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct NoRoom;

    impl ChannelError for NoRoom {
        const TRANSPORT: Self = NoRoom;
        const OUT_OF_MEMORY: Self = NoRoom;
        const UNREAD_CERTIFICATE: Self = NoRoom;

        fn link_open(self) -> LinkOpenError {
            LinkOpenError::Exhausted
        }
    }

    /// A channel whose handshake answers what is left of `.0`, a turn at a time, and its last for
    /// good.
    #[derive(Clone)]
    struct Turns(Cell<&'static [Result<Step<()>, NoRoom>]>);

    impl SealedChannel for Turns {
        type Error = NoRoom;

        fn handshake<T: Transport>(&self, _io: &T) -> Result<Step<()>, NoRoom> {
            let (turn, left) = self.0.get().split_first().expect("a turn");
            if !left.is_empty() {
                self.0.set(left);
            }
            *turn
        }

        fn write<T: Transport>(&self, _io: &T, _bytes: &[u8]) -> Result<usize, NoRoom> {
            Err(NoRoom)
        }

        fn read<T: Transport>(&self, _io: &T, _buf: &mut [u8]) -> Result<Step<usize>, NoRoom> {
            Err(NoRoom)
        }

        fn holds_unread(&self) -> bool {
            false
        }

        fn close_notify<T: Transport>(&self, _io: &T) {}

        fn peer_zid(&self) -> Result<Zid, NoRoom> {
            Err(NoRoom)
        }

        fn suite(&self) -> Option<&'static str> {
            None
        }
    }

    impl ChannelPolicy for Turns {
        type Channel = Turns;

        fn open(&self, _role: Role, _name: Option<DialName<'_>>) -> Result<Turns, Refused<NoRoom>> {
            Ok(self.clone())
        }

        fn pinned(&self) -> bool {
            false
        }
    }

    /// The waits a [`Waited`] stream was asked, in milliseconds: those for its peer's bytes and
    /// those for room.
    #[derive(Clone, Default)]
    struct Asked(std::rc::Rc<Cell<(u32, u32)>>);

    /// A connected stream below that counts the waits made on it, and the dial that meets it at
    /// every address.
    struct Waited(Asked);

    impl StreamSocket for Waited {
        type Error = Fault;
        type Carried = crate::erased_socket::Present;

        fn lost_cause_of(_: &Fault) -> wz_session_core::link::LostCause {
            wz_session_core::link::LostCause::OsError(0)
        }

        fn ends(&self) -> StreamEnds<'_> {
            StreamEnds::Ip {
                proto: LinkProto::Tcp,
                local: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 40_000),
                peer: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447),
            }
        }

        fn write(&self, bytes: &[u8]) -> Result<usize, Fault> {
            Ok(bytes.len())
        }

        fn wait_readable(&self, timeout_ms: c_int) {
            let (reads, rooms) = self.0 .0.get();
            let waited = u32::try_from(timeout_ms).expect("a bound");
            self.0 .0.set((reads + waited, rooms));
        }

        fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
            let (reads, rooms) = self.0 .0.get();
            let waited = u32::try_from(timeout_us / 1_000).expect("a bound");
            self.0 .0.set((reads, rooms + waited));
            (true, timeout_us)
        }

        fn try_read_by(
            &self,
            _right: crate::read_right::ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<usize>, Fault> {
            Ok(None)
        }

        fn shutdown(&self) {}

        crate::with_heap_link_seams! {
            fn opening_wait(&self) -> Option<crate::session_drive::LinkWait> {
                Some(crate::session_drive::LinkWait::room(
                    crate::session_drive::WaitOn::Socket(7),
                ))
            }

            const NAMES_OPENING: bool = true;
        }
    }

    impl StreamDial for Asked {
        type Stream = Waited;
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Listener = crate::stream_link::NoListen<Waited>;

        fn dial(&self, _to: SocketAddr) -> Result<Waited, LinkOpenError> {
            Ok(Waited(self.clone()))
        }
    }

    const WAITS_READ: Result<Step<()>, NoRoom> = Ok(Step::Wait(Want::Read));
    const WAITS_ROOM: Result<Step<()>, NoRoom> = Ok(Step::Wait(Want::Write));

    /// A channel whose handshake fails refuses its dial for its own reason, whether the dial is
    /// waited for in the call or asked, each wait of a waited one for what the handshake's last
    /// turn wants; one whose peer answers nothing is refused once the budget's waits are spent.
    /// Turned red by a `TlsStream::open_refused` left at the provided refusal, by a
    /// `TlsStream::wait_opening` that waits for room where the handshake wants records, or by a
    /// wait past the budget.
    #[test]
    fn a_dial_keeps_its_channels_reason_and_waits_for_what_it_wants() {
        let to = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447);
        let budget = HandshakeBudget {
            wait_ms: 100,
            waits: 3,
        };
        let fails = Turns(Cell::new(&[WAITS_READ, WAITS_ROOM, Err(NoRoom)]));
        let asked = Asked::default();
        let dial = TlsDial::new(asked.clone(), fails).with_budget(budget);
        // Each end told by its kind, in a build that keeps one (`call-cause`).
        let no_room = LinkOpenError::Exhausted.told_by(|| LinkCause::UNSTATED);
        let unanswered =
            LinkOpenError::Refused.told_by(|| LinkCause::new(LinkCauseKind::Timeout, 0));
        assert_eq!(dial.dial(to).err(), Some(no_room));
        assert_eq!(asked.0.get(), (100, 100), "a wait for each want");

        let mut begun = dial.dial_started(to).expect("the dial begins");
        assert_eq!(asked.0.get(), (100, 100), "a dial begun waits for nothing");
        assert_eq!(begun.connected(), Ok(false));
        assert_eq!(begun.connected(), Ok(false));
        let why = begun.connected().expect_err("the handshake failed");
        assert_eq!(TlsStream::<Waited, Turns>::open_refused(why), no_room);

        let quiet = Asked::default();
        let dial = TlsDial::new(quiet.clone(), Turns(Cell::new(&[WAITS_READ]))).with_budget(budget);
        assert_eq!(dial.dial(to).err(), Some(unanswered));
        assert_eq!(quiet.0.get(), (300, 0), "the budget's waits and no more");
    }

    /// A channel being opened names the wait its opening ends by: the stream's below while that
    /// connects, then its peer's records or room, as the handshake's last turn wants. Turned red
    /// by a handshake that waits for room its stream has, whose every wait ends at once.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn an_opening_channel_names_the_wait_its_handshake_wants() {
        use crate::session_drive::{LinkWait, WaitOn};

        let to = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447);
        let turns = Turns(Cell::new(&[WAITS_READ, WAITS_ROOM]));
        let mut begun = TlsDial::new(Asked::default(), turns)
            .dial_started(to)
            .expect("the dial begins");
        assert_eq!(
            begun.opening_wait(),
            Some(LinkWait::room(WaitOn::Socket(7)))
        );
        assert_eq!(begun.connected(), Ok(false));
        assert_eq!(
            begun.opening_wait(),
            Some(LinkWait::input(WaitOn::Socket(7)))
        );
        assert_eq!(begun.connected(), Ok(false));
        assert_eq!(
            begun.opening_wait(),
            Some(LinkWait::room(WaitOn::Socket(7)))
        );
    }

    /// A length the stream below answers past the buffer a channel handed it is the stream's
    /// failure (`TlsStreamError::Overlong`), and not a count the channel is told: a write that
    /// says it took more than it was handed, and a read that says it filled more. CONTROL: the
    /// same buffers, answered whole, move as they are. Turned red by a `Below` that hands the
    /// channel the length it was answered, or one that states the channel's own error for it.
    #[test]
    fn a_length_past_the_buffer_is_refused_by_name() {
        fn stream(past: usize) -> TlsStream<OverlongBelow, Passing> {
            TlsStream::over(
                OverlongBelow(past),
                Passing(Step::Done(())),
                false,
                Opening::Open,
            )
        }
        let mut buf = [0u8; 8];
        assert_eq!(stream(1).write(b"sealed"), Err(TlsStreamError::Overlong));
        assert_eq!(stream(1).try_read(&mut buf), Err(TlsStreamError::Overlong));
        // The link that ends for it is told so, in a build that tells why (`call-cause`).
        use wz_session_core::link::{LinkCauseKind, LostCause};
        assert_eq!(
            TlsStream::<OverlongBelow, Passing>::lost_cause_of(&TlsStreamError::Overlong),
            LostCause::found(LinkCauseKind::Overread, LostCause::OsError(0))
        );
        assert_eq!(
            stream(0).write(b"sealed"),
            Ok(6),
            "CONTROL: a whole buffer the stream below took"
        );
        assert_eq!(
            stream(0).try_read(&mut buf),
            Ok(Some(8)),
            "CONTROL: a whole buffer the stream below read"
        );
    }

    /// A wall clock that stands half a second past the tenth second of the epoch.
    #[cfg(feature = "link-expiry")]
    fn half_past_ten() -> Option<(u64, u32)> {
        Some((10, 500_000_000))
    }

    /// [`half_past_ten`] as a dial is told of it.
    #[cfg(feature = "link-expiry")]
    const WALL: Option<WallClock> = Some(half_past_ten);

    /// A channel whose handshake is done at its first step with nothing to send, which answers
    /// its peer's chain expiring as `expiry` says and counts how often it was asked.
    #[cfg(feature = "link-expiry")]
    struct Dated {
        expiry: Result<Option<u64>, Fault>,
        asked: Cell<u32>,
    }

    #[cfg(feature = "link-expiry")]
    impl SealedChannel for Dated {
        type Error = Fault;
        fn handshake<T: Transport>(&self, _io: &T) -> Result<Step<()>, Fault> {
            Ok(Step::Done(()))
        }

        fn write<T: Transport>(&self, _io: &T, _bytes: &[u8]) -> Result<usize, Fault> {
            Ok(0)
        }

        fn read<T: Transport>(&self, _io: &T, _buf: &mut [u8]) -> Result<Step<usize>, Fault> {
            Ok(Step::Wait(Want::Read))
        }

        fn holds_unread(&self) -> bool {
            false
        }

        fn close_notify<T: Transport>(&self, _io: &T) {}

        fn peer_zid(&self) -> Result<Zid, Fault> {
            Err(Fault)
        }

        fn peer_chain_expiry(&self) -> Result<Option<u64>, Fault> {
            self.asked.set(self.asked.get() + 1);
            self.expiry
        }

        fn suite(&self) -> Option<&'static str> {
            None
        }
    }

    /// A connected stream below that takes every write and has nothing to read, and notes that
    /// it was shut.
    #[derive(Default)]
    struct Quiet {
        shut: Cell<bool>,
    }

    impl StreamSocket for Quiet {
        type Error = Fault;
        type Carried = crate::erased_socket::Present;

        fn lost_cause_of(_: &Fault) -> wz_session_core::link::LostCause {
            wz_session_core::link::LostCause::OsError(0)
        }

        fn ends(&self) -> StreamEnds<'_> {
            StreamEnds::Ip {
                proto: LinkProto::Tcp,
                local: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 40_000),
                peer: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447),
            }
        }

        fn write(&self, bytes: &[u8]) -> Result<usize, Fault> {
            Ok(bytes.len())
        }

        fn wait_readable(&self, _timeout_ms: c_int) {}

        fn try_read_by(
            &self,
            _right: crate::read_right::ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<usize>, Fault> {
            Ok(None)
        }

        fn shutdown(&self) {
            self.shut.set(true);
        }
    }

    /// A policy that opens a [`Dated`] channel of its expiry for every session.
    #[cfg(feature = "link-expiry")]
    #[derive(Clone)]
    struct Dates(Result<Option<u64>, Fault>);

    #[cfg(feature = "link-expiry")]
    impl ChannelPolicy for Dates {
        type Channel = Dated;

        fn open(&self, _role: Role, _name: Option<DialName<'_>>) -> Result<Dated, Refused<Fault>> {
            Ok(Dated {
                expiry: self.0,
                asked: Cell::new(0),
            })
        }

        fn pinned(&self) -> bool {
            false
        }
    }

    /// A dial below the channel that meets a [`Quiet`] stream at every address.
    struct Meets;

    impl StreamDial for Meets {
        type Stream = Quiet;
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Listener = crate::stream_link::NoListen<Quiet>;

        fn dial(&self, _to: SocketAddr) -> Result<Quiet, LinkOpenError> {
            Ok(Quiet::default())
        }
    }

    /// A listener below the channel with a [`Quiet`] connection waiting at every accept.
    struct Taking;

    impl StreamListen for Taking {
        type Stream = Quiet;

        fn local(&self) -> SocketAddr {
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447)
        }

        fn accept(&self, into: &mut Option<Quiet>) -> Taken {
            *into = Some(Quiet::default());
            Taken::Link
        }
    }

    /// A listener's bound of 300 ms on the clock the test moves.
    #[derive(Clone, Copy)]
    struct Moved<'a>(&'a Cell<u64>);

    impl AcceptTimer for Moved<'_> {
        fn now_ms(&self) -> u64 {
            self.0.get()
        }

        fn timeout_ms(&self) -> u64 {
            300
        }
    }

    /// A connection whose peer never says what the handshake waits for is kept for the listener's
    /// bound and dropped past it, counted with no error of the channel's, and the one behind it is
    /// timed from its own start. CONTROL: a connection whose handshake is done is handed on under
    /// the same bound. Turned red by an accept that keeps the connection for good, one that drops
    /// it at the bound itself, or one that times the next by the first.
    #[test]
    fn a_connection_whose_handshake_goes_nowhere_is_dropped_past_the_listeners_bound() {
        let now = Cell::new(1_000);
        let listener = |step| {
            TlsDial::new(Meets, Opens(step))
                .with_accept(Moved(&now))
                .listener(Taking)
                .expect("a dial given a bound listens")
        };
        assert!(
            listener(Step::Done(()))
                .accepted()
                .expect("CONTROL: the accept")
                .is_some(),
            "CONTROL: a handshake that is done"
        );

        let silent = listener(Step::Wait(Want::Read));
        for (at, dropped) in [
            (1_000, 0),
            (1_300, 0),
            (1_301, 1),
            (1_301, 1),
            (1_601, 1),
            (1_602, 2),
        ] {
            now.set(at);
            let taken = silent.accepted().expect("a silent peer is no failure");
            assert!(taken.is_none(), "no stream of a silent peer at {at} ms");
            assert_eq!(silent.dropped(), dropped, "at {at} ms");
        }
        assert_eq!(
            silent.last_drop(),
            None,
            "a stall is no error of the channel's"
        );
    }

    /// A begun dial of a channel whose peer's chain expires as `expiry` says, told to close at
    /// its peer's expiry on `wall`.
    #[cfg(feature = "link-expiry")]
    fn begun(
        expiry: Result<Option<u64>, Fault>,
        wall: Option<WallClock>,
    ) -> TlsStream<Quiet, Dated> {
        TlsDial::new(Meets, Dates(expiry))
            .closing_at_expiry(wall)
            .dial_started(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447))
            .expect("the dial below meets a stream")
    }

    /// A stream told to close at its peer's expiry reads the chain's date once, when its
    /// handshake is done, and answers what is left of it on the clock it was told: none before
    /// the handshake, 0 at the instant itself and after, none for a peer that presented no
    /// chain, and a chain whose date cannot be read refuses the stream, which is shut. CONTROL:
    /// a stream not told asks its channel nothing, whatever the channel would answer, and
    /// answers no date. Turned red by a `learn_peer` that reads the date untold or does not
    /// read it told, by one that opens a stream whose date it could not read, and by an
    /// `expiry_left_ms` left at the provided `None`.
    #[cfg(feature = "link-expiry")]
    #[test]
    fn a_stream_told_to_close_at_its_peers_expiry_answers_what_is_left_of_the_chain() {
        let mut untold = begun(Err(Fault), None);
        assert_eq!(untold.connected(), Ok(true), "CONTROL: the stream opens");
        assert_eq!(untold.channel.asked.get(), 0, "CONTROL: and asks no date");
        assert_eq!(untold.expiry_left_ms(), None, "CONTROL: and answers none");

        let mut told = begun(Ok(Some(12)), WALL);
        assert_eq!(told.expiry_left_ms(), None, "no date before the handshake");
        assert_eq!(told.connected(), Ok(true));
        assert_eq!(told.expiry_left_ms(), Some(1_500));
        assert_eq!(told.connected(), Ok(true));
        assert_eq!(told.channel.asked.get(), 1, "the date is read once");

        let mut at_it = begun(Ok(Some(10)), WALL);
        assert_eq!(at_it.connected(), Ok(true));
        assert_eq!(at_it.expiry_left_ms(), Some(0), "past its last second");

        let mut bare = begun(Ok(None), WALL);
        assert_eq!(bare.connected(), Ok(true));
        assert_eq!(bare.channel.asked.get(), 1);
        assert_eq!(bare.expiry_left_ms(), None, "a peer with no chain");

        let mut unread = begun(Err(Fault), WALL);
        assert_eq!(unread.connected(), Err(TlsStreamError::Tls(Fault)));
        assert!(unread.below().shut.get(), "the refused stream is shut");
        assert_eq!(unread.expiry_left_ms(), None);
    }

    /// What a dial is told of closing at expiry reaches the streams its waited dial makes and
    /// those its listener accepts, through the timer it is given after: each answers what is left
    /// of its peer's chain, and a chain whose date cannot be read refuses the dial and drops the
    /// accepted connection, counted with the channel's error. CONTROL: the same dial not told,
    /// whose streams answer no date. Turned red by a `dial_for`, a `with_accept`, a `listener`
    /// or an `accept` that leaves the clock behind.
    #[cfg(feature = "link-expiry")]
    #[test]
    fn a_dial_told_to_close_at_expiry_tells_its_waited_streams_and_its_listeners() {
        fn seven() -> u64 {
            7
        }
        let to = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447);
        let accept = AcceptBudget {
            clock: seven,
            timeout_ms: 30,
        };

        let untold = TlsDial::new(Meets, Dates(Ok(Some(12)))).with_accept(accept);
        let dialled = untold.dial(to).expect("CONTROL: the dial opens");
        assert_eq!(dialled.expiry_left_ms(), None, "CONTROL: a dial not told");
        let listener = untold.listener(Taking).expect("CONTROL: a listener");
        let taken = listener
            .accepted()
            .expect("CONTROL: the accept")
            .expect("CONTROL: a stream");
        assert_eq!(taken.expiry_left_ms(), None, "CONTROL: a listener not told");

        let told = TlsDial::new(Meets, Dates(Ok(Some(12))))
            .closing_at_expiry(WALL)
            .with_accept(accept);
        let dialled = told.dial(to).expect("the dial opens");
        assert_eq!(dialled.expiry_left_ms(), Some(1_500));
        let listener = told.listener(Taking).expect("a listener");
        let taken = listener.accepted().expect("the accept").expect("a stream");
        assert_eq!(taken.expiry_left_ms(), Some(1_500));

        let unread = TlsDial::new(Meets, Dates(Err(Fault)))
            .closing_at_expiry(WALL)
            .with_accept(accept);
        // Told by its kind, in a build that keeps one (`call-cause`).
        let refused = LinkOpenError::Refused.told_by(|| LinkCause::new(LinkCauseKind::Secure, 0));
        assert_eq!(unread.dial(to).err(), Some(refused));
        let listener = unread.listener(Taking).expect("a listener");
        assert!(
            listener
                .accepted()
                .expect("a dropped connection is not the listener's failure")
                .is_none(),
            "a connection whose expiry cannot be read is not handed on"
        );
        assert_eq!(listener.dropped(), 1);
        assert_eq!(listener.last_drop(), Some(Fault));
    }

    /// The DER of a certificate whose subject's one attribute is the common name `peer`, its other
    /// fields stand-ins of the right shape (RFC 5280, section 4.1).
    const NAMED_PEER: [u8; 61] = [
        0x30, 0x3b, 0x30, 0x2f, 0x02, 0x01, 0x01, 0x30, 0x05, 0x06, 0x03, 0x2a, 0x86, 0x48, 0x30,
        0x00, 0x30, 0x04, 0x17, 0x00, 0x17, 0x00, 0x30, 0x0f, 0x31, 0x0d, 0x30, 0x0b, 0x06, 0x03,
        0x55, 0x04, 0x03, 0x0c, 0x04, 0x70, 0x65, 0x65, 0x72, 0x30, 0x0a, 0x30, 0x05, 0x06, 0x03,
        0x2a, 0x86, 0x48, 0x03, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2a, 0x86, 0x48, 0x03, 0x01,
        0x00,
    ];

    /// [`NAMED_PEER`] with a subject of no attribute.
    const UNNAMED_PEER: [u8; 46] = [
        0x30, 0x2c, 0x30, 0x20, 0x02, 0x01, 0x01, 0x30, 0x05, 0x06, 0x03, 0x2a, 0x86, 0x48, 0x30,
        0x00, 0x30, 0x04, 0x17, 0x00, 0x17, 0x00, 0x30, 0x00, 0x30, 0x0a, 0x30, 0x05, 0x06, 0x03,
        0x2a, 0x86, 0x48, 0x03, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2a, 0x86, 0x48, 0x03, 0x01,
        0x00,
    ];

    /// A channel whose handshake is done at its first step, whose peer presented `.0` as its end
    /// certificate, if anything.
    struct Certified(Option<&'static [u8]>);

    impl SealedChannel for Certified {
        type Error = Fault;
        fn handshake<T: Transport>(&self, _io: &T) -> Result<Step<()>, Fault> {
            Ok(Step::Done(()))
        }

        fn write<T: Transport>(&self, _io: &T, _bytes: &[u8]) -> Result<usize, Fault> {
            Ok(0)
        }

        fn read<T: Transport>(&self, _io: &T, _buf: &mut [u8]) -> Result<Step<usize>, Fault> {
            Ok(Step::Wait(Want::Read))
        }

        fn holds_unread(&self) -> bool {
            false
        }

        fn close_notify<T: Transport>(&self, _io: &T) {}

        fn peer_zid(&self) -> Result<Zid, Fault> {
            Err(Fault)
        }

        fn lend_peer_end(&self, read: &mut dyn FnMut(&[u8])) {
            if let Some(der) = self.0 {
                read(der);
            }
        }

        fn suite(&self) -> Option<&'static str> {
            None
        }
    }

    /// A connected stream below that takes every write and has nothing to read.
    struct Connected;

    impl StreamSocket for Connected {
        type Error = Fault;
        type Carried = crate::erased_socket::Present;

        fn lost_cause_of(_: &Fault) -> wz_session_core::link::LostCause {
            wz_session_core::link::LostCause::OsError(0)
        }

        fn ends(&self) -> StreamEnds<'_> {
            StreamEnds::Ip {
                proto: LinkProto::Tcp,
                local: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 40_000),
                peer: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447),
            }
        }

        fn write(&self, bytes: &[u8]) -> Result<usize, Fault> {
            Ok(bytes.len())
        }

        fn wait_readable(&self, _timeout_ms: c_int) {}

        fn try_read_by(
            &self,
            _right: crate::read_right::ReadRight<'_>,
            _buf: &mut [u8],
        ) -> Result<Option<usize>, Fault> {
            Ok(None)
        }

        fn shutdown(&self) {}

        fn holds_sent(&self) -> bool {
            false
        }

        fn tcp_connection(&self) -> Option<TcpConnection> {
            Some(TcpConnection {
                v6: false,
                mss: TcpMss::Read(32_768),
            })
        }
    }

    /// A secure channel over a TCP connection answers its connection's, which the session of its
    /// link bounds its batch by, as upstream's TLS link reads the MSS of its TCP socket. Turned red
    /// by a stream left at the provided answer.
    #[test]
    fn a_secure_channel_answers_the_tcp_connection_under_it() {
        let stream = TlsStream::handshaking(Connected, Certified(None), false);
        assert!(
            Connected.tcp_connection().is_some(),
            "CONTROL: the connection under it answers"
        );
        assert_eq!(stream.tcp_connection(), Connected.tcp_connection());
    }

    /// What the stack holds of a secure channel's is what it holds of the connection under it, so its
    /// close waits for a silent peer no longer than a plain one's. Turned red by a stream left at the
    /// provided answer.
    #[test]
    fn a_secure_channel_holds_what_the_connection_under_it_holds() {
        let stream = TlsStream::handshaking(Connected, Certified(None), false);
        assert!(!Connected.holds_sent(), "CONTROL: nothing is held under it");
        assert!(!stream.holds_sent());
    }

    /// How many names a stream lends for its peer, and how many of them are `expected`.
    fn names_of(stream: &TlsStream<Connected, Certified>, expected: &str) -> (u32, u32) {
        let (mut lent, mut matching) = (0, 0);
        stream.peer_common_name(&mut |name| {
            lent += 1;
            if name == expected {
                matching += 1;
            }
        });
        (lent, matching)
    }

    /// A stream names its peer by the common name of the end certificate its channel lends, once
    /// its handshake is done and not before; a peer that presented no certificate, or one whose
    /// subject names none, is named by nothing. Turned red by a `peer_common_name` left at the
    /// provided form, one that names the peer before the handshake made it known, or one that
    /// reads the certificate as other than `end_common_name` does.
    #[test]
    fn a_stream_names_its_peer_by_its_end_certificate_once_the_handshake_is_done() {
        let mut named = TlsStream::handshaking(Connected, Certified(Some(&NAMED_PEER)), false);
        assert_eq!(
            names_of(&named, "peer"),
            (0, 0),
            "no name before the handshake"
        );
        assert_eq!(named.connected(), Ok(true));
        assert_eq!(names_of(&named, "peer"), (1, 1));

        let mut bare = TlsStream::handshaking(Connected, Certified(None), false);
        assert_eq!(bare.connected(), Ok(true));
        assert_eq!(
            names_of(&bare, "peer"),
            (0, 0),
            "a peer with no certificate"
        );

        let mut nameless = TlsStream::handshaking(Connected, Certified(Some(&UNNAMED_PEER)), false);
        assert_eq!(nameless.connected(), Ok(true));
        assert_eq!(
            names_of(&nameless, "peer"),
            (0, 0),
            "a certificate that names none"
        );
    }

    /// A stream whose link names its peer by its certificate is refused at its handshake's end,
    /// before a link is made of it, when the certificate its peer presented is no certificate the
    /// reading takes (a `Certificate` with an empty `tbsCertificate`), and names nothing; one
    /// that reads opens (CONTROL), and so does one whose peer presented none. Turned red by an
    /// opening that does not read the certificate (`TlsStream::learn_peer`), or one that refuses
    /// a peer that presented none.
    #[cfg(all(
        feature = "peer-cert-names",
        feature = "secure-stream",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_stream_whose_peers_certificate_does_not_read_is_refused_at_its_handshakes_end() {
        const UNREAD_PEER: [u8; 4] = [0x30, 0x02, 0x30, 0x00];
        let mut read = TlsStream::handshaking(Connected, Certified(Some(&NAMED_PEER)), false);
        assert_eq!(
            read.connected(),
            Ok(true),
            "CONTROL: a certificate that reads"
        );
        let mut bare = TlsStream::handshaking(Connected, Certified(None), false);
        assert_eq!(bare.connected(), Ok(true), "a peer that presented none");

        let mut unread = TlsStream::handshaking(Connected, Certified(Some(&UNREAD_PEER)), false);
        assert_eq!(unread.connected(), Err(TlsStreamError::Tls(Fault)));
        assert_eq!(
            names_of(&unread, "peer"),
            (0, 0),
            "a refused stream names nothing"
        );
    }

    /// A DER element of `tag` holding `content`, its length in the short or a two-byte long form.
    #[cfg(all(
        feature = "peer-cert-names",
        feature = "secure-stream",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    fn der(tag: u8, content: &[u8]) -> alloc::vec::Vec<u8> {
        let mut out = alloc::vec![tag];
        match u8::try_from(content.len()) {
            Ok(len) if len < 0x80 => out.push(len),
            _ => {
                let len = u16::try_from(content.len()).expect("a test's element is short");
                out.push(0x82);
                out.extend_from_slice(&len.to_be_bytes());
            }
        }
        out.extend_from_slice(content);
        out
    }

    /// [`NAMED_PEER`] named `name`, kept for the test's run.
    #[cfg(all(
        feature = "peer-cert-names",
        feature = "secure-stream",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    fn certificate_named(name: &str) -> &'static [u8] {
        const ALGORITHM: [u8; 7] = [0x30, 0x05, 0x06, 0x03, 0x2a, 0x86, 0x48];
        let attribute = der(
            0x30,
            &[
                &[0x06, 0x03, 0x55, 0x04, 0x03][..],
                &der(0x0c, name.as_bytes()),
            ]
            .concat(),
        );
        let subject = der(0x30, &der(0x31, &attribute));
        let tbs = [
            &[0x02, 0x01, 0x01][..],
            &ALGORITHM,
            &[0x30, 0x00, 0x30, 0x04, 0x17, 0x00, 0x17, 0x00],
            &subject,
            &[0x30, 0x0a],
            &ALGORITHM,
            &[0x03, 0x01, 0x00],
        ]
        .concat();
        let whole = der(
            0x30,
            &[&der(0x30, &tbs)[..], &ALGORITHM, &[0x03, 0x01, 0x00]].concat(),
        );
        alloc::boxed::Box::leak(whole.into_boxed_slice())
    }

    /// A stream whose link names its peer by its certificate is refused at its handshake's end
    /// when its peer's common name is longer than a link keeps
    /// (`caps::LINK_COMMON_NAME_BYTES`), and one of that length opens and names its peer whole
    /// (CONTROL). Turned red by an opening that reads the name as `end_common_name` does rather
    /// than `link_common_name`, or by a bound read one byte off.
    #[cfg(all(
        feature = "peer-cert-names",
        feature = "secure-stream",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_stream_whose_peers_common_name_is_past_the_bound_is_refused_at_its_handshakes_end() {
        let bound = wz_session_core::caps::LINK_COMMON_NAME_BYTES;
        assert_eq!(
            certificate_named("peer"),
            &NAMED_PEER[..],
            "the fixture's shape"
        );
        let at_bound = "n".repeat(bound);
        let mut kept = TlsStream::handshaking(
            Connected,
            Certified(Some(certificate_named(&at_bound))),
            false,
        );
        assert_eq!(kept.connected(), Ok(true), "CONTROL: a name at the bound");
        assert_eq!(names_of(&kept, &at_bound), (1, 1));

        let past = "n".repeat(bound + 1);
        let mut long =
            TlsStream::handshaking(Connected, Certified(Some(certificate_named(&past))), false);
        assert_eq!(long.connected(), Err(TlsStreamError::Tls(Fault)));
        assert_eq!(
            names_of(&long, &past),
            (0, 0),
            "a refused stream names nothing"
        );
    }
}
