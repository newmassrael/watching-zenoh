// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One endpoint over one socket and the connections it holds ([`Shared`]), driven in the calls of
//! the connections and the listener that share it.

use std::collections::{HashMap, VecDeque};
use std::ffi::c_int;
use std::net::SocketAddr;
use std::sync::Arc;
use std::task::Waker;
use std::time::{Duration, Instant};

use bytes::{Bytes, BytesMut};
use quinn_proto::crypto::rustls::HandshakeData;
use quinn_proto::{
    ClientConfig, ConnectError, Connection, ConnectionError, ConnectionHandle, DatagramEvent, Dir,
    Endpoint, EndpointConfig, Event, ReadError, SendDatagramError, ServerConfig, Side, StreamId,
    Transmit, VarInt, WriteError,
};
use rustls::pki_types::CertificateDer;
use wz_host_sync::{Mutex, MutexGuard};
use wz_runtime_coop::read_right::ReadRight;
use wz_runtime_coop::session_drive::WaitOn;
use wz_runtime_coop::stream_link::NAMES_PEERS_BY_CERTIFICATE;
use wz_runtime_coop::stream_link::{
    ms_until_unix, StreamEnds, StreamListen, StreamSocket, Taken, WallClock,
};
use wz_runtime_coop::udp_link::DatagramSocket;
use wz_session_core::credential_identity::{
    end_common_name, link_common_name, CREDENTIAL_ZID_BYTES,
};
use wz_session_core::link::{LinkCauseKind, LostCause, STREAM_BATCH_LENGTH_BYTES};
use wz_session_core::locator::QuicAlpn;
use wz_session_core::qos::Priority;
use wz_session_core::transport_refusal::LinkOpenError;
use wz_tls_rustls::{chain_expiry, zid_of, RustlsError};

use crate::{MIXED_RELIABILITY_MTU, UNI_STREAMS};

/// The longest datagram a socket is read into: the most a UDP datagram can carry.
const DATAGRAM_BYTES: usize = 65_535;

/// Why a connection's call failed: the link over it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuicError {
    /// The peer closed the connection, or this end did.
    Closed,
    /// The peer went silent past the connection's idle timeout, or never answered the handshake.
    TimedOut,
    /// The secure channel failed or was not agreed (a certificate, a protocol neither end offers),
    /// with the TLS alert that names it; `0` where this end refused the peer's certificate by its
    /// own reading of it, which no alert tells.
    Secure(u8),
    /// The handshake was answered with what this end does not take: another version of the
    /// protocol, or none of the datagrams the link is carried by.
    AnswerRefused,
    /// The peer broke the protocol on a connection that stood.
    Protocol,
}

impl QuicError {
    /// Why a connection was lost to `error`; `opening` where its handshake was still under way.
    fn of(error: &ConnectionError, opening: bool) -> Self {
        match error {
            ConnectionError::ApplicationClosed(_)
            | ConnectionError::ConnectionClosed(_)
            | ConnectionError::LocallyClosed
            | ConnectionError::Reset => QuicError::Closed,
            ConnectionError::TimedOut => QuicError::TimedOut,
            ConnectionError::TransportError(error) => match Self::alert_of(error.code.into()) {
                Some(alert) => QuicError::Secure(alert),
                None if opening => QuicError::AnswerRefused,
                None => QuicError::Protocol,
            },
            _ if opening => QuicError::AnswerRefused,
            _ => QuicError::Protocol,
        }
    }

    /// The TLS alert the transport error `code` carries, for one of QUIC's `CRYPTO_ERROR` range
    /// (`0x0100` to `0x01ff`, RFC 9000 section 20.1); none for any other.
    fn alert_of(code: u64) -> Option<u8> {
        let [range @ .., alert] = code.to_be_bytes();
        (range == [0, 0, 0, 0, 0, 0, 1]).then_some(alert)
    }
}

/// Where a connection stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Its handshake is under way.
    Handshaking,
    /// Its handshake is done and it carries bytes.
    Open,
    /// It ended, and why.
    Ended(QuicError),
}

/// Where a read of the connection's streams stands: between frames, giving the length of a frame
/// whose length was read off a stream, giving its body, or giving a datagram the peer sent apart
/// (`Conn::apart_in`), its length first, `given` bytes of the two given.
#[derive(Clone, Copy)]
enum Cursor {
    Idle,
    Datagram {
        given: usize,
    },
    Head {
        stream: StreamId,
        head: [u8; STREAM_BATCH_LENGTH_BYTES],
        given: usize,
    },
    Body {
        stream: StreamId,
        left: usize,
    },
}

/// One connection of an endpoint and the streams it reads and writes.
struct Conn {
    conn: Connection,
    state: State,
    /// Whether the handshake negotiated a stream per priority.
    multistream: bool,
    /// Whether the handshake negotiated the datagram companion.
    mixed_rel: bool,
    /// Whether the connection carries its frames on its datagrams alone, with no stream.
    datagrams: bool,
    /// The largest datagram a connection of datagrams alone carries, read once its handshake is
    /// done.
    datagram_mtu: Option<usize>,
    /// The datagram being read, taken from quinn's queue as the read reaches it, so what the peer
    /// sends apart is held no longer than quinn holds it.
    apart_in: Option<Bytes>,
    /// When the connection last took a datagram of this end's.
    apart_sent: Option<Instant>,
    /// The bidirectional stream: the dialer's, opened at its handshake's end; the listener's, once
    /// the dialer has written on it.
    bi: Option<StreamId>,
    /// This end's unidirectional streams, the stream of priority `i + 1` at `i`.
    uni: Vec<StreamId>,
    /// The peer's unidirectional streams, in the order they were opened, which is their
    /// priorities'.
    peer_uni: Vec<StreamId>,
    /// The bytes of a frame's length read off each stream before the rest of it came.
    heads: HashMap<StreamId, ([u8; STREAM_BATCH_LENGTH_BYTES], usize)>,
    cursor: Cursor,
    /// Whether something came for the reader since its last read found nothing.
    input: bool,
    /// Whether the session over the connection is established. Until then the bidirectional stream
    /// alone is read, which carries the handshake: what the peer sent on another stream waits under
    /// its flow control, and a datagram in quinn's queue, which lets the oldest go when it is full.
    established: bool,
    /// Whether a [`QuicConnection`] holds it.
    held: bool,
    /// When the chain the peer presented expires, in seconds since the Unix epoch, and the wall
    /// clock that date is read against: read once the handshake is done, by a connection of a
    /// stack whose connections close at it, whose peer presented a chain.
    expiry: Option<(u64, WallClock)>,
}

