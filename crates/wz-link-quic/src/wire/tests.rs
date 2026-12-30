// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A dial and a listener of one host meet over the loopback: two endpoints over two sockets of
//! this host, driven in turn by the calls a link makes.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

use quinn_proto::TransportConfig;
use rcgen::{
    BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose,
    SanType,
};
use wz_runtime_coop::quic_link::QuicOpen;
use wz_runtime_coop::session_drive::NoWaits;
use wz_runtime_coop::stream_link::DialPeer;
use wz_runtime_coop::udp_link::Received;
use wz_session_core::locator::{QuicCarriage, QuicStreamChoice, QuicStreams};
use wz_tls_rustls::{Clock, Identity, Roots, RustlsTrust, SharedIdentity, WALL_CLOCK};

use super::*;
use crate::{QuicHost, QuicTls, MIXED_RELIABILITY_MTU};

/// A socket of this host's, read without waiting.
struct Udp(UdpSocket);

impl DatagramSocket for Udp {
    type Error = ();
    type Carried = wz_runtime_coop::erased_socket::Present;
    type Net = ();
    type Waits = NoWaits;

    fn bind(_net: &(), at: SocketAddr) -> Result<Self, ()> {
        let socket = UdpSocket::bind(at).map_err(drop)?;
        socket.set_nonblocking(true).map_err(drop)?;
        Ok(Self(socket))
    }

    fn local(&self) -> SocketAddr {
        self.0.local_addr().expect("a bound socket")
    }

    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), ()> {
        self.0.send_to(bytes, to).map(drop).map_err(drop)
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        if timeout_ms > 0 {
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn times_out(&self) -> bool {
        false
    }

    fn recv_waiting_by(
        &self,
        right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, ()> {
        self.try_recv_by(right, buf)
    }

    fn try_recv_by(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, ()> {
        match self.0.recv_from(buf) {
            Ok((len, from)) => Ok(Some(Received::whole(len, from))),
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(None),
            Err(_) => Err(()),
        }
    }

    fn lost_cause_of(_: &()) -> Option<wz_session_core::link::LostCause> {
        None
    }

    fn lost_datagram(_: &()) -> Option<wz_runtime_coop::datagram_loss::DatagramLoss> {
        None
    }

    fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
        DatagramSocket::local(self)
    }

    fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
        false
    }
}

/// An authority, and the identity of a server it issued for `localhost` and 127.0.0.1.
struct Pki {
    roots: &'static Roots,
    server: SharedIdentity,
}

fn leak<T>(value: T) -> &'static T {
    Box::leak(Box::new(value))
}

impl Pki {
    fn new() -> Self {
        let ca_key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
        let mut params = CertificateParams::new(Vec::<String>::new()).expect("parameters");
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let ca = params.self_signed(&ca_key).expect("a root");
        let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
        let mut params = CertificateParams::new(vec![String::from("localhost")]).expect("params");
        params
            .subject_alt_names
            .push(SanType::IpAddress(Ipv4Addr::LOCALHOST.into()));
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        let cert = params.signed_by(&key, &ca, &ca_key).expect("a server");
        Self {
            roots: leak(Roots::of(Some(ca.pem().as_bytes())).expect("the roots")),
            server: Arc::new(
                Identity::from_pem(cert.pem().as_bytes(), key.serialize_pem().as_bytes())
                    .expect("the server's identity"),
            ),
        }
    }

    /// A host that dials with these roots and listens with this identity.
    fn host(&self) -> QuicHost<Udp> {
        host(Some(self.server.clone()), Some(self.roots))
    }
}

fn host(identity: Option<SharedIdentity>, roots: Option<&'static Roots>) -> QuicHost<Udp> {
    QuicHost::new((), tls(identity, roots))
}

/// The TLS of a host that listens with `identity` and dials with `roots`.
fn tls(identity: Option<SharedIdentity>, roots: Option<&'static Roots>) -> QuicTls {
    QuicTls::chain(RustlsTrust {
        identity,
        roots,
        mutual: false,
        verify_name: true,
        clock: WALL_CLOCK,
    })
    .expect("the host's TLS")
}

/// What the sockets of a [`Lossy`] host did: how many datagrams they sent and took in, and
/// whether the next one that comes in is lost, or told cut to the buffer.
#[derive(Default)]
struct Tally {
    sent: AtomicUsize,
    received: AtomicUsize,
    lose_next: AtomicBool,
    cut_next: AtomicBool,
}

impl Tally {
    fn sent(&self) -> usize {
        self.sent.load(Ordering::SeqCst)
    }

    fn received(&self) -> usize {
        self.received.load(Ordering::SeqCst)
    }
}

/// A socket of this host's that counts what it sends and takes in on its network's tally, and
/// loses a datagram that comes in when the tally says so.
struct Lossy {
    udp: Udp,
    tally: Arc<Tally>,
}

impl DatagramSocket for Lossy {
    type Error = ();
    type Carried = wz_runtime_coop::erased_socket::Present;
    type Net = Arc<Tally>;
    type Waits = NoWaits;

    fn bind(net: &Arc<Tally>, at: SocketAddr) -> Result<Self, ()> {
        Ok(Self {
            udp: Udp::bind(&(), at)?,
            tally: Arc::clone(net),
        })
    }

    fn local(&self) -> SocketAddr {
        self.udp.local()
    }

    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), ()> {
        self.tally.sent.fetch_add(1, Ordering::SeqCst);
        self.udp.send_to(to, bytes)
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        self.udp.wait_readable(timeout_ms);
    }

    fn times_out(&self) -> bool {
        false
    }

    fn recv_waiting_by(
        &self,
        right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, ()> {
        self.try_recv_by(right, buf)
    }

    fn try_recv_by(
        &self,
        mut right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, ()> {
        loop {
            let Some(received) = self.udp.try_recv_by(right.lend(), buf)? else {
                return Ok(None);
            };
            self.tally.received.fetch_add(1, Ordering::SeqCst);
            if self.tally.cut_next.swap(false, Ordering::SeqCst) {
                return Ok(Some(Received::cut_to(received.len, received.from)));
            }
            if !self.tally.lose_next.swap(false, Ordering::SeqCst) {
                return Ok(Some(received));
            }
        }
    }

    fn lost_cause_of(error: &()) -> Option<wz_session_core::link::LostCause> {
        Udp::lost_cause_of(error)
    }

    fn lost_datagram(error: &()) -> Option<wz_runtime_coop::datagram_loss::DatagramLoss> {
        Udp::lost_datagram(error)
    }

    fn local_toward(&self, peer: core::net::SocketAddr) -> core::net::SocketAddr {
        self.udp.local_toward(peer)
    }

    fn interfaces_of(&self, address: core::net::IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        self.udp.interfaces_of(address, each)
    }
}

/// A host of [`Lossy`] sockets counted on `tally`, which listens and dials as `pki`'s hosts do.
fn lossy_host(pki: &Pki, tally: &Arc<Tally>) -> QuicHost<Lossy> {
    QuicHost::new(
        Arc::clone(tally),
        tls(Some(pki.server.clone()), Some(pki.roots)),
    )
}

const LOOPBACK: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

/// `step` asked until it answers, within five seconds.
#[track_caller]
fn until<T>(mut step: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(answer) = step() {
            return answer;
        }
        assert!(Instant::now() < deadline, "no answer within the bound");
        thread::sleep(Duration::from_millis(1));
    }
}

