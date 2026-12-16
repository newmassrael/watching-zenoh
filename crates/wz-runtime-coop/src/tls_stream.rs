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
//! What a library does is behind two traits: [`SealedChannel`], one session and the ciphertext it
//! holds on each side, and [`ChannelPolicy`], what makes one for a dial or an accept and says who
//! the peer is. The stream below is never reached from inside a channel call: a call is a
//! computation over memory that answers want-write on full ciphertext and want-read on none and
//! cannot wait. The stream's own calls (the write the link hands a frame to, the read its receive
//! makes, the handshake's turns) move bytes between the channel and the stream below without
//! waiting, outside every channel call, and the waits between them are the stream below's. So a
//! channel's lock guards memory alone and is never held across a call on the stream below: two
//! peers whose streams fill each other at once each go on reading what the other sent, and neither
//! holds the session the other's progress needs.

use core::cell::{Cell, RefCell};
use core::ffi::c_int;
use core::fmt::Debug;
use core::net::{IpAddr, SocketAddr};

use wz_session_core::credential_identity::CREDENTIAL_ZID_BYTES;
use wz_session_core::transport_refusal::LinkOpenError;

use crate::atomic::{AtomicBool, Ordering};
use crate::session_drive::LinkProto;
#[cfg(feature = "link-expiry")]
use crate::stream_link::{ms_until_unix, WallClock};
use crate::stream_link::{DialPeer, StreamDial, StreamEnds, StreamListen, StreamSocket};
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
}

/// One session of a secure channel and the ciphertext it holds on each side: what it sealed for
/// the stream below and what the stream below delivered that it has not opened. Every call is a
/// computation over that memory: none reaches the stream below. The calls take `&self` because a
/// link's read and a send on it reach the channel from two threads at once; an implementation
/// keeps two calls from overlapping, and a build of one thread may refuse a call made inside
/// another.
pub trait SealedChannel {
    /// Why a call failed.
    type Error: ChannelError;

    /// The most bytes one move between the channel's ciphertext and the stream below carries,
    /// through the caller's stack, so that no lock is held while the stream below is called;
    /// [`PUMP_BYTES_MAX`] at most.
    const PUMP_BYTES: usize;

    /// Advance the handshake: done once the session is open and its last flight is sealed.
    fn handshake(&self) -> Result<Step<()>, Self::Error>;

    /// Seal the next record of `bytes`, of which `taken` have reached the stream below, behind
    /// the outbound ciphertext, which the caller has just found empty: what the last call sealed
    /// is on the stream below then, and is counted into `taken`. `false` once every byte of
    /// `bytes` is taken.
    fn seal(&self, bytes: &[u8], taken: &mut usize) -> Result<bool, Self::Error>;

    /// Open application data into `buf`: how many bytes, 0 when the peer ended the session.
    fn open(&self, buf: &mut [u8]) -> Result<Step<usize>, Self::Error>;

    /// Whether the channel holds bytes a read can use without the stream below: opened data not
    /// read, or ciphertext not opened.
    fn holds_unread(&self) -> bool;

    /// Seal the notice that the session ends; best effort.
    fn close_notify(&self);

    /// Copy the oldest sealed bytes into `into`, keeping them until [`Self::consume_out`] says
    /// how many the stream took: how many were copied, 0 when nothing is sealed.
    fn peek_out(&self, into: &mut [u8]) -> Result<usize, Self::Error>;

    /// The stream below took the oldest `n` sealed bytes.
    fn consume_out(&self, n: usize) -> Result<(), Self::Error>;

    /// How many bytes of the stream below the inbound ciphertext has room for: none once the
    /// stream ended.
    fn in_room(&self) -> Result<usize, Self::Error>;

    /// Put bytes the stream below delivered behind the inbound ciphertext: how many it had room
    /// for.
    fn push_in(&self, bytes: &[u8]) -> Result<usize, Self::Error>;

    /// The stream below ended: once its bytes are opened the session reads the end.
    fn end_in(&self) -> Result<(), Self::Error>;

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

/// The most bytes [`SealedChannel::PUMP_BYTES`] may name: the size of the chunk a move holds on
/// the stack.
pub const PUMP_BYTES_MAX: usize = 512;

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

    /// Whether the peer's key is its credential: then a handshake that names no key is no
    /// handshake, and the stream reports the key's zid as the peer's.
    fn pinned(&self) -> bool;