impl Conn {
    fn new(conn: Connection, held: bool, datagrams: bool) -> Self {
        Self {
            conn,
            state: State::Handshaking,
            multistream: false,
            mixed_rel: false,
            datagrams,
            datagram_mtu: None,
            apart_in: None,
            apart_sent: None,
            bi: None,
            uni: Vec::new(),
            peer_uni: Vec::new(),
            heads: HashMap::new(),
            cursor: Cursor::Idle,
            input: false,
            established: false,
            held,
            expiry: None,
        }
    }

    /// The common name of the end certificate the peer presented, the first of the chain the
    /// handshake hands over, as upstream's QUIC link names its peer
    /// (`io/zenoh-link-commons/src/quic/utils.rs` @ `pub fn get_cert_common_name(`); none for a
    /// peer that presented no chain, or whose end certificate names none
    /// (`wz_session_core::credential_identity::end_common_name`).
    fn peer_common_name(&self, read: &mut dyn FnMut(&str)) {
        self.with_peer_end(|end| {
            if let Some(Ok(Some(name))) = end.map(end_common_name) {
                read(name);
            }
        });
    }

    /// The zid the key of the end certificate the peer presented names, which the handshake had
    /// it prove (decision D9 of `docs/session-lifecycle-intent.md`).
    fn peer_credential_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        self.with_peer_end(|end| end.and_then(|end| zid_of(&CertificateDer::from(end))))
    }

    /// What `read` makes of the DER of the end certificate the peer presented, the first of the
    /// chain the handshake hands over (`quinn_proto::crypto::Session::peer_identity`): `None` for
    /// a peer that presented none.
    fn with_peer_end<T>(&self, read: impl FnOnce(Option<&[u8]>) -> T) -> T {
        let chain = self
            .conn
            .crypto_session()
            .peer_identity()
            .and_then(|identity| identity.downcast::<Vec<CertificateDer<'static>>>().ok());
        read(
            chain
                .as_deref()
                .and_then(|chain| chain.first())
                .map(AsRef::as_ref),
        )
    }

    /// When the chain the peer presented expires, as the handshake hands it
    /// (`quinn_proto::crypto::Session::peer_identity`): `None` for a peer that presented none.
    fn peer_chain_expiry(&self) -> Result<Option<u64>, RustlsError> {
        let chain = self
            .conn
            .crypto_session()
            .peer_identity()
            .and_then(|identity| identity.downcast::<Vec<CertificateDer<'static>>>().ok());
        chain_expiry(chain.as_deref().map(Vec::as_slice).unwrap_or_default())
    }

    /// The handshake is done: the streams the negotiated protocol carries are opened, the dialer's
    /// bidirectional one, and one per priority above `Control`, each written ahead of the
    /// priorities below it, as upstream sets them (quic's lower numbers go first, zenoh's higher).
    /// A connection of datagrams alone opens none and reads the largest datagram it carries once,
    /// as upstream's link of datagrams caches it
    /// (`io/zenoh-links/zenoh-link-quic_datagram/src/unicast.rs` @ `.max_datagram_size()`); one
    /// whose peer takes no datagram could carry no frame, and is closed.
    ///
    /// A connection of a stack whose connections close at their peer's expiry (`expiry_clock`)
    /// reads when that is first, whichever its carriage, and one that cannot read it is closed,
    /// as upstream refuses the link (`io/zenoh-links/zenoh-link-quic/src/unicast.rs` @
    /// `match get_cert_chain_expiration(&quic_conn)? {`).
    fn opened(&mut self, now: Instant, expiry_clock: Option<WallClock>) {
        self.state = State::Open;
        // A connection whose link names its peer by its certificate reads that certificate whole,
        // and one it cannot read is closed before a link is made of it, as upstream's QUIC link
        // reads it before it makes the link (`io/zenoh-links/zenoh-link-quic/src/unicast.rs` @
        // `let auth_id = get_cert_common_name(&quic_conn)?;`); upstream's reading unwraps the
        // parse (`io/zenoh-link-commons/src/quic/utils.rs` @
        // `X509Certificate::from_der(item.as_ref()).unwrap();`), and this end refuses the link as
        // upstream's TLS link does rather than stop. One whose common name is longer than a link
        // keeps is closed the same way, so no link stands whose name a snapshot could not hold.
        if NAMES_PEERS_BY_CERTIFICATE
            && !self.with_peer_end(|end| end.is_none_or(|end| link_common_name(end).is_ok()))
        {
            self.conn
                .close(now, VarInt::from_u32(0), Bytes::from_static(&[0]));
            self.state = State::Ended(QuicError::Secure(0));
            return;
        }
        if let Some(wall) = expiry_clock {
            match self.peer_chain_expiry() {
                Ok(at) => self.expiry = at.map(|at| (at, wall)),
                Err(_) => {
                    self.conn
                        .close(now, VarInt::from_u32(0), Bytes::from_static(&[0]));
                    self.state = State::Ended(QuicError::Secure(0));
                    return;
                }
            }
        }
        if self.datagrams {
            self.datagram_mtu = self.conn.datagrams().max_size();
            if self.datagram_mtu.is_none() {
                self.conn
                    .close(now, VarInt::from_u32(0), Bytes::from_static(&[0]));
                self.state = State::Ended(QuicError::AnswerRefused);
            }
            return;
        }
        let protocol = self
            .conn
            .crypto_session()
            .handshake_data()
            .and_then(|data| data.downcast::<HandshakeData>().ok())
            .and_then(|data| data.protocol)
            .and_then(|token| QuicAlpn::from_token(&token));
        self.multistream = protocol.is_some_and(QuicAlpn::is_multistream);
        self.mixed_rel = protocol.is_some_and(QuicAlpn::is_mixed_rel);
        if self.conn.side() == Side::Client {
            self.bi = self.conn.streams().open(Dir::Bi);
        }
        if self.multistream {
            for priority in 1..=UNI_STREAMS {
                let Some(id) = self.conn.streams().open(Dir::Uni) else {
                    break;
                };
                let _ = self.conn.send_stream(id).set_priority(-i32::from(priority));
                self.uni.push(id);
            }
        }
    }

    /// Finish every stream this end writes, the bidirectional one and one per priority: what it
    /// holds is sent, then the stream's end, and nothing more is taken on it. A stream finished or
    /// reset already is passed over.
    fn finish_sending(&mut self) {
        for stream in self.bi.into_iter().chain(self.uni.iter().copied()) {
            let _ = self.conn.send_stream(stream).finish();
        }
    }

    /// Whether the peer acknowledged every byte of every stream this end writes, its end
    /// included: quinn counts a stream as sending until then (`Streams::send_streams`), and its
    /// close does not deliver what it holds unacknowledged, nor goes out itself while that fills
    /// the congestion window. A connection that ended has nothing more to deliver.
    fn delivered(&mut self) -> bool {
        matches!(self.state, State::Ended(_)) || self.conn.streams().send_streams() == 0
    }

    /// The streams the peer opened since the last look.
    fn accept_streams(&mut self) {
        if self.bi.is_none() {
            self.bi = self.conn.streams().accept(Dir::Bi);
        }
        while let Some(id) = self.conn.streams().accept(Dir::Uni) {
            self.peer_uni.push(id);
        }
    }

    /// The streams read, in the order a frame is looked for on them: `Control` first, then, once
    /// the session is established, each priority from the highest.
    fn read_order(&self) -> impl Iterator<Item = StreamId> + '_ {
        let beside: &[StreamId] = if self.established {
            &self.peer_uni
        } else {
            &[]
        };
        self.bi.into_iter().chain(beside.iter().copied())
    }

    /// The session over the connection is established: whether something the reads passed over
    /// until now may be there for them.
    fn establish(&mut self) -> bool {
        let beside = !self.established && (!self.peer_uni.is_empty() || self.mixed_rel);
        self.established = true;
        self.input |= beside;
        beside
    }

    /// Up to `out.len()` bytes of `stream` into `out`: how many, and whether the stream ended.
    fn read_stream(&mut self, stream: StreamId, out: &mut [u8]) -> (usize, bool) {
        let mut recv = self.conn.recv_stream(stream);
        let Ok(mut chunks) = recv.read(true) else {
            return (0, true);
        };
        let mut read = 0;
        let mut ended = false;
        while read < out.len() {
            match chunks.next(out.len() - read) {
                Ok(Some(chunk)) => {
                    let len = chunk.bytes.len();
                    out[read..read + len].copy_from_slice(&chunk.bytes);
                    read += len;
                }
                Ok(None) | Err(ReadError::Reset(_)) => {
                    ended = true;
                    break;
                }
                Err(ReadError::Blocked) => break,
            }
        }
        // The credit the read gave back goes with the next datagram the connection sends.
        let _ = chunks.finalize();
        (read, ended)
    }

    /// The next stream whose next frame's length has come whole, and that length: each stream
    /// asked in [`Self::read_order`], what of its length came kept for the next look.
    fn next_head(&mut self) -> Result<Option<(StreamId, [u8; STREAM_BATCH_LENGTH_BYTES])>, ()> {
        let order: Vec<StreamId> = self.read_order().collect();
        for stream in order {
            let (mut head, mut have) = self.heads.remove(&stream).unwrap_or_default();
            let (read, ended) = self.read_stream(stream, &mut head[have..]);
            have += read;
            if have == head.len() {
                return Ok(Some((stream, head)));
            }
            if ended {
                return Err(());
            }
            if have > 0 {
                self.heads.insert(stream, (head, have));
            }
        }
        Ok(None)
    }

    /// Read into `buf` the frames the streams hold, each whole from one stream before another's:
    /// how many bytes, and whether a stream ended, which ends the link's one stream.
    fn read(&mut self, buf: &mut [u8]) -> (usize, bool) {
        let mut given = 0;
        while given < buf.len() {
            match self.cursor {
                Cursor::Idle => match self.next_head() {
                    Ok(Some((stream, head))) => {
                        self.cursor = Cursor::Head {
                            stream,
                            head,
                            given: 0,
                        };
                    }
                    Ok(None) => match self.next_datagram() {
                        Some(frame) => {
                            self.apart_in = Some(frame);
                            self.cursor = Cursor::Datagram { given: 0 };
                        }
                        None => break,
                    },
                    Err(()) => return (given, true),
                },
                Cursor::Datagram { given: sent } => {
                    let Some(frame) = self.apart_in.as_ref() else {
                        self.cursor = Cursor::Idle;
                        continue;
                    };
                    // The length was checked to fit when the datagram was taken.
                    let head = u16::try_from(frame.len()).unwrap_or(u16::MAX).to_le_bytes();
                    let total = head.len() + frame.len();
                    let take = (total - sent).min(buf.len() - given);
                    for (at, byte) in (sent..sent + take).zip(&mut buf[given..given + take]) {
                        *byte = match at.checked_sub(head.len()) {
                            Some(body) => frame[body],
                            None => head[at],
                        };
                    }
                    given += take;
                    let sent = sent + take;
                    if sent == total {
                        self.apart_in = None;
                        self.cursor = Cursor::Idle;
                    } else {
                        self.cursor = Cursor::Datagram { given: sent };
                    }
                }
                Cursor::Head {
                    stream,
                    head,
                    given: sent,
                } => {
                    let take = (head.len() - sent).min(buf.len() - given);
                    buf[given..given + take].copy_from_slice(&head[sent..sent + take]);
                    given += take;
                    let sent = sent + take;
                    self.cursor = if sent < head.len() {
                        Cursor::Head {
                            stream,
                            head,
                            given: sent,
                        }
                    } else {
                        match usize::from(u16::from_le_bytes(head)) {
                            0 => Cursor::Idle,
                            left => Cursor::Body { stream, left },
                        }
                    };
                }
                Cursor::Body { stream, left } => {
                    let room = left.min(buf.len() - given);
                    let (read, ended) = self.read_stream(stream, &mut buf[given..given + room]);
                    given += read;
                    let left = left - read;
                    self.cursor = if left == 0 {
                        Cursor::Idle
                    } else {
                        Cursor::Body { stream, left }
                    };
                    if ended && left > 0 {
                        return (given, true);
                    }
                    if read < room {
                        break;
                    }
                }
            }
        }
        (given, false)
    }

    /// The next datagram the peer sent apart, read as a batch: one with no bytes or more than a
    /// length can say is no batch, and is passed over. A companion's are read once the session is
    /// established; a connection of datagrams alone carries its handshake on them.
    fn next_datagram(&mut self) -> Option<Bytes> {
        if !(self.established || self.datagrams) {
            return None;
        }
        let mut datagrams = self.conn.datagrams();
        loop {
            let frame = datagrams.recv()?;
            if !frame.is_empty() && u16::try_from(frame.len()).is_ok() {
                return Some(frame);
            }
        }
    }

    /// The longest frame the connection carries on a datagram of its own: every frame's bound on
    /// a connection of datagrams alone, the companion's on one that agreed on it, `None` otherwise.
    fn apart_mtu(&self) -> Option<usize> {
        if self.datagrams {
            self.datagram_mtu
        } else {
            self.mixed_rel.then_some(MIXED_RELIABILITY_MTU)
        }
    }

    /// Send `frame` on a datagram of its own: whether the connection took it. quinn queues it
    /// without waiting and lets the oldest go when its queue is full, as upstream's companion
    /// and its link of datagrams send it (`drop`), which is all a frame of a link that is not
    /// reliable is promised.
    fn send_apart(&mut self, frame: &[u8], now: Instant) -> Result<bool, QuicError> {
        if let State::Ended(error) = self.state {
            return Err(error);
        }
        if self.apart_mtu().is_none_or(|mtu| frame.len() > mtu) {
            return Ok(false);
        }
        match self
            .conn
            .datagrams()
            .send(Bytes::copy_from_slice(frame), true)
        {
            Ok(()) => {
                self.apart_sent = Some(now);
                Ok(true)
            }
            Err(SendDatagramError::TooLarge | SendDatagramError::Blocked(_)) => Ok(false),
            // A peer that agreed on datagrams takes none: none will leave.
            Err(SendDatagramError::UnsupportedByPeer | SendDatagramError::Disabled) => {
                Err(self.give_up(QuicError::Protocol))
            }
        }
    }

    /// The connection ends here for `error`, a write its peer will never take, while the peer may
    /// hold it open: the link writes nothing more once a write failed, and is lost where its reads
    /// meet the connection's end, so they give what the peer sent and then this end. Upstream ends
    /// the link on any failed write (`io/zenoh-transport/src/unicast/universal/link.rs` @
    /// `.spawn(async move { transport.del_link(tx.inner.link()).await });`).
    fn give_up(&mut self, error: QuicError) -> QuicError {
        self.state = State::Ended(error);
        self.input = true;
        error
    }

    /// Write what of `bytes` the stream of `lane` takes now: the stream of its priority when the
    /// connection carries one per priority, the bidirectional one otherwise and for `Control`.
    /// Nothing while the listener's end has not seen the dialer's stream yet.
    fn write(&mut self, bytes: &[u8], lane: Priority) -> Result<usize, QuicError> {
        if let State::Ended(error) = self.state {
            return Err(error);
        }
        let stream = match (lane as usize).checked_sub(1) {
            Some(index) if self.multistream => self.uni.get(index).copied(),
            _ => self.bi,
        };
        let Some(stream) = stream else {
            return Ok(0);
        };
        match self.conn.send_stream(stream).write(bytes) {
            Ok(taken) => Ok(taken),
            Err(WriteError::Blocked) => Ok(0),
            Err(WriteError::Stopped(_)) => Err(self.give_up(QuicError::Closed)),
            // This end finished the stream, and what it holds is delivered yet.
            Err(WriteError::ClosedStream) => Err(QuicError::Closed),
        }
    }
}