/// The two ends of a connection `dialler` makes to a listener of `listener`, both carrying their
/// frames as `carriage` says.
fn meet(
    dialler: &QuicHost<Udp>,
    listener: &QuicHost<Udp>,
    carriage: impl Into<QuicCarriage>,
) -> (QuicConnection<Udp>, QuicConnection<Udp>, QuicListener<Udp>) {
    let carriage = carriage.into();
    let listening = listener
        .listen(LOOPBACK, carriage, "", None)
        .expect("a listener");
    meet_at(dialler, listening, carriage)
}

/// [`meet`] at a listener made already.
fn meet_at(
    dialler: &QuicHost<Udp>,
    listening: QuicListener<Udp>,
    carriage: QuicCarriage,
) -> (QuicConnection<Udp>, QuicConnection<Udp>, QuicListener<Udp>) {
    let met = connect_at(dialler, listening, carriage);
    for end in [&met.0, &met.1] {
        end.session_established();
    }
    met
}

/// [`meet_at`], the session over the connection not established yet on either end.
fn connect_at(
    dialler: &QuicHost<Udp>,
    listening: QuicListener<Udp>,
    carriage: QuicCarriage,
) -> (QuicConnection<Udp>, QuicConnection<Udp>, QuicListener<Udp>) {
    let dial = dialler
        .dial(listening.local(), carriage, DialPeer::NONE)
        .expect("a dial");
    connected(dial, listening)
}

/// The two ends of the connection `dial` makes to `listening`, once its handshake is done.
fn connected(
    mut dial: QuicConnection<Udp>,
    listening: QuicListener<Udp>,
) -> (QuicConnection<Udp>, QuicConnection<Udp>, QuicListener<Udp>) {
    let mut accepted = None;
    until(|| {
        if accepted.is_none() {
            accepted = listening.accepted().expect("a sound listener");
        }
        match dial.connected() {
            Ok(true) => accepted.is_some().then_some(()),
            Ok(false) => None,
            Err(error) => panic!("the handshake failed: {error:?}"),
        }
    });
    (dial, accepted.expect("accepted"), listening)
}

/// A frame as a link writes it: its length, little-endian, then its bytes.
fn frame(body: &[u8]) -> Vec<u8> {
    let mut framed = u16::try_from(body.len())
        .expect("a frame's length")
        .to_le_bytes()
        .to_vec();
    framed.extend_from_slice(body);
    framed
}

/// Write all of `bytes` at `lane`.
fn write_all(end: &QuicConnection<Udp>, bytes: &[u8], lane: Priority) {
    let mut rest = bytes;
    until(|| {
        let taken = end.write_lane(rest, lane).expect("an open connection");
        rest = &rest[taken..];
        rest.is_empty().then_some(())
    });
}

/// Read from `end` until `len` bytes came, the writer `other` driven between reads.
fn read(end: &mut QuicConnection<Udp>, other: &mut QuicConnection<Udp>, len: usize) -> Vec<u8> {
    let mut got = Vec::new();
    let mut buf = [0u8; 7];
    until(|| {
        while let Some(read) = end.try_read(&mut buf).expect("an open connection") {
            assert_ne!(read, 0, "the stream did not end");
            got.extend_from_slice(&buf[..read]);
        }
        let _ = other.try_read(&mut []);
        (got.len() >= len).then_some(())
    });
    got
}

/// What a connection negotiated and holds: whether it carries a stream per priority, and how many
/// of the peer's own streams it reads.
fn streams_of(end: &QuicConnection<Udp>) -> (bool, usize) {
    end.with(|conn| (conn.multistream, conn.peer_uni.len()))
        .expect("a held connection")
}

/// A dial that leaves a stream per priority to the listener gets one: each frame goes on the
/// stream of its priority, `Control` on the bidirectional one, and the listener reads every frame
/// whole, each before the next begins, through a buffer shorter than one. Turned red by a read
/// that interleaves two streams' bytes, a frame written on the stream of another priority, or a
/// protocol the two do not agree on.
#[test]
fn frames_cross_on_the_stream_of_their_priority_and_are_read_whole() {
    let pki = Pki::new();
    let host = pki.host();
    let (mut dial, mut accepted, _listening) = meet(&host, &host, QuicStreams::DEFAULT);
    let control = frame(b"the control frame");
    let data = frame(b"a data frame, longer than the reader's buffer");
    write_all(&dial, &data, Priority::Data);
    write_all(&dial, &control, Priority::Control);
    let got = read(&mut accepted, &mut dial, control.len() + data.len());
    let control_first = [control.as_slice(), data.as_slice()].concat();
    let data_first = [data.as_slice(), control.as_slice()].concat();
    assert!(got == control_first || got == data_first, "{got:?}");
    assert_eq!(streams_of(&dial), (true, 0));
    let (multistream, peer_uni) = streams_of(&accepted);
    assert!(multistream);
    assert!(
        peer_uni >= usize::from(Priority::Data as u8),
        "the dialler's data stream"
    );
    // And back: the listener writes on the stream the dialler opened.
    let reply = frame(b"the reply");
    write_all(&accepted, &reply, Priority::Control);
    assert_eq!(read(&mut dial, &mut accepted, reply.len()), reply);
}