    /// Whether the policy has the memory to open any session: a listener is refused without it.
    fn can_open(&self) -> bool {
        true
    }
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
    /// Whether a call is moving the outbound ciphertext onto the stream below. One at a time, so
    /// that a byte is written once: the send half is the one mover once the stream is open, and a
    /// shutdown beside it leaves the move to it. Only ever tried, never waited for.
    flushing: AtomicBool,
    /// The zid of the key the peer's certificate carries: always there for a pinned stream, and
    /// for a chain stream whenever the peer presented a certificate (a server that asked for no
    /// client certificate has none to name).
    peer_zid: Option<Zid>,
    /// Whether that zid is the peer's credential (pinned), or only the key's name (chain).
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
    /// Connected; the handshake has not finished.
    Handshaking,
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
            flushing: AtomicBool::new(false),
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
        Self::over(socket, channel, pinned, Opening::Handshaking)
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

    /// Move what the outbound ciphertext holds onto the stream below, as far as it takes it
    /// without waiting: `true` once none is left. A move another call is making is left to it,
    /// and answered `false`, as a stream below with no room is.
    fn flush(&self) -> Result<bool, TlsStreamError<S::Error, C::Error>> {
        if self.flushing.swap(true, Ordering::Acquire) {
            return Ok(false);
        }
        let drained = self.drain();
        self.flushing.store(false, Ordering::Release);
        drained
    }

    /// [`Self::flush`], made by its one mover.
    ///
    /// Out of line, as [`Self::fill`] is: the chunk each moves through is then in a frame of its
    /// own, beneath which only the stream below is called, and not in the frame of the dial or the
    /// accept that turns the handshake, beneath which the session's deeper calls run.
    #[inline(never)]
    fn drain(&self) -> Result<bool, TlsStreamError<S::Error, C::Error>> {
        let mut buffer = [0u8; PUMP_BYTES_MAX];
        let chunk = buffer
            .get_mut(..C::PUMP_BYTES.min(PUMP_BYTES_MAX))
            .ok_or(TlsStreamError::Overlong)?;
        loop {
            let held = self.channel.peek_out(chunk).map_err(TlsStreamError::Tls)?;
            if held == 0 {
                return Ok(true);
            }
            let out = chunk.get(..held).ok_or(TlsStreamError::Overlong)?;
            let taken = self.socket.write(out).map_err(TlsStreamError::Transport)?;
            if taken == 0 {
                return Ok(false);
            }
            self.channel
                .consume_out(taken)
                .map_err(TlsStreamError::Tls)?;
        }
    }

    /// Bring what the stream below has queued into the inbound ciphertext, as far as it has room
    /// and without waiting: whether anything came (bytes, or the end of the stream, seen once).
    /// Reads are made one at a time (the link's receive is one), so the room found is still there
    /// when the bytes are put in it.
    #[inline(never)]
    fn fill(&self) -> Result<bool, TlsStreamError<S::Error, C::Error>> {
        let mut chunk = [0u8; PUMP_BYTES_MAX];
        let room = self.channel.in_room().map_err(TlsStreamError::Tls)?;
        let into = chunk
            .get_mut(..room.min(C::PUMP_BYTES.min(PUMP_BYTES_MAX)))
            .ok_or(TlsStreamError::Overlong)?;
        if into.is_empty() {
            return Ok(false);
        }
        match self
            .socket
            .try_read(into)
            .map_err(TlsStreamError::Transport)?
        {
            None => Ok(false),
            Some(0) => {
                self.channel.end_in().map_err(TlsStreamError::Tls)?;
                Ok(true)
            }
            Some(n) => {
                let came = into.get(..n).ok_or(TlsStreamError::Overlong)?;
                let kept = self.channel.push_in(came).map_err(TlsStreamError::Tls)?;
                debug_assert_eq!(kept, n, "a read beside the read took the room it was given");
                Ok(true)
            }
        }
    }