/// An endpoint and its connections.
struct Wire {
    endpoint: Endpoint,
    conns: HashMap<ConnectionHandle, Conn>,
    /// The listener's connections whose handshake is done, not taken yet.
    accepted: VecDeque<ConnectionHandle>,
    /// Whether a listener takes the connections peers make: a dial's endpoint takes none.
    listening: bool,
    /// Whether its connections carry their frames on their datagrams alone.
    datagrams: bool,
    /// The wall clock its connections read their peers' expiry against, for an endpoint whose
    /// connections close at it.
    expiry_clock: Option<WallClock>,
    rx: Vec<u8>,
    tx: Vec<u8>,
    /// What the owner gave it to wake: a listener's (`StreamListen::wake_on_progress`), or a
    /// dial's host's (`QuicOpen::wake_on_progress`).
    waker: Option<Waker>,
    /// Whether a drive since the last wake moved what no wait on the socket finds: a connection
    /// that came or ended its handshake, or input of a connection taken in a call other than that
    /// connection's read, or a connection such a call ended.
    woke: bool,
    /// The right to read the endpoint's socket, under this state's lock with the packets it reads.
    right: ReadRight<'static>,
}

/// Send what `transmit` wrote at the front of `buf`: a datagram, or several of one size.
fn send<U: DatagramSocket>(socket: &U, buf: &[u8], transmit: &Transmit) {
    let bytes = &buf[..transmit.size.min(buf.len())];
    let segment = transmit.segment_size.unwrap_or(bytes.len()).max(1);
    // A datagram the socket did not take is a loss QUIC recovers from.
    for datagram in bytes.chunks(segment) {
        let _ = socket.send_to(transmit.destination, datagram);
    }
}