/// A dial that turns a stream per priority off agrees on one stream, and every priority's frame
/// crosses on it. Turned red by a link that writes on a stream the protocol did not open.
#[test]
fn a_dial_of_one_stream_carries_every_priority_on_it() {
    let pki = Pki::new();
    let host = pki.host();
    let one = QuicStreams {
        multistream: QuicStreamChoice::Disabled,
        mixed_rel: QuicStreamChoice::Disabled,
    };
    let (mut dial, mut accepted, _listening) = meet(&host, &host, one);
    let data = frame(b"data on the one stream");
    write_all(&dial, &data, Priority::Data);
    assert_eq!(read(&mut accepted, &mut dial, data.len()), data);
    assert_eq!(streams_of(&dial), (false, 0));
    assert_eq!(streams_of(&accepted), (false, 0));
    assert_eq!(dial.apart_mtu(), None, "no datagram companion");
    assert_eq!(accepted.apart_mtu(), None);
}

/// Two ends that agree on the datagram companion carry a best-effort batch on a datagram of its
/// own, and the reader gives it as a frame behind the length it came without; a batch past the
/// companion's size is not taken. Turned red by a companion neither end reports, a datagram read
/// without its length, or one sent past the size both ends batch to.
#[test]
fn a_best_effort_batch_crosses_on_a_datagram_and_is_read_behind_its_length() {
    let pki = Pki::new();
    let host = pki.host();
    let mixed = QuicStreams {
        multistream: QuicStreamChoice::Auto,
        mixed_rel: QuicStreamChoice::Enabled,
    };
    let (mut dial, mut accepted, _listening) = meet(&host, &host, mixed);
    assert_eq!(dial.apart_mtu(), Some(MIXED_RELIABILITY_MTU));
    assert_eq!(accepted.apart_mtu(), Some(MIXED_RELIABILITY_MTU));
    assert!(streams_of(&dial).0, "zenoh-ms-mr carries both");
    assert_eq!(dial.ms_since_apart(), None);
    let batch = b"a best-effort batch, longer than the reader's buffer";
    assert_eq!(dial.send_apart(batch), Ok(true));
    assert!(dial.ms_since_apart().is_some());
    assert_eq!(
        read(&mut accepted, &mut dial, batch.len() + 2),
        frame(batch)
    );
    let past = vec![0u8; MIXED_RELIABILITY_MTU + 1];
    assert_eq!(dial.send_apart(&past), Ok(false));
    // And back, the listener's end sending apart as well.
    assert_eq!(accepted.send_apart(b"back"), Ok(true));
    assert_eq!(read(&mut dial, &mut accepted, 6), frame(b"back"));
}

/// What the peer sends beside the control stream is not read before the session over the connection
/// is established, though it came first: the handshake is on that stream, and a session that reads
/// anything else during it ends. Then all of it is read, the reader due at once and its owner
/// woken, since no wait on the socket finds what was taken off it already. Turned red by a read that
/// takes another stream (`Conn::read_order`) or a datagram (`Conn::next_datagram`) from the start,
/// or an establishment that tells the reader nothing (`Conn::establish`).
#[test]
fn what_comes_beside_the_control_stream_is_read_once_the_session_is_established() {
    let pki = Pki::new();
    let mut host = pki.host();
    let wakes = Arc::new(Wakes::default());
    host.wake_on_progress(&Waker::from(Arc::clone(&wakes)));
    let carriage = QuicCarriage::from(QuicStreams {
        multistream: QuicStreamChoice::Auto,
        mixed_rel: QuicStreamChoice::Enabled,
    });
    let listening = host
        .listen(LOOPBACK, carriage, "", None)
        .expect("a listener");
    let (mut dial, mut accepted, _listening) = connect_at(&host, listening, carriage);
    let opening = frame(b"opens the stream");
    write_all(&dial, &opening, Priority::Control);
    assert_eq!(read(&mut accepted, &mut dial, opening.len()), opening);

    let data = frame(b"on a priority's stream");
    write_all(&accepted, &data, Priority::Data);
    assert_eq!(accepted.send_apart(b"apart"), Ok(true));
    // Both came, and the dialler's reads until now found nothing of them.
    until(|| {
        let came = dial.with(|conn| {
            let stream = !conn.peer_uni.is_empty();
            stream && conn.conn.stats().frame_rx.datagram > 0
        });
        (came == Some(true)).then_some(())
    });
    assert_eq!(dial.try_read(&mut [0u8; 8]), Ok(None));
    assert_ne!(dial.step_due_ms(), Some(0), "nothing is due to be read");

    let control = frame(b"the handshake's last");
    write_all(&accepted, &control, Priority::Control);
    assert_eq!(read(&mut dial, &mut accepted, control.len()), control);

    let woken = wakes.0.load(Ordering::SeqCst);
    dial.session_established();
    assert_eq!(dial.step_due_ms(), Some(0), "what waited is due");
    assert!(wakes.0.load(Ordering::SeqCst) > woken, "the owner is woken");
    let apart = frame(b"apart");
    let waited = read(&mut dial, &mut accepted, data.len() + apart.len());
    assert_eq!(waited, [data.as_slice(), apart.as_slice()].concat());
}

/// The application protocol a connection's handshake agreed on.
fn protocol_of(end: &QuicConnection<Udp>) -> Option<Vec<u8>> {
    end.with(|conn| {
        conn.conn
            .crypto_session()
            .handshake_data()
            .and_then(|data| data.downcast::<HandshakeData>().ok())
            .and_then(|data| data.protocol)
    })
    .flatten()
}

/// Two ends of a connection of datagrams alone agree on the legacy protocol, open no stream, and
/// carry each frame whole on a datagram of its own, read behind the length it came without, at
/// the bound each read once its handshake was done; a frame past that bound is not taken, and a
/// stream write takes nothing. Turned red by a connection of datagrams that opens a stream, offers
/// a streamed protocol, reports no bound or one other than the one it read, or reads a datagram
/// without its length.
#[test]
fn frames_cross_as_datagrams_on_a_connection_of_datagrams_alone() {
    let pki = Pki::new();
    let host = pki.host();
    let (mut dial, mut accepted, _listening) = meet(&host, &host, QuicCarriage::Datagrams);
    for end in [&dial, &accepted] {
        assert_eq!(protocol_of(end).as_deref(), Some(b"hq-29".as_slice()));
        assert!(end.apart_only());
        assert!(matches!(
            end.ends(),
            StreamEnds::Quic {
                datagrams: true,
                ..
            }
        ));
        assert_eq!(streams_of(end), (false, 0));
        assert_eq!(end.with(|conn| conn.bi), Some(None), "no stream opened");
        let mtu = end
            .apart_mtu()
            .expect("the bound of the connection's datagrams");
        assert_eq!(end.with(|conn| conn.datagram_mtu), Some(Some(mtu)));
        assert!((1_000..=usize::from(u16::MAX)).contains(&mtu), "{mtu}");
    }
    assert_eq!(dial.write_lane(b"on a stream", Priority::Control), Ok(0));
    assert_eq!(dial.ms_since_apart(), None);
    let control = b"a frame of the handshake, longer than the reader's buffer";
    assert_eq!(dial.send_apart(control), Ok(true));
    assert!(dial.ms_since_apart().is_some());
    assert_eq!(
        read(&mut accepted, &mut dial, control.len() + 2),
        frame(control)
    );
    let mtu = dial.apart_mtu().expect("a bound");
    let widest = vec![7u8; mtu];
    assert_eq!(dial.send_apart(&widest), Ok(true), "as long as the bound");
    assert_eq!(read(&mut accepted, &mut dial, mtu + 2), frame(&widest));
    assert_eq!(dial.send_apart(&vec![0u8; mtu + 1]), Ok(false));
    // And back, the listener's end sending as well.
    assert_eq!(accepted.send_apart(b"back"), Ok(true));
    assert_eq!(read(&mut dial, &mut accepted, 6), frame(b"back"));
}