    /// One turn of the handshake, as far as it goes without waiting: the stream below is moved both
    /// ways between the session's steps. Done once the session is and its last flight has reached
    /// the stream below, which the peer waits for; otherwise what the turn waits for. A turn after
    /// the session is done only moves what is left of that flight.
    fn open_turn(&self) -> Result<Step<()>, TlsStreamError<S::Error, C::Error>> {
        loop {
            if !self.flush()? {
                return Ok(Step::Wait(Want::Write));
            }
            match self.channel.handshake().map_err(TlsStreamError::Tls)? {
                Step::Done(()) => {
                    return Ok(if self.flush()? {
                        Step::Done(())
                    } else {
                        Step::Wait(Want::Write)
                    });
                }
                // The outbound ciphertext is full: the next pass moves it on.
                Step::Wait(Want::Write) => {}
                // A turn that waits for the peer has sent what it owes first: a channel that
                // queued its flight and asks for the peer's (Mbed TLS's) left it in the outbound
                // ciphertext, which the peer waits for.
                Step::Wait(Want::Read) => {
                    if !self.fill()? {
                        return Ok(Step::Wait(if self.flush()? {
                            Want::Read
                        } else {
                            Want::Write
                        }));
                    }
                }
            }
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

    /// The stream under the channel tells its own number; the channel's failure has none.
    fn lost_cause_of(error: &Self::Error) -> wz_session_core::link::LostCause {
        match error {
            TlsStreamError::Transport(below) => S::lost_cause_of(below),
            TlsStreamError::Tls(_) | TlsStreamError::Overlong => {
                wz_session_core::link::LostCause::OsError(0)
            }
        }
    }

    // The channel takes what the stream below takes: over one that writes without waiting, a
    // record it has no room for waits in the outbound ciphertext and in the session, and the write
    // answers what reached the stream below before it.
    const WRITES_NOW: bool = S::WRITES_NOW;

    // The channel is let go of as the connection under it is.
    const CLOSE_WITH_UNREAD_RESETS: bool = S::CLOSE_WITH_UNREAD_RESETS;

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
    // below, so the link keeps what it owes, and asks for room, as over a plain connection. The
    // session is held to seal a record, never while the stream below is written.
    fn write(&self, bytes: &[u8]) -> Result<usize, Self::Error> {
        let mut taken = 0;
        loop {
            if !self.flush()? {
                return Ok(taken);
            }
            let more = self
                .channel
                .seal(bytes, &mut taken)
                .map_err(TlsStreamError::Tls)?;
            if !more {
                return Ok(taken);
            }
        }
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
                Ok(true) => self.opening = Opening::Handshaking,
                Err(e) => return Err(TlsStreamError::Transport(e)),
            }
        }
        if self.opening == Opening::Handshaking {
            if let Step::Wait(_) = self.open_turn()? {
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

    // The session opens what the inbound ciphertext holds; when that is no whole record the stream
    // below is read into it, without waiting, and the session asked again.
    fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, Self::Error> {
        loop {
            if let Step::Done(n) = self.channel.open(buf).map_err(TlsStreamError::Tls)? {
                return Ok(Some(n));
            }
            if !self.fill()? {
                return Ok(None);
            }
        }
    }

    // The notice is sealed as any record is and leaves as far as the stream below takes it now;
    // it is not waited for, and a move the send half is making is left to it.
    fn shutdown(&self) {
        self.channel.close_notify();
        let _ = self.flush();
        self.socket.shutdown();
    }

    fn peer_credential_zid(&self) -> Option<Zid> {
        // A pinned stream's key names the peer, so the session can report the peer's zid as
        // verified against it. A chain stream's peer is vouched for by an authority, and its zid
        // is whatever it states.
        self.peer_zid.filter(|_| self.pinned)
    }

    #[cfg(feature = "link-expiry")]
    fn expiry_left_ms(&self) -> Option<u64> {
        let wall = self.expiry_clock?;
        Some(ms_until_unix(self.expires_at_unix?, wall))
    }
}

/// How long a dial waits for the peer during the handshake: `waits` waits of `wait_ms` each, for
/// its records or for the room it makes by reading, after which the peer is taken as not
/// answering and the dial is refused.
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

    /// The policy the dial and the listener it makes open their sessions under.
    pub fn policy_mut(&mut self) -> &mut P {
        &mut self.policy
    }
}

impl<D, P: ChannelPolicy + Clone, A: AcceptTimer> TlsDial<D, P, A> {
    /// The listener over the one `inner` a platform opened, under this dial's policy. A dial with
    /// no [`AcceptTimer`] does not listen, nor one whose policy has no memory to open a session:
    /// [`LinkOpenError::Unsupported`].
    pub fn listener<L: StreamListen>(&self, inner: L) -> Result<TlsListener<L, P, A>, LinkOpenError>
    where
        L::Stream: 'static,
    {
        let accept = self.accept.clone().ok_or(LinkOpenError::Unsupported)?;
        if !self.policy.can_open() {
            return Err(LinkOpenError::Unsupported);
        }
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

impl<D: StreamDial, P: ChannelPolicy + Clone + 'static, A: AcceptTimer + 'static> TlsDial<D, P, A>
where
    D::Stream: 'static,
{
    /// The waiting dial of `to` as one address of `peer`, the stream under the channel made by
    /// `connect` of the dial this one wraps; the handshake over it is held to the
    /// [`HandshakeBudget`].
    fn dial_over(
        &self,
        to: SocketAddr,
        peer: DialPeer<'_>,
        connect: impl FnOnce(&D) -> Result<D::Stream, LinkOpenError>,
    ) -> Result<TlsStream<D::Stream, P::Channel>, LinkOpenError> {
        // The session first: a dial with no room for a stream, or a policy that cannot make a
        // session, never connects.
        let channel = self
            .policy
            .open(Role::Client, Some(DialName::of(to, peer)))
            .map_err(Refused::link_open)?;
        // The stream under the channel is a dial of the same endpoint, so the dial it wraps finds
        // what that endpoint states of its own.
        let stream = TlsStream::over(
            connect(&self.inner)?,
            channel,
            self.policy.pinned(),
            Opening::Handshaking,
        );
        #[cfg(feature = "link-expiry")]
        let stream = stream.closing_at(self.expiry_clock);
        let mut stream = stream;
        let wait_us = u64::try_from(self.budget.wait_ms)
            .unwrap_or(0)
            .saturating_mul(1_000);
        let mut idle = 0;
        loop {
            match stream.open_turn().map_err(|e| tls_error(e).link_open())? {
                Step::Done(()) => break,
                Step::Wait(want) => {
                    if idle >= self.budget.waits {
                        stream.socket.shutdown();
                        return Err(LinkOpenError::Refused);
                    }
                    idle = idle.saturating_add(1);
                    match want {
                        Want::Read => stream.socket.wait_readable(self.budget.wait_ms),
                        Want::Write => {
                            stream.socket.wait_writable(wait_us);
                        }
                    }
                }
            }
        }
        match stream.learn_peer() {
            Ok(()) => Ok(stream),
            Err(e) => {
                stream.socket.shutdown();
                Err(e.link_open())
            }
        }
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

    fn dial(&self, to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
        self.dial_for(to, DialPeer::NONE)
    }

    /// The server is named by the host name `peer` writes, at whichever of its addresses `to`
    /// is, or else by `to`'s address.
    fn dial_for(&self, to: SocketAddr, peer: DialPeer<'_>) -> Result<Self::Stream, LinkOpenError> {
        self.dial_over(to, peer, |inner| inner.dial_for(to, peer))
    }

    /// [`Self::dial_for`], the stream under the channel connected within `wait_ms` by the dial it
    /// wraps; the handshake after it is held to the [`HandshakeBudget`] as before.
    fn dial_within_for(
        &self,
        to: SocketAddr,
        peer: DialPeer<'_>,
        wait_ms: u64,
    ) -> Result<Self::Stream, LinkOpenError> {
        self.dial_over(to, peer, |inner| inner.dial_within_for(to, peer, wait_ms))
    }

    /// The session is made under the policy and the connection under it begun without waiting
    /// (the wrapped dial's `dial_started`); the stream is returned at once and completes its
    /// handshake as it is asked ([`StreamSocket::connected`]). The [`HandshakeBudget`] bounds
    /// the waiting [`Self::dial`] only: a begun dial is given up by whoever asks it.
    fn dial_started(&self, to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
        self.dial_started_for(to, DialPeer::NONE)
    }

    /// [`Self::dial_started`], naming the server as [`Self::dial_for`] does.
    fn dial_started_for(
        &self,
        to: SocketAddr,
        peer: DialPeer<'_>,
    ) -> Result<Self::Stream, LinkOpenError> {
        let channel = self
            .policy
            .open(Role::Client, Some(DialName::of(to, peer)))
            .map_err(Refused::link_open)?;
        let stream = TlsStream::over(
            self.inner.dial_started_for(to, peer)?,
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
        fn listen_for(&self, at: SocketAddr, endpoint: &str) -> Result<Self::Listener, LinkOpenError> {
            self.listen_counted_for(at, endpoint)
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
        self.listen_counted_for(at, "")
    }

    /// [`Self::listen_counted`] for `endpoint`, the port listened over handed it
    /// (`StreamDial::listen_for`).
    pub fn listen_counted_for(
        &self,
        at: SocketAddr,
        endpoint: &str,
    ) -> Result<CountedTlsListener<D::Listener, P, A>, LinkOpenError> {
        // Checked before the port is bound, so a dial that cannot accept does not take the port.
        if self.accept.is_none() {
            return Err(LinkOpenError::Unsupported);
        }
        let inner = self.inner.listen_for(at, endpoint)?;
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

    fn accept(&self) -> Result<Option<Self::Stream>, LinkOpenError> {
        let mut slot = self
            .pending
            .try_borrow_mut()
            .map_err(|_| LinkOpenError::Unsupported)?;
        if slot.is_none() {
            let Some(socket) = self.inner.accept()? else {
                return Ok(None);
            };
            match self.policy.open(Role::Server, None) {
                Ok(channel) => {
                    let stream = TlsStream::over(
                        socket,
                        channel,
                        self.policy.pinned(),
                        Opening::Handshaking,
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
                    return Err(refused.link_open());
                }
            }
        }
        let Some(mut pending) = slot.take() else {
            return Ok(None);
        };
        match pending.stream.open_turn() {
            Ok(Step::Done(())) => match pending.stream.learn_peer() {
                Ok(()) => Ok(Some(pending.stream)),
                // Done, but the peer is not who the policy needs.
                Err(e) => {
                    self.drop_pending(pending, Some(e));
                    Ok(None)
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
                Ok(None)
            }
            Err(e) => {
                self.drop_pending(pending, Some(tls_error(e)));
                Ok(None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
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

    /// A channel that holds sealed bytes enough to fill any buffer, and answers each buffer it
    /// fills `.0` bytes past its length.
    struct Overlong(usize);

    impl SealedChannel for Overlong {
        type Error = Fault;
        const PUMP_BYTES: usize = 64;

        fn handshake(&self) -> Result<Step<()>, Fault> {
            Ok(Step::Done(()))
        }

        fn seal(&self, _bytes: &[u8], _taken: &mut usize) -> Result<bool, Fault> {
            Ok(false)
        }

        fn open(&self, _buf: &mut [u8]) -> Result<Step<usize>, Fault> {
            Ok(Step::Done(0))
        }

        fn holds_unread(&self) -> bool {
            false
        }

        fn close_notify(&self) {}

        fn peek_out(&self, into: &mut [u8]) -> Result<usize, Fault> {
            Ok(into.len().saturating_add(self.0))
        }

        fn consume_out(&self, _n: usize) -> Result<(), Fault> {
            Ok(())
        }

        fn in_room(&self) -> Result<usize, Fault> {
            Ok(8)
        }

        fn push_in(&self, bytes: &[u8]) -> Result<usize, Fault> {
            Ok(bytes.len())
        }

        fn end_in(&self) -> Result<(), Fault> {
            Ok(())
        }

        fn peer_zid(&self) -> Result<Zid, Fault> {
            Err(Fault)
        }

        fn suite(&self) -> Option<&'static str> {
            None
        }
    }

    /// A stream below with no room to write, that answers each read `.0` bytes past the
    /// buffer it filled.
    struct OverlongBelow(usize);

    impl StreamSocket for OverlongBelow {
        type Error = Fault;
        type Carried = crate::erased_socket::Present;

        fn ends(&self) -> StreamEnds<'_> {
            StreamEnds::Ip {
                proto: LinkProto::Tcp,
                local: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 40_000),
                peer: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447),
            }
        }

        fn write(&self, _bytes: &[u8]) -> Result<usize, Fault> {
            Ok(0)
        }

        fn wait_readable(&self, _timeout_ms: c_int) {}

        fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, Fault> {
            Ok(Some(buf.len().saturating_add(self.0)))
        }

        fn shutdown(&self) {}
    }

    /// A policy that opens an [`Overlong`] channel for every session.
    #[derive(Clone)]
    struct Opens;

    impl ChannelPolicy for Opens {
        type Channel = Overlong;

        fn open(
            &self,
            _role: Role,
            _name: Option<DialName<'_>>,
        ) -> Result<Overlong, Refused<Fault>> {
            Ok(Overlong(0))
        }

        fn pinned(&self) -> bool {
            false
        }
    }

    /// A dial below the channel that keeps the row of the endpoint it was last asked to dial for,
    /// and the bound it was last asked to dial within, and refuses every dial.
    struct Below(Cell<Option<usize>>, Cell<Option<u64>>);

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

        fn dial_started_for(
            &self,
            to: SocketAddr,
            peer: DialPeer<'_>,
        ) -> Result<OverlongBelow, LinkOpenError> {
            self.0.set(peer.row());
            self.dial(to)
        }

        fn dial_within_for(
            &self,
            to: SocketAddr,
            peer: DialPeer<'_>,
            wait_ms: u64,
        ) -> Result<OverlongBelow, LinkOpenError> {
            self.1.set(Some(wait_ms));
            self.dial_for(to, peer)
        }
    }

    /// The stream under a channel is dialled as an address of the endpoint the channel's dial is
    /// of, waited for or begun, so the dial below finds what that endpoint states of its own; the
    /// CONTROL is a dial of no endpoint. Turned red by the stream below dialled by its address
    /// alone.
    #[test]
    fn the_stream_under_a_channel_is_dialled_for_its_endpoint() {
        let to = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447);
        let dial = TlsDial::new(Below(Cell::new(Some(9)), Cell::new(None)), Opens);
        assert_eq!(dial.dial(to).err(), Some(LinkOpenError::Exhausted));
        assert_eq!(dial.inner.0.get(), None, "CONTROL: a dial of no endpoint");
        assert_eq!(
            dial.dial_for(to, DialPeer::in_row("tls/127.0.0.1:7447", 3))
                .err(),
            Some(LinkOpenError::Exhausted)
        );
        assert_eq!(dial.inner.0.get(), Some(3));
        assert_eq!(
            dial.dial_started_for(to, DialPeer::in_row("tls/127.0.0.1:7447", 5))
                .err(),
            Some(LinkOpenError::Exhausted)
        );
        assert_eq!(dial.inner.0.get(), Some(5));
    }

    /// The stream under a channel dialled within a bound is dialled within the same bound, for
    /// its endpoint, so a host that drops the connect holds the channel's dial no longer than its
    /// session gives an endpoint; the CONTROL is a dial with no bound. Turned red by
    /// `TlsDial::dial_within_for` left at the provided form, whose stream below is dialled with no
    /// bound (`dial_for`).
    #[test]
    fn the_stream_under_a_channel_is_dialled_within_the_channels_bound() {
        let to = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447);
        let dial = TlsDial::new(Below(Cell::new(None), Cell::new(None)), Opens);
        assert_eq!(
            dial.dial_for(to, DialPeer::in_row("tls/127.0.0.1:7447", 2))
                .err(),
            Some(LinkOpenError::Exhausted)
        );
        assert_eq!(dial.inner.1.get(), None, "CONTROL: a dial with no bound");
        assert_eq!(
            dial.dial_within_for(to, DialPeer::in_row("tls/127.0.0.1:7447", 4), 2_500)
                .err(),
            Some(LinkOpenError::Exhausted)
        );
        assert_eq!(dial.inner.1.get(), Some(2_500));
        assert_eq!(dial.inner.0.get(), Some(4), "dialled for its endpoint");
    }

    /// A length the channel or the stream below answers past the buffer it was handed is the
    /// stream's failure (`TlsStreamError::Overlong`), and no byte past the buffer is read: the
    /// sealed bytes a move writes out, and the bytes a read brings in. CONTROL: the same lengths
    /// within the buffer move as they did. Turned red by a move that slices at the length it was
    /// answered, which panics, or one that takes it as within the buffer.
    #[test]
    fn a_length_past_the_buffer_is_refused_by_name() {
        fn stream(past: usize) -> TlsStream<OverlongBelow, Overlong> {
            TlsStream::over(OverlongBelow(past), Overlong(past), false, Opening::Open)
        }
        assert_eq!(stream(1).flush(), Err(TlsStreamError::Overlong));
        assert_eq!(stream(1).fill(), Err(TlsStreamError::Overlong));
        assert_eq!(
            stream(0).flush(),
            Ok(false),
            "CONTROL: a whole buffer the stream below had no room for"
        );
        assert_eq!(
            stream(0).fill(),
            Ok(true),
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
        const PUMP_BYTES: usize = 64;

        fn handshake(&self) -> Result<Step<()>, Fault> {
            Ok(Step::Done(()))
        }

        fn seal(&self, _bytes: &[u8], _taken: &mut usize) -> Result<bool, Fault> {
            Ok(false)
        }

        fn open(&self, _buf: &mut [u8]) -> Result<Step<usize>, Fault> {
            Ok(Step::Wait(Want::Read))
        }

        fn holds_unread(&self) -> bool {
            false
        }

        fn close_notify(&self) {}

        fn peek_out(&self, _into: &mut [u8]) -> Result<usize, Fault> {
            Ok(0)
        }

        fn consume_out(&self, _n: usize) -> Result<(), Fault> {
            Ok(())
        }

        fn in_room(&self) -> Result<usize, Fault> {
            Ok(0)
        }

        fn push_in(&self, bytes: &[u8]) -> Result<usize, Fault> {
            Ok(bytes.len())
        }

        fn end_in(&self) -> Result<(), Fault> {
            Ok(())
        }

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
    #[cfg(feature = "link-expiry")]
    #[derive(Default)]
    struct Quiet {
        shut: Cell<bool>,
    }

    #[cfg(feature = "link-expiry")]
    impl StreamSocket for Quiet {
        type Error = Fault;
        type Carried = crate::erased_socket::Present;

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

        fn try_read(&self, _buf: &mut [u8]) -> Result<Option<usize>, Fault> {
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
    #[cfg(feature = "link-expiry")]
    struct Meets;

    #[cfg(feature = "link-expiry")]
    impl StreamDial for Meets {
        type Stream = Quiet;
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        type Listener = crate::stream_link::NoListen<Quiet>;

        fn dial(&self, _to: SocketAddr) -> Result<Quiet, LinkOpenError> {
            Ok(Quiet::default())
        }
    }

    /// A listener below the channel with a [`Quiet`] connection waiting at every accept.
    #[cfg(feature = "link-expiry")]
    struct Taking;

    #[cfg(feature = "link-expiry")]
    impl StreamListen for Taking {
        type Stream = Quiet;

        fn local(&self) -> SocketAddr {
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7447)
        }

        fn accept(&self) -> Result<Option<Quiet>, LinkOpenError> {
            Ok(Some(Quiet::default()))
        }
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
            .accept()
            .expect("CONTROL: the accept")
            .expect("CONTROL: a stream");
        assert_eq!(taken.expiry_left_ms(), None, "CONTROL: a listener not told");

        let told = TlsDial::new(Meets, Dates(Ok(Some(12))))
            .closing_at_expiry(WALL)
            .with_accept(accept);
        let dialled = told.dial(to).expect("the dial opens");
        assert_eq!(dialled.expiry_left_ms(), Some(1_500));
        let listener = told.listener(Taking).expect("a listener");
        let taken = listener.accept().expect("the accept").expect("a stream");
        assert_eq!(taken.expiry_left_ms(), Some(1_500));

        let unread = TlsDial::new(Meets, Dates(Err(Fault)))
            .closing_at_expiry(WALL)
            .with_accept(accept);
        assert_eq!(unread.dial(to).err(), Some(LinkOpenError::Refused));
        let listener = unread.listener(Taking).expect("a listener");
        assert!(
            listener
                .accept()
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
        const PUMP_BYTES: usize = 64;

        fn handshake(&self) -> Result<Step<()>, Fault> {
            Ok(Step::Done(()))
        }

        fn seal(&self, _bytes: &[u8], _taken: &mut usize) -> Result<bool, Fault> {
            Ok(false)
        }

        fn open(&self, _buf: &mut [u8]) -> Result<Step<usize>, Fault> {
            Ok(Step::Wait(Want::Read))
        }

        fn holds_unread(&self) -> bool {
            false
        }

        fn close_notify(&self) {}

        fn peek_out(&self, _into: &mut [u8]) -> Result<usize, Fault> {
            Ok(0)
        }

        fn consume_out(&self, _n: usize) -> Result<(), Fault> {
            Ok(())
        }

        fn in_room(&self) -> Result<usize, Fault> {
            Ok(0)
        }

        fn push_in(&self, bytes: &[u8]) -> Result<usize, Fault> {
            Ok(bytes.len())
        }

        fn end_in(&self) -> Result<(), Fault> {
            Ok(())
        }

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

        fn try_read(&self, _buf: &mut [u8]) -> Result<Option<usize>, Fault> {
            Ok(None)
        }

        fn shutdown(&self) {}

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