impl Wire {
    fn new(
        endpoint: Endpoint,
        listening: bool,
        datagrams: bool,
        expiry_clock: Option<WallClock>,
    ) -> Self {
        Self {
            endpoint,
            conns: HashMap::new(),
            accepted: VecDeque::new(),
            listening,
            datagrams,
            expiry_clock,
            rx: vec![0; DATAGRAM_BYTES],
            tx: Vec::new(),
            waker: None,
            woke: false,
            // SAFETY: each endpoint is made for the one socket it is kept beside, which its owner
            // hands over by value and which `Self::drive` alone reads.
            right: unsafe { ReadRight::of_one_socket() },
        }
    }

    /// Hand quinn the datagrams `socket` holds, run what came due, and send what is owed, in a
    /// call that reads the connection `reading` when it is one.
    fn drive<U: DatagramSocket>(
        &mut self,
        socket: &U,
        now: Instant,
        reading: Option<ConnectionHandle>,
    ) {
        // A receive that fails says nothing of one connection: the next drive reads on. A datagram
        // longer than the buffer is no packet quinn could read whole, and none of it is handed in.
        while let Ok(Some(got)) = socket.try_recv_by(self.right.lend(), &mut self.rx) {
            if !got.cut {
                self.receive(socket, now, got.from, got.len);
            }
        }
        let handles: Vec<ConnectionHandle> = self.conns.keys().copied().collect();
        for handle in handles {
            self.service(socket, now, handle, reading);
        }
        self.conns
            .retain(|_, conn| conn.held || !conn.conn.is_drained());
    }