/// The payload an endpoint assumes of its path bounds the datagrams of its own end from the first:
/// a dial and a listener that state one each start past the bound of an end that states none (the
/// CONTROL), whichever end that is, and a frame that long crosses; a value no link reads refuses
/// the dial and the listener alike. Turned red by an endpoint's text not read for its link
/// (`transport`), or one end's read for the other.
#[test]
fn an_endpoints_assumed_payload_bounds_its_own_datagrams() {
    const STATED: &str = "quic/127.0.0.1:0?rel=0#initial_mtu=1400";
    let pki = Pki::new();
    let host = pki.host();
    let met = |dialled: &str, listened: &str| {
        let listening = host.listen(LOOPBACK, QuicCarriage::Datagrams, listened, None);
        let listening = listening.expect("a listener");
        let dial = host.dial(
            listening.local(),
            QuicCarriage::Datagrams,
            DialPeer::of(dialled),
        );
        connected(dial.expect("a dial"), listening)
    };
    let bounds = |met: &(QuicConnection<Udp>, QuicConnection<Udp>, QuicListener<Udp>)| {
        [&met.0, &met.1].map(|end| end.with(|conn| conn.datagram_mtu).flatten())
    };
    let [bare, _] = bounds(&met("", ""));
    let bare = bare.expect("a bound");
    let stated = Some(bare + 200);
    assert_eq!(bounds(&met("", "")), [Some(bare); 2], "CONTROL");
    assert_eq!(bounds(&met(STATED, "")), [stated, Some(bare)]);
    assert_eq!(bounds(&met("", STATED)), [Some(bare), stated]);

    let mut both = met(STATED, STATED);
    let widest = vec![7u8; bare + 200];
    assert_eq!(both.0.send_apart(&widest), Ok(true));
    assert_eq!(
        read(&mut both.1, &mut both.0, widest.len() + 2),
        frame(&widest)
    );

    let refused = "quic/127.0.0.1:0?rel=0#initial_mtu=wide";
    assert!(host
        .listen(LOOPBACK, QuicCarriage::Datagrams, refused, None)
        .is_err());
    let peer = DialPeer::of(refused);
    assert!(host
        .dial(both.2.local(), QuicCarriage::Datagrams, peer)
        .is_err());
}

/// A dial of datagrams offers the legacy protocol alone, so a listener whose streams leave it
/// out refuses the handshake; the same dial reaches a listener of datagrams, the CONTROL. Turned
/// red by a dial of datagrams that offers a streamed protocol.
#[test]
fn a_dial_of_datagrams_is_refused_by_a_listener_that_offers_no_legacy_protocol() {
    let pki = Pki::new();
    let host = pki.host();
    let streamed = QuicStreams {
        multistream: QuicStreamChoice::Enabled,
        mixed_rel: QuicStreamChoice::Disabled,
    };
    let listening = host
        .listen(LOOPBACK, streamed.into(), "", None)
        .expect("a listener");
    let mut dial = host
        .dial(listening.local(), QuicCarriage::Datagrams, DialPeer::NONE)
        .expect("a dial");
    until(|| {
        assert!(listening.accepted().expect("a sound listener").is_none());
        match dial.connected() {
            Ok(false) => None,
            Ok(true) => panic!("a handshake with no protocol both offer"),
            Err(_) => Some(()),
        }
    });
    let (dial, _accepted, _listening) = meet(&host, &host, QuicCarriage::Datagrams);
    assert!(dial.apart_only(), "CONTROL: a listener of datagrams");
}

/// A connection is due at once while the endpoint holds input for it that no read has taken,
/// which a wait on the socket would not see, and otherwise at its next timer. Turned red by a
/// connection whose owner sleeps past what a call over the shared socket drove in.
#[test]
fn a_connection_is_due_at_once_for_input_the_endpoint_holds() {
    let pki = Pki::new();
    let host = pki.host();
    let (mut dial, mut accepted, listening) = meet(&host, &host, QuicStreams::DEFAULT);
    assert_eq!(accepted.try_read(&mut [0u8; 8]), Ok(None));
    assert_ne!(accepted.step_due_ms(), Some(0), "CONTROL: nothing held");
    let sent = frame(b"driven in by a call that reads nothing");
    write_all(&dial, &sent, Priority::Control);
    // The listener's calls drive the endpoint the accepted end shares with it.
    until(|| {
        assert!(listening.accepted().expect("a sound listener").is_none());
        (accepted.step_due_ms() == Some(0)).then_some(())
    });
    assert_eq!(read(&mut accepted, &mut dial, sent.len()), sent);
    let due = accepted
        .step_due_ms()
        .expect("an open connection keeps a timer");
    assert!(due <= 30_000, "no later than the idle timeout: {due}");
}