    /// Wake the owner where a drive moved what no wait on the socket finds, as quinn
    /// wakes a connection's blocked reader whichever task drove it (`src/connection.rs` @
    /// `wake_stream(id, &mut self.blocked_readers)`, quinn 0.11.12, the version upstream's lock
    /// pins).
    fn wake_owner(&mut self) {
        if core::mem::take(&mut self.woke) {
            if let Some(waker) = &self.waker {
                waker.wake_by_ref();
            }
        }
    }

    /// One datagram of `len` bytes from `from`, in `self.rx`.
    fn receive<U: DatagramSocket>(
        &mut self,
        socket: &U,
        now: Instant,
        from: SocketAddr,
        len: usize,
    ) {
        let data = BytesMut::from(&self.rx[..len]);
        self.tx.clear();
        match self
            .endpoint
            .handle(now, from, None, None, data, &mut self.tx)
        {
            Some(DatagramEvent::ConnectionEvent(handle, event)) => {
                if let Some(conn) = self.conns.get_mut(&handle) {
                    conn.conn.handle_event(event);
                }
            }
            Some(DatagramEvent::NewConnection(incoming)) if self.listening => {
                match self.endpoint.accept(incoming, now, &mut self.tx, None) {
                    Ok((handle, conn)) => {
                        self.conns
                            .insert(handle, Conn::new(conn, false, self.datagrams));
                        self.woke = true;
                    }
                    Err(refused) => {
                        if let Some(transmit) = refused.response {
                            send(socket, &self.tx, &transmit);
                        }
                    }
                }
            }
            // A connection no listener takes is refused, so the dialer learns of it at once.
            Some(DatagramEvent::NewConnection(incoming)) => {
                let transmit = self.endpoint.refuse(incoming, &mut self.tx);
                send(socket, &self.tx, &transmit);
            }
            Some(DatagramEvent::Response(transmit)) => send(socket, &self.tx, &transmit),
            None => {}
        }
    }

    /// The timers, the events and the datagrams of one connection, in a call that reads the
    /// connection `reading` when it is one.
    fn service<U: DatagramSocket>(
        &mut self,
        socket: &U,
        now: Instant,
        handle: ConnectionHandle,
        reading: Option<ConnectionHandle>,
    ) {
        let Some(conn) = self.conns.get_mut(&handle) else {
            return;
        };
        // Input of a connection taken in a call that does not read it waits in its streams, where
        // only its read finds it.
        let unread = conn.held && reading != Some(handle);
        if conn.conn.poll_timeout().is_some_and(|due| due <= now) {
            conn.conn.handle_timeout(now);
        }
        while let Some(event) = conn.conn.poll_endpoint_events() {
            if let Some(back) = self.endpoint.handle_event(handle, event) {
                conn.conn.handle_event(back);
            }
        }
        while let Some(event) = conn.conn.poll() {
            match event {
                Event::Connected => {
                    conn.opened(now, self.expiry_clock);
                    if self.listening && conn.conn.side() == Side::Server {
                        self.accepted.push_back(handle);
                        self.woke = true;
                    }
                }
                Event::ConnectionLost { reason } => {
                    let opening = conn.state == State::Handshaking;
                    conn.state = State::Ended(QuicError::of(&reason, opening));
                    conn.input = true;
                    self.woke |= unread;
                }
                Event::Stream(_) | Event::DatagramReceived => {
                    conn.input = true;
                    self.woke |= unread;
                }
                _ => {}
            }
        }
        if conn.state == State::Open {
            conn.accept_streams();
        }
        loop {
            self.tx.clear();
            match conn.conn.poll_transmit(now, 1, &mut self.tx) {
                Some(transmit) => send(socket, &self.tx, &transmit),
                None => break,
            }
        }
    }

    /// The soonest a timer of a connection comes due.
    fn next_timer(&mut self) -> Option<Instant> {
        self.conns
            .values_mut()
            .filter_map(|conn| conn.conn.poll_timeout())
            .min()
    }
}

/// The milliseconds until `due`, rounded up so a wait that long finds it come.
fn ms_until(due: Instant) -> u64 {
    let left = due.saturating_duration_since(Instant::now());
    u64::try_from(left.as_micros().div_ceil(1_000)).unwrap_or(u64::MAX)
}

/// An endpoint over its socket, shared by the connections and the listener over it.
struct Shared<U> {
    socket: U,
    wire: Mutex<Wire>,
}

impl<U: DatagramSocket> Shared<U> {
    fn wire(&self) -> MutexGuard<'_, Wire> {
        self.wire.lock()
    }

    /// The endpoint, driven now, in a call that reads the connection `reading` when it is one.
    fn driven(&self, reading: Option<ConnectionHandle>) -> MutexGuard<'_, Wire> {
        let mut wire = self.wire();
        wire.drive(&self.socket, Instant::now(), reading);
        wire.wake_owner();
        wire
    }

    /// Wait up to `timeout` for a datagram on the socket, and no longer than the endpoint's next
    /// timer, which the drive after the wait runs.
    fn wait(&self, timeout: Duration) {
        let timer = self.wire().next_timer();
        let wait = match timer {
            Some(due) => timeout.min(due.saturating_duration_since(Instant::now())),
            None => timeout,
        };
        let ms = wait.as_micros().div_ceil(1_000);
        self.socket
            .wait_readable(c_int::try_from(ms).unwrap_or(c_int::MAX));
    }
}

/// A QUIC connection, read and written as the one stream a link reads: the dialler's end, or one a
/// listener accepted.
pub struct QuicConnection<U: DatagramSocket> {
    shared: Arc<Shared<U>>,
    handle: ConnectionHandle,
    local: SocketAddr,
    peer: SocketAddr,
    /// Whether it carries its frames on its datagrams alone.
    datagrams: bool,
}

impl<U: DatagramSocket> QuicConnection<U> {
    /// Begin a connection to `at` over `socket`, its server checked by `name`, of datagrams
    /// alone when `datagrams` says so: the first datagram of the handshake sent. Its input a
    /// call other than its read takes off the socket wakes `waker`, when it is given one. It
    /// closes when its server's chain expires on `expiry_clock`, when it is given one.
    pub(crate) fn dial(
        socket: U,
        config: ClientConfig,
        at: SocketAddr,
        name: &str,
        datagrams: bool,
        waker: Option<Waker>,
        expiry_clock: Option<WallClock>,
    ) -> Result<Self, LinkOpenError> {
        let now = Instant::now();
        let mut endpoint = Endpoint::new(Arc::new(EndpointConfig::default()), None, false, None);
        let (handle, conn) =
            endpoint
                .connect(now, config, at, name)
                .map_err(|error| match error {
                    ConnectError::InvalidServerName(_)
                    | ConnectError::InvalidRemoteAddress(_)
                    | ConnectError::UnsupportedVersion => LinkOpenError::Unsupported,
                    _ => LinkOpenError::Exhausted,
                })?;
        let mut wire = Wire::new(endpoint, false, datagrams, expiry_clock);
        wire.waker = waker;
        wire.conns.insert(handle, Conn::new(conn, true, datagrams));
        wire.drive(&socket, now, Some(handle));
        let local = socket.local_toward(at);
        Ok(Self {
            shared: Arc::new(Shared {
                socket,
                wire: Mutex::new(wire),
            }),
            handle,
            local,
            peer: at,
            datagrams,
        })
    }

    /// `f` over the connection, its endpoint driven before and what it owes sent after, in a
    /// call that does not read the connection: what it takes of the connection's input wakes the
    /// owner of the listener it came on, or of the host that dialled it.
    fn with<R>(&self, f: impl FnOnce(&mut Conn) -> R) -> Option<R> {
        self.with_as(None, f)
    }

    /// [`Self::with`] in a call that reads the connection (its read, its wait for input), which
    /// takes its input itself.
    fn reading<R>(&self, f: impl FnOnce(&mut Conn) -> R) -> Option<R> {
        self.with_as(Some(self.handle), f)
    }