/// An end that shuts its sending half down is read by the other as every byte it wrote before,
/// then the end of the stream, while the connection stands: the shutdown finishes the end's
/// streams and closes nothing. The dialer writes first, as its handshake does, so the accepted end
/// holds the stream it answers on. Turned red by a shutdown that closes the connection (the frame
/// written before it may be lost, and the peer reads a close, not the stream's end), or one the
/// peer never reads.
#[test]
fn a_shutdown_is_read_after_every_byte_written_before_it() {
    let pki = Pki::new();
    let host = pki.host();
    let (mut dial, mut accepted, _listening) = meet(&host, &host, QuicStreams::DEFAULT);
    let opening = frame(b"the dialer's first frame");
    write_all(&dial, &opening, Priority::Control);
    assert_eq!(read(&mut accepted, &mut dial, opening.len()), opening);
    let last = frame(b"written before the end");
    write_all(&accepted, &last, Priority::Control);
    accepted.shutdown();
    let mut got = Vec::new();
    let mut buf = [0u8; 8];
    until(|| match dial.try_read(&mut buf) {
        Ok(Some(0)) => Some(()),
        Ok(Some(read)) => {
            got.extend_from_slice(&buf[..read]);
            None
        }
        Ok(None) => {
            let _ = accepted.try_read(&mut []);
            None
        }
        other => panic!("the end of the stream, not {other:?}"),
    });
    assert_eq!(got, last, "every byte written before the end");
    assert!(
        accepted
            .peek(|conn| conn.state == State::Open)
            .unwrap_or(false),
        "the connection stands"
    );
}

/// A fresh connection whose accepted end, once it read the dialer's first frame, wrote `written`
/// and ended its sending half; the listener is kept, and driven by nothing.
fn shut_after(
    host: &QuicHost<Udp>,
    written: &[u8],
) -> (QuicConnection<Udp>, QuicConnection<Udp>, QuicListener<Udp>) {
    let (mut dial, mut accepted, listening) = meet(host, host, QuicStreams::DEFAULT);
    let opening = frame(b"the dialer's first frame");
    write_all(&dial, &opening, Priority::Control);
    assert_eq!(read(&mut accepted, &mut dial, opening.len()), opening);
    write_all(&accepted, written, Priority::Control);
    accepted.shutdown();
    (dial, accepted, listening)
}

/// Everything `end` holds to read now, added to `got`, each read driving its endpoint.
fn read_out(end: &mut QuicConnection<Udp>, got: &mut Vec<u8>) {
    let mut buf = [0u8; 4096];
    while let Ok(Some(read)) = end.try_read(&mut buf) {
        if read == 0 {
            break;
        }
        got.extend_from_slice(&buf[..read]);
    }
}

/// The two ends of a connection `dialler` makes to `listening`, the dialer's holding `sent`, which
/// the accepted end wrote and the dialer's reads have not taken.
fn holding(
    dialler: &QuicHost<Udp>,
    listening: QuicListener<Udp>,
    carriage: QuicCarriage,
    sent: &[u8],
) -> (QuicConnection<Udp>, QuicConnection<Udp>, QuicListener<Udp>) {
    let (mut dial, mut accepted, listening) = meet_at(dialler, listening, carriage);
    let opening = frame(b"opens the stream");
    write_all(&dial, &opening, Priority::Control);
    assert_eq!(read(&mut accepted, &mut dial, opening.len()), opening);
    write_all(&accepted, sent, Priority::Control);
    until(|| {
        dial.with(|_| ());
        (dial.step_due_ms() == Some(0)).then_some(())
    });
    (dial, accepted, listening)
}

/// A datagram no peer takes ends the connection it was sent on: its reads give what the peer sent
/// before and then the failure, and the owner is woken for them, as no wait on the socket finds it.
/// The peer agreed on the companion and takes no datagram. CONTROL: the connection itself stands.
/// Turned red by a failed send that leaves the reads waiting on a connection this end writes
/// nothing more to (`Conn::give_up` not reached from `Conn::send_apart`), or wakes no one.
#[test]
fn a_datagram_the_peer_never_takes_ends_the_connection_behind_what_it_sent() {
    let pki = Pki::new();
    let mut dialler = pki.host();
    let wakes = Arc::new(Wakes::default());
    dialler.wake_on_progress(&Waker::from(Arc::clone(&wakes)));
    let carriage = QuicCarriage::from(QuicStreams {
        multistream: QuicStreamChoice::Auto,
        mixed_rel: QuicStreamChoice::Enabled,
    });
    let listener = tls(Some(pki.server.clone()), Some(pki.roots));
    let mut config = ServerConfig::clone(
        &crate::server_config(
            listener.server().expect("a server"),
            crate::transport(carriage, "").expect("no key is stated"),
            carriage,
        )
        .expect("a config"),
    );
    let mut takes_none = TransportConfig::default();
    takes_none.datagram_receive_buffer_size(None);
    config.transport_config(Arc::new(takes_none));
    let socket = Udp::bind(&(), LOOPBACK).expect("a socket");
    let listening = QuicListener::new(socket, Arc::new(config), false, None);
    let sent = frame(b"sent before");
    let (mut dial, _accepted, _listening) = holding(&dialler, listening, carriage, &sent);
    let woken = wakes.0.load(Ordering::SeqCst);
    assert_eq!(dial.send_apart(b"never taken"), Err(QuicError::Protocol));
    assert!(wakes.0.load(Ordering::SeqCst) > woken, "the owner is woken");
    assert_eq!(
        dial.peek(|conn| conn.conn.is_closed()),
        Some(false),
        "CONTROL: the connection stands"
    );
    let mut got = Vec::new();
    read_out(&mut dial, &mut got);
    assert_eq!(got, sent);
    assert_eq!(dial.try_read(&mut [0u8; 8]), Err(QuicError::Protocol));
}

/// A stream its peer stopped reading ends the connection at the next write on it: its reads give
/// what the peer sent before and then the end. CONTROL: the connection itself stands. Turned red
/// by a stopped stream that fails the write alone (`Conn::give_up` not reached from `Conn::write`).
#[test]
fn a_stream_the_peer_stopped_ends_the_connection_behind_what_it_sent() {
    let pki = Pki::new();
    let host = pki.host();
    let carriage = QuicCarriage::from(QuicStreams::DEFAULT);
    let listening = host
        .listen(LOOPBACK, carriage, "", None)
        .expect("a listener");
    let sent = frame(b"sent before");
    let (mut dial, accepted, _listening) = holding(&host, listening, carriage, &sent);
    accepted.with(|conn| {
        let stream = conn.bi.expect("the dialer's stream");
        conn.conn
            .recv_stream(stream)
            .stop(VarInt::from_u32(0))
            .expect("a stream read until now");
    });
    let failed = until(|| dial.write_lane(b"more", Priority::Control).err());
    assert_eq!(failed, QuicError::Closed);
    assert_eq!(
        dial.peek(|conn| conn.conn.is_closed()),
        Some(false),
        "CONTROL: the connection stands"
    );
    let mut got = Vec::new();
    read_out(&mut dial, &mut got);
    assert_eq!(got, sent);
    assert_eq!(dial.try_read(&mut [0u8; 8]), Ok(Some(0)));
}