    /// [`Self::with`] in a call that reads the connection `reading` when it is one.
    fn with_as<R>(
        &self,
        reading: Option<ConnectionHandle>,
        f: impl FnOnce(&mut Conn) -> R,
    ) -> Option<R> {
        let mut wire = self.shared.driven(reading);
        let mut ended = false;
        let answer = wire.conns.get_mut(&self.handle).map(|conn| {
            let stood = conn.state;
            let answer = f(conn);
            ended = conn.state != stood;
            answer
        });
        // A connection a write ended is its read's to find, as input another call took is.
        wire.woke |= ended && reading.is_none();
        wire.service(&self.shared.socket, Instant::now(), self.handle, reading);
        wire.wake_owner();
        answer
    }

    /// `f` over the connection as it stands, the endpoint not driven: for what the link asks at
    /// every send and the connection fixed at its handshake.
    fn peek<R>(&self, f: impl FnOnce(&Conn) -> R) -> Option<R> {
        self.shared.wire().conns.get(&self.handle).map(f)
    }
}

impl<U: DatagramSocket> StreamSocket for QuicConnection<U> {
    type Error = QuicError;
    type Carried = wz_runtime_coop::erased_socket::Present;

    const WRITES_NOW: bool = true;

    fn lost_cause_of(error: &QuicError) -> LostCause {
        let found = |kind| LostCause::found(kind, LostCause::OsError(0));
        match *error {
            QuicError::Closed => LostCause::PeerClosed,
            QuicError::TimedOut => LostCause::Timeout,
            QuicError::Secure(alert) => LostCause::of_channel(i32::from(alert)),
            QuicError::AnswerRefused => found(LinkCauseKind::AnswerRefused),
            QuicError::Protocol => found(LinkCauseKind::Protocol),
        }
    }

    fn ends(&self) -> StreamEnds<'_> {
        StreamEnds::Quic {
            local: self.local,
            peer: self.peer,
            datagrams: self.datagrams,
        }
    }

    // A connection is on the NICs of the endpoint's socket.
    fn interfaces_of(&self, address: core::net::IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        self.shared.socket.interfaces_of(address, each)
    }

    fn peer_common_name(&self, read: &mut dyn FnMut(&str)) {
        self.peek(|conn| conn.peer_common_name(read));
    }

    fn peer_credential_zid(&self) -> Option<[u8; CREDENTIAL_ZID_BYTES]> {
        self.peek(Conn::peer_credential_zid).flatten()
    }

    fn write(&self, bytes: &[u8]) -> Result<usize, QuicError> {
        self.write_lane(bytes, Priority::Control)
    }

    fn write_lane(&self, bytes: &[u8], lane: Priority) -> Result<usize, QuicError> {
        self.with(|conn| conn.write(bytes, lane))
            .unwrap_or(Err(QuicError::Closed))
    }

    fn apart_mtu(&self) -> Option<usize> {
        self.peek(Conn::apart_mtu).flatten()
    }

    fn apart_only(&self) -> bool {
        self.datagrams
    }

    fn send_apart(&self, frame: &[u8]) -> Result<bool, QuicError> {
        let now = Instant::now();
        self.with(|conn| conn.send_apart(frame, now))
            .unwrap_or(Err(QuicError::Closed))
    }

    // What waited beside the handshake is on no wait of the socket's, so its reader is told of it.
    fn session_established(&self) {
        let mut wire = self.shared.wire();
        let beside = wire
            .conns
            .get_mut(&self.handle)
            .is_some_and(Conn::establish);
        wire.woke |= beside;
        wire.wake_owner();
    }

    // The host's socket, which every connection over it shares with its listener: a wait on it
    // wakes for each.
    fn input_wait(&self) -> Option<WaitOn> {
        self.shared.socket.input_wait()
    }

    // What a call over another connection of the socket drove in for this one is not on the
    // socket any more: it is due at once, as is a timer of the endpoint's that came due.
    fn step_due_ms(&self) -> Option<u64> {
        let mut wire = self.shared.wire();
        if wire
            .conns
            .get(&self.handle)
            .is_some_and(|conn| conn.input || matches!(conn.state, State::Ended(_)))
        {
            return Some(0);
        }
        wire.next_timer().map(ms_until)
    }

    fn keeps_timer(&self) -> bool {
        true
    }

    fn ms_since_apart(&self) -> Option<u64> {
        let sent = self.peek(|conn| conn.apart_sent).flatten()?;
        Some(u64::try_from(sent.elapsed().as_millis()).unwrap_or(u64::MAX))
    }

    // The clock is read with the endpoint let go.
    fn expiry_left_ms(&self) -> Option<u64> {
        let (at_unix, wall) = self.peek(|conn| conn.expiry).flatten()?;
        Some(ms_until_unix(at_unix, wall))
    }

    // Input already read off the socket into the connection's streams answers at once.
    fn wait_readable(&self, timeout_ms: c_int) {
        let ready = self
            .reading(|conn| conn.input || matches!(conn.state, State::Ended(_)))
            .unwrap_or(true);
        if !ready {
            let timeout = Duration::from_millis(u64::try_from(timeout_ms).unwrap_or(0));
            self.shared.wait(timeout);
        }
    }

    // Room comes with what the peer sends back (its acknowledgements, its credit), so the wait for
    // it is a wait for the socket's input.
    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        let began = Instant::now();
        self.shared.wait(Duration::from_micros(timeout_us));
        drop(self.shared.driven(None));
        let took = u64::try_from(began.elapsed().as_micros()).unwrap_or(u64::MAX);
        (true, took)
    }

    fn try_read_by(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, QuicError> {
        let Some((read, ended, state)) = self.reading(|conn| {
            let (read, ended) = conn.read(buf);
            if read == 0 {
                conn.input = false;
            }
            (read, ended, conn.state)
        }) else {
            return Ok(Some(0));
        };
        match (read, ended, state) {
            (0, _, State::Ended(QuicError::Closed)) | (0, true, _) => Ok(Some(0)),
            (0, _, State::Ended(error)) => Err(error),
            (0, _, _) => Ok(None),
            (read, _, _) => Ok(Some(read)),
        }
    }

    fn connected(&mut self) -> Result<bool, QuicError> {
        match self.with(|conn| conn.state) {
            Some(State::Open) => Ok(true),
            Some(State::Handshaking) => Ok(false),
            Some(State::Ended(error)) => Err(error),
            None => Err(QuicError::Closed),
        }
    }

    // The sending half alone, as the stream socket's end is: each of this end's streams is
    // finished, so the peer reads every byte written on it and then the stream's end, and the
    // connection is closed when it is let go of (its drop), which the link's close puts off until
    // the peer has acknowledged it all (`Self::delivered`). Upstream closes the connection at once
    // (`io/zenoh-link-commons/src/quic/unicast.rs` @
    // `self.conn.close(quinn::VarInt::from_u32(0), &[0]);`), which drops what the peer has not
    // acknowledged; docs/upstream-parity.md section 7 holds the difference. A connection of
    // datagrams alone has no stream to finish, and ends at its drop.
    fn shutdown(&self) {
        self.with(Conn::finish_sending);
    }

    // Asked with the endpoint driven, so an acknowledgement that came is read; a connection the
    // endpoint no longer holds has nothing to deliver.
    fn delivered(&self) -> bool {
        self.with(Conn::delivered).unwrap_or(true)
    }
}

impl<U: DatagramSocket> Drop for QuicConnection<U> {
    // A connection let go is closed, and the close sent, before the endpoint forgets it.
    fn drop(&mut self) {
        let now = Instant::now();
        let mut wire = self.shared.wire();
        if let Some(conn) = wire.conns.get_mut(&self.handle) {
            conn.held = false;
            conn.conn
                .close(now, VarInt::from_u32(0), Bytes::from_static(&[0]));
        }
        wire.service(&self.shared.socket, now, self.handle, Some(self.handle));
    }
}

/// The accepting end of a `quic/` address: an endpoint over the socket bound there, which takes
/// every connection peers make to it and yields each once its handshake is done.
pub struct QuicListener<U: DatagramSocket> {
    shared: Arc<Shared<U>>,
}

impl<U: DatagramSocket> QuicListener<U> {
    /// The listener over `socket` that takes the connections `config` makes, of datagrams alone
    /// when `datagrams` says so, each closing when its client's chain expires on `expiry_clock`,
    /// when it is given one.
    pub(crate) fn new(
        socket: U,
        config: Arc<ServerConfig>,
        datagrams: bool,
        expiry_clock: Option<WallClock>,
    ) -> Self {
        let endpoint = Endpoint::new(
            Arc::new(EndpointConfig::default()),
            Some(config),
            false,
            None,
        );
        Self {
            shared: Arc::new(Shared {
                socket,
                wire: Mutex::new(Wire::new(endpoint, true, datagrams, expiry_clock)),
            }),
        }
    }
}

impl<U: DatagramSocket> StreamListen for QuicListener<U> {
    type Stream = QuicConnection<U>;

    fn local(&self) -> SocketAddr {
        self.shared.socket.local()
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.shared.socket.input_wait()
    }

    // A handshake under way, or one done and not taken yet, is the listener's work of its own,
    // which a call over any connection of the socket may move: asked at every step until it is
    // taken. With none, a wait on the socket finds the next connection's first datagram; one let
    // go of and closing is the endpoint's timers' (`Self::step_due_ms`).
    fn asked_when_ready(&self) -> bool {
        !self
            .shared
            .wire()
            .conns
            .values()
            .any(|conn| !conn.held && !conn.conn.is_closed())
    }

    fn wake_on_progress(&self, waker: &Waker) {
        self.shared.wire().waker = Some(waker.clone());
    }

    // A handshake under way sends its lost flight again when its timer comes due, which nothing on
    // the port wakes the owner for. A handshake a call over another connection of the socket drove
    // to its end waits to be taken, so the listener is due at once for it.
    fn step_due_ms(&self) -> Option<u64> {
        let mut wire = self.shared.wire();
        let done = wire.accepted.iter().any(|handle| {
            wire.conns
                .get(handle)
                .is_some_and(|conn| conn.state == State::Open)
        });
        if done {
            return Some(0);
        }
        wire.next_timer().map(ms_until)
    }

    // A connection that ended before it was taken is passed over.
    fn accept(&self, into: &mut Option<QuicConnection<U>>) -> Taken {
        let mut wire = self.shared.driven(None);
        while let Some(handle) = wire.accepted.pop_front() {
            let Some(conn) = wire.conns.get_mut(&handle) else {
                continue;
            };
            if conn.state != State::Open {
                continue;
            }
            conn.held = true;
            let peer = conn.conn.remote_address();
            let datagrams = conn.datagrams;
            *into = Some(QuicConnection {
                shared: Arc::clone(&self.shared),
                handle,
                local: self.shared.socket.local_toward(peer),
                peer,
                datagrams,
            });
            return Taken::Link;
        }
        Taken::Nothing
    }
}

impl<U: DatagramSocket> Drop for QuicListener<U> {
    // The connections taken stay; the endpoint takes no new one.
    fn drop(&mut self) {
        let mut wire = self.shared.wire();
        wire.listening = false;
        wire.endpoint.set_server_config(None);
    }
}

#[cfg(test)]
mod tests;