/// A write on a stream this end finished is refused and the connection stands, so what the stream
/// holds is still delivered (`Conn::delivered`). Turned red by every refused write ending the
/// connection.
#[test]
fn a_write_after_the_shutdown_is_refused_and_the_connection_stands() {
    let pki = Pki::new();
    let host = pki.host();
    let (dial, _accepted, _listening) = meet(&host, &host, QuicStreams::DEFAULT);
    write_all(&dial, &frame(b"the last"), Priority::Control);
    dial.shutdown();
    assert_eq!(
        dial.write_lane(b"late", Priority::Control),
        Err(QuicError::Closed)
    );
    assert!(!ended(&dial));
}

/// Whether `end`'s connection ended: closed by its peer, or forgotten by its endpoint.
fn ended(end: &QuicConnection<Udp>) -> bool {
    end.peek(|conn| matches!(conn.state, State::Ended(_)))
        .unwrap_or(true)
}

/// A connection let go of with its congestion window full of what its peer has not acknowledged
/// loses the rest, and does not even close: quinn's close does not deliver unacknowledged data,
/// and the packet that carries it is held behind that window like the data, so the peer is left
/// to its idle timeout. One let go of once its peer acknowledged everything it wrote before its
/// shutdown (`StreamSocket::delivered`), as the link's close waits for (`StreamFlow::close_turn`),
/// is read whole and closed at once. The CONTROL is the end let go of at once, the dialer
/// acknowledging nothing meanwhile. Turned red by a delivery read before the peer acknowledged
/// the last byte (`Conn::delivered`), or by a close held after it.
#[test]
fn an_end_let_go_once_delivered_is_read_whole_then_closed_at_once() {
    let pki = Pki::new();
    let host = pki.host();
    let written: Vec<u8> = (0..8u8).flat_map(|at| frame(&[at; 32 * 1024])).collect();
    {
        let (mut dial, mut accepted, _listening) = shut_after(&host, &written);
        // The accepted end alone driven, long enough for its pacing to let its whole window go.
        let began = Instant::now();
        while began.elapsed() < Duration::from_millis(50) {
            let _ = accepted.try_read(&mut []);
            thread::sleep(Duration::from_millis(1));
        }
        assert!(
            !accepted.delivered(),
            "CONTROL: the dialer acknowledged nothing"
        );
        drop(accepted);
        let mut got = Vec::new();
        let began = Instant::now();
        while began.elapsed() < Duration::from_millis(500) {
            read_out(&mut dial, &mut got);
            thread::sleep(Duration::from_millis(1));
        }
        assert!(
            got.len() < written.len(),
            "CONTROL: what was not acknowledged is lost ({} of {} read)",
            got.len(),
            written.len()
        );
        assert!(
            !ended(&dial),
            "CONTROL: the close was held behind the window, leaving the dialer open"
        );
    }
    let (mut dial, accepted, _listening) = shut_after(&host, &written);
    assert!(!accepted.delivered(), "nothing acknowledged yet");
    let mut got = Vec::new();
    until(|| {
        read_out(&mut dial, &mut got);
        accepted.delivered().then_some(())
    });
    drop(accepted);
    until(|| {
        read_out(&mut dial, &mut got);
        ended(&dial).then_some(())
    });
    assert_eq!(got.len(), written.len(), "every byte read");
    assert!(got == written, "in the order written");
}

/// A listener whose first answer the dialler lost sends it again when its endpoint's timer comes
/// due, with nothing come in on its port meanwhile, and reports that timer as when it is next to
/// be asked, so an owner that waits on the port wakes for it; the handshake ends on the flight
/// sent again. Turned red by a listener that reports no timer (its owner would wait for input
/// the dialler never sends), or one whose ask runs no timer that came due.
#[test]
fn a_listener_sends_its_lost_answer_again_when_its_timer_comes_due() {
    answer_sent_again_when_its_first_datagram_is(|tally| &tally.lose_next);
}

/// A datagram the dialler's socket tells cut is handed to the connection no more than a lost one
/// is: the listener sends its answer again on its timer as it does for a lost one. Turned red by
/// a drive that hands a cut datagram in, which lets the handshake go on with nothing sent again
/// and the dialler's reply coming in on the port.
#[test]
fn a_datagram_told_cut_is_lost_to_the_connection() {
    answer_sent_again_when_its_first_datagram_is(|tally| &tally.cut_next);
}

/// The listener's answer, whose first datagram the dialler's socket spoils by the flag `spoiled`
/// names, is sent again when the listener's timer comes due, with nothing come in on its port
/// meanwhile, and the handshake ends on the flight sent again.
fn answer_sent_again_when_its_first_datagram_is(spoiled: fn(&Tally) -> &AtomicBool) {
    let pki = Pki::new();
    let (server, client) = (Arc::new(Tally::default()), Arc::new(Tally::default()));
    let (listener, dialler) = (lossy_host(&pki, &server), lossy_host(&pki, &client));
    let listening = listener
        .listen(LOOPBACK, QuicStreams::DEFAULT.into(), "", None)
        .expect("a listener");
    assert_eq!(
        listening.step_due_ms(),
        None,
        "CONTROL: no handshake, no timer"
    );
    spoiled(&client).store(true, Ordering::SeqCst);
    let mut dial = dialler
        .dial(
            listening.local(),
            QuicStreams::DEFAULT.into(),
            DialPeer::NONE,
        )
        .expect("a dial");
    // The listener takes the dial's first flight and answers it, and the dialler loses the first
    // datagram of the answer.
    until(|| {
        assert!(listening.accepted().expect("a sound listener").is_none());
        (server.sent() > 0).then_some(())
    });
    until(|| {
        assert_eq!(dial.connected(), Ok(false));
        (!spoiled(&client).load(Ordering::SeqCst)).then_some(())
    });
    // What the dialler sent back, if anything, is taken in before the count.
    assert!(listening.accepted().expect("a sound listener").is_none());
    let (sent, received) = (server.sent(), server.received());
    until(|| {
        let due = listening
            .step_due_ms()
            .expect("the timer of the handshake under way");
        thread::sleep(Duration::from_millis(due));
        assert!(listening.accepted().expect("a sound listener").is_none());
        assert_eq!(server.received(), received, "nothing came in on the port");
        (server.sent() > sent).then_some(())
    });
    let _accepted = until(|| {
        let _ = dial.connected();
        listening.accepted().expect("a sound listener")
    });
    assert_eq!(dial.connected(), Ok(true));
}

/// A handshake that a call over another connection of the listener's socket drove to its end makes
/// the listener due at once, as nothing more comes in on the port for it. Turned red by a listener
/// that reports only its timers while a connection waits to be taken.
#[test]
fn a_listener_is_due_at_once_for_a_connection_another_call_drove_in() {
    let pki = Pki::new();
    let host = pki.host();
    let (_dial, mut accepted, listening) = meet(&host, &host, QuicStreams::DEFAULT);
    assert_ne!(listening.step_due_ms(), Some(0), "CONTROL: nothing to take");
    let mut second = host
        .dial(
            listening.local(),
            QuicStreams::DEFAULT.into(),
            DialPeer::NONE,
        )
        .expect("a dial");
    // The accepted end's reads drive the endpoint it shares with the listener.
    until(|| {
        let _ = second.connected();
        assert_eq!(accepted.try_read(&mut [0u8; 8]), Ok(None));
        (listening.step_due_ms() == Some(0)).then_some(())
    });
    assert!(listening.accepted().expect("a sound listener").is_some());
}

/// A waker that counts its wakes.
#[derive(Default)]
struct Wakes(AtomicUsize);

impl std::task::Wake for Wakes {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// A listener given a waker wakes it when a call over another connection of its socket drives a
/// new connection's handshake on, and while that connection waits to be taken it answers that it
/// is asked at every step; once taken, again only when a wait finds it ready. CONTROL: with no
/// connection under way it is asked when ready. Turned red by a listener that wakes no one for a
/// connection that came or ended its handshake (`Wire::woke` unset in `Wire::receive` or on
/// `Event::Connected`), or one that answers it is asked when ready with a connection under way.
/// A connection taken and let go of again is the endpoint's to close, and leaves the listener
/// asked when ready.
#[test]
fn a_listener_wakes_its_owner_for_a_connection_another_call_drove_in() {
    let pki = Pki::new();
    let host = pki.host();
    let (_dial, mut accepted, listening) = meet(&host, &host, QuicStreams::DEFAULT);
    let wakes = Arc::new(Wakes::default());
    listening.wake_on_progress(&Waker::from(Arc::clone(&wakes)));
    assert!(listening.asked_when_ready(), "CONTROL: nothing under way");
    let mut second = host
        .dial(
            listening.local(),
            QuicStreams::DEFAULT.into(),
            DialPeer::NONE,
        )
        .expect("a dial");
    // The accepted end's reads drive the endpoint it shares with the listener.
    until(|| {
        let _ = second.connected();
        assert_eq!(accepted.try_read(&mut [0u8; 8]), Ok(None));
        (listening.step_due_ms() == Some(0)).then_some(())
    });
    assert!(
        wakes.0.load(Ordering::SeqCst) > 0,
        "the listener's owner was woken"
    );
    assert!(
        !listening.asked_when_ready(),
        "a connection waiting to be taken is asked at every step"
    );
    let taken = listening
        .accepted()
        .expect("a sound listener")
        .expect("the connection waiting");
    assert!(
        listening.asked_when_ready(),
        "taken, asked when ready again"
    );
    drop(taken);
    assert!(
        listening.asked_when_ready(),
        "a connection let go of is closing, not under way"
    );
}

/// A taken connection's input that a call other than its read drove in (the listener's ask, a
/// write over another connection) wakes the listener's owner, as no wait on the socket finds it
/// there; input its own read drives in wakes no one. CONTROL: the connection's own read. Turned
/// red by a drive that wakes no one for a taken connection's input (`Wire::woke` unset on
/// `Event::Stream`), or one that wakes the owner for what the connection's own read took.
#[test]
fn a_listener_wakes_its_owner_for_input_another_call_took_off_a_taken_connection() {
    let pki = Pki::new();
    let host = pki.host();
    let (mut dial, mut accepted, listening) = meet(&host, &host, QuicStreams::DEFAULT);
    let wakes = Arc::new(Wakes::default());
    listening.wake_on_progress(&Waker::from(Arc::clone(&wakes)));
    let sent = frame(b"read by the connection's own read");
    write_all(&dial, &sent, Priority::Control);
    assert_eq!(read(&mut accepted, &mut dial, sent.len()), sent);
    assert_eq!(
        wakes.0.load(Ordering::SeqCst),
        0,
        "CONTROL: the connection's own read"
    );
    let sent = frame(b"driven in by a call that reads nothing");
    write_all(&dial, &sent, Priority::Control);
    until(|| {
        assert!(listening.accepted().expect("a sound listener").is_none());
        (accepted.step_due_ms() == Some(0)).then_some(())
    });
    assert!(
        wakes.0.load(Ordering::SeqCst) > 0,
        "the listener's owner was woken"
    );
    assert_eq!(read(&mut accepted, &mut dial, sent.len()), sent);
}

/// A dialled connection whose host was given a waker wakes it for input a call other than its
/// read (a write) took off its socket, as no wait on the socket finds it there; input its own
/// read takes wakes no one. CONTROL: the connection's own read. Turned red by a host that hands
/// its dials no waker (`QuicHost::wake_on_progress` keeping none, or `QuicConnection::dial`
/// leaving `Wire::waker` unset).
#[test]
fn a_dial_wakes_its_hosts_owner_for_input_a_write_took() {
    let pki = Pki::new();
    let mut dialler = pki.host();
    let wakes = Arc::new(Wakes::default());
    dialler.wake_on_progress(&Waker::from(Arc::clone(&wakes)));
    let listener = pki.host();
    let (mut dial, mut accepted, _listening) = meet(&dialler, &listener, QuicStreams::DEFAULT);
    // The dial opens the stream the accepted end answers on.
    let opening = frame(b"opens the stream");
    write_all(&dial, &opening, Priority::Control);
    assert_eq!(read(&mut accepted, &mut dial, opening.len()), opening);
    let sent = frame(b"read by the connection's own read");
    write_all(&accepted, &sent, Priority::Control);
    assert_eq!(read(&mut dial, &mut accepted, sent.len()), sent);
    assert_eq!(
        wakes.0.load(Ordering::SeqCst),
        0,
        "CONTROL: the connection's own read"
    );
    let sent = frame(b"driven in by a write");
    write_all(&accepted, &sent, Priority::Control);
    until(|| {
        // An empty write drives the endpoint and reads nothing.
        let _ = dial.write_lane(&[], Priority::Control);
        (dial.step_due_ms() == Some(0)).then_some(())
    });
    assert!(
        wakes.0.load(Ordering::SeqCst) > 0,
        "the dialling host's owner was woken"
    );
    assert_eq!(read(&mut dial, &mut accepted, sent.len()), sent);
}

/// 4096-01-01T00:00:00Z, when a certificate [`Pki`] issues ends.
const ENDS_4096: u64 = 67_090_118_400;

/// A host whose TLS was told to close its connections at their peer's expiry reads, once a
/// connection's handshake is done, when the chain its peer presented expires, and the connection
/// answers what is left of it on the clock the host was told, whether it carries streams or
/// datagrams alone; the accepted end, whose client presented no chain, closes at no date.
/// CONTROL: a host not told, neither end of whose connection has a date. Turned red by an
/// `opened` that reads no expiry or reads it only for one carriage, a host that does not hand
/// its TLS's clock to its dials, and a connection that leaves the question at the provided
/// `None`.
#[test]
fn a_connection_of_a_host_told_to_close_at_expiry_answers_what_is_left_of_its_peers_chain() {
    let pki = Pki::new();
    let plain = pki.host();
    let (dial, accepted, _listening) = meet(&plain, &plain, QuicStreams::DEFAULT);
    assert_eq!(dial.expiry_left_ms(), None, "CONTROL: a host not told");
    assert_eq!(accepted.expiry_left_ms(), None, "CONTROL: nor its listener");

    // A second and three quarters before the server's certificate ends.
    let wall = Clock(|| Some((ENDS_4096 - 2, 250_000_000)));
    let told: QuicHost<Udp> = QuicHost::new(
        (),
        tls(Some(pki.server.clone()), Some(pki.roots)).closing_at_expiry(Some(wall)),
    );
    for carriage in [
        QuicCarriage::from(QuicStreams::DEFAULT),
        QuicCarriage::Datagrams,
    ] {
        let (dial, accepted, _listening) = meet(&told, &told, carriage);
        assert_eq!(dial.expiry_left_ms(), Some(1_750));
        assert_eq!(
            accepted.expiry_left_ms(),
            None,
            "a client that presented no chain"
        );
    }
}

/// A connection names the zid of the key its peer's end certificate carries, whether it carries
/// streams or datagrams alone; the accepted end, whose client presented no chain, names none.
/// Turned red by a connection that leaves the question at the provided `None`.
#[test]
fn a_connection_names_the_zid_of_the_key_its_peer_proved() {
    let pki = Pki::new();
    let host = pki.host();
    let server: &Identity = (*pki.server).as_ref();
    let server = server.zid().expect("the server's key");
    for carriage in [
        QuicCarriage::from(QuicStreams::DEFAULT),
        QuicCarriage::Datagrams,
    ] {
        let (dial, accepted, _listening) = meet(&host, &host, carriage);
        assert_eq!(dial.peer_credential_zid(), Some(server));
        assert_eq!(accepted.peer_credential_zid(), None);
    }
}

/// A server whose chain the dial's roots do not reach is refused, and the listener yields no
/// connection. Turned red by a dial that takes a server it cannot verify.
#[test]
fn a_server_the_dials_roots_do_not_reach_is_refused() {
    let theirs = Pki::new();
    let ours = Pki::new();
    let listener = theirs.host();
    let dialler = ours.host();
    let listening = listener
        .listen(LOOPBACK, QuicStreams::DEFAULT.into(), "", None)
        .expect("a listener");
    let mut dial = dialler
        .dial(
            listening.local(),
            QuicStreams::DEFAULT.into(),
            DialPeer::NONE,
        )
        .expect("a dial");
    let refused = until(|| {
        assert!(listening.accepted().expect("a sound listener").is_none());
        match dial.connected() {
            Ok(false) => None,
            Ok(true) => panic!("a server no root vouches for"),
            Err(error) => Some(error),
        }
    });
    assert!(
        matches!(refused, QuicError::Secure(alert) if alert != 0),
        "{refused:?}"
    );
}

/// A connection that failed is lost for what failed: its secure channel, with the TLS alert its
/// transport error carries, an answer this end does not take while it opens, and a broken protocol
/// once it stood. Turned red by an alert read outside QUIC's `CRYPTO_ERROR` range, or two of the
/// three told alike.
#[test]
fn a_failed_connection_is_lost_for_what_failed() {
    assert_eq!(QuicError::alert_of(0x0100 + 48), Some(48));
    assert_eq!(QuicError::alert_of(0x01ff), Some(0xff));
    for other in [0x00, 0x0a, 0x00ff, 0x0200, 0x1_0130] {
        assert_eq!(QuicError::alert_of(other), None, "{other:#x}");
    }
    assert_eq!(
        QuicError::of(&ConnectionError::VersionMismatch, true),
        QuicError::AnswerRefused
    );
    assert_eq!(
        QuicError::of(&ConnectionError::TimedOut, true),
        QuicError::TimedOut
    );

    let lost = |error| QuicConnection::<Udp>::lost_cause_of(&error);
    let found = |kind| LostCause::found(kind, LostCause::OsError(0));
    assert_eq!(lost(QuicError::Secure(48)), LostCause::of_channel(48));
    assert_eq!(
        lost(QuicError::AnswerRefused),
        found(LinkCauseKind::AnswerRefused)
    );
    assert_eq!(lost(QuicError::Protocol), found(LinkCauseKind::Protocol));
    assert_eq!(lost(QuicError::Closed), LostCause::PeerClosed);
}

/// A host whose trust holds no roots dials nothing, and one that holds no identity listens on
/// nothing: both for good. Turned red by an end opened without the material its handshake needs.
#[test]
fn a_host_opens_only_the_ends_its_trust_makes() {
    let pki = Pki::new();
    let dial_only = host(None, Some(pki.roots));
    let listen_only = host(Some(pki.server.clone()), None);
    assert!(matches!(
        dial_only.listen(LOOPBACK, QuicStreams::DEFAULT.into(), "", None),
        Err(LinkOpenError::Unsupported)
    ));
    let at = SocketAddr::from((Ipv4Addr::LOCALHOST, 7447));
    assert!(matches!(
        listen_only.dial(at, QuicStreams::DEFAULT.into(), DialPeer::NONE),
        Err(LinkOpenError::Unsupported)
    ));
}
