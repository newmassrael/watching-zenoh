// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A dial and a listener of one host meet over the loopback: two endpoints over two sockets of
//! this host, driven in turn by the calls a link makes.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, UdpSocket};
use std::thread;

use rcgen::{
    BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose,
    SanType,
};
use wz_runtime_coop::quic_link::QuicOpen;
use wz_runtime_coop::session_drive::NoWaits;
use wz_runtime_coop::stream_link::DialPeer;
use wz_runtime_coop::udp_link::Received;
use wz_session_core::locator::{QuicStreamChoice, QuicStreams};
use wz_tls_rustls::{Identity, Roots, RustlsTrust, WALL_CLOCK};

use super::*;
use crate::{QuicHost, QuicTls, MIXED_RELIABILITY_MTU};

/// A socket of this host's, read without waiting.
struct Udp(UdpSocket);

impl DatagramSocket for Udp {
    type Error = ();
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

    fn recv_waiting(&self, buf: &mut [u8]) -> Result<Option<Received>, ()> {
        self.try_recv(buf)
    }

    fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, ()> {
        match self.0.recv_from(buf) {
            Ok(received) => Ok(Some(received)),
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(None),
            Err(_) => Err(()),
        }
    }
}

/// An authority, and the identity of a server it issued for `localhost` and 127.0.0.1.
struct Pki {
    roots: &'static Roots,
    server: &'static Identity,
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
            server: leak(
                Identity::from_pem(cert.pem().as_bytes(), key.serialize_pem().as_bytes())
                    .expect("the server's identity"),
            ),
        }
    }

    /// A host that dials with these roots and listens with this identity.
    fn host(&self) -> QuicHost<Udp> {
        host(Some(self.server), Some(self.roots))
    }
}

fn host(identity: Option<&'static Identity>, roots: Option<&'static Roots>) -> QuicHost<Udp> {
    let tls = QuicTls::chain(RustlsTrust {
        identity,
        roots,
        mutual: false,
        verify_name: true,
        clock: WALL_CLOCK,
    })
    .expect("the host's TLS");
    QuicHost::new((), tls)
}

const LOOPBACK: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

/// `step` asked until it answers, within five seconds.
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

/// The two ends of a connection `dialler` makes to a listener of `listener`, both offering
/// `streams`.
fn meet(
    dialler: &QuicHost<Udp>,
    listener: &QuicHost<Udp>,
    streams: QuicStreams,
) -> (QuicConnection<Udp>, QuicConnection<Udp>, QuicListener<Udp>) {
    let listening = listener.listen(LOOPBACK, streams).expect("a listener");
    let mut dial = dialler
        .dial(listening.local(), streams, DialPeer::NONE)
        .expect("a dial");
    let mut accepted = None;
    until(|| {
        if accepted.is_none() {
            accepted = listening.accept().expect("a sound listener");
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
fn read(end: &QuicConnection<Udp>, other: &QuicConnection<Udp>, len: usize) -> Vec<u8> {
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
    let (dial, accepted, _listening) = meet(&host, &host, QuicStreams::DEFAULT);
    let control = frame(b"the control frame");
    let data = frame(b"a data frame, longer than the reader's buffer");
    write_all(&dial, &data, Priority::Data);
    write_all(&dial, &control, Priority::Control);
    let got = read(&accepted, &dial, control.len() + data.len());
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
    assert_eq!(read(&dial, &accepted, reply.len()), reply);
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
    let (dial, accepted, _listening) = meet(&host, &host, one);
    let data = frame(b"data on the one stream");
    write_all(&dial, &data, Priority::Data);
    assert_eq!(read(&accepted, &dial, data.len()), data);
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
    let (dial, accepted, _listening) = meet(&host, &host, mixed);
    assert_eq!(dial.apart_mtu(), Some(MIXED_RELIABILITY_MTU));
    assert_eq!(accepted.apart_mtu(), Some(MIXED_RELIABILITY_MTU));
    assert!(streams_of(&dial).0, "zenoh-ms-mr carries both");
    assert_eq!(dial.ms_since_apart(), None);
    let batch = b"a best-effort batch, longer than the reader's buffer";
    assert_eq!(dial.send_apart(batch), Ok(true));
    assert!(dial.ms_since_apart().is_some());
    assert_eq!(read(&accepted, &dial, batch.len() + 2), frame(batch));
    let past = vec![0u8; MIXED_RELIABILITY_MTU + 1];
    assert_eq!(dial.send_apart(&past), Ok(false));
    // And back, the listener's end sending apart as well.
    assert_eq!(accepted.send_apart(b"back"), Ok(true));
    assert_eq!(read(&dial, &accepted, 6), frame(b"back"));
}

/// A connection is due at once while the endpoint holds input for it that no read has taken,
/// which a wait on the socket would not see, and otherwise at its next timer. Turned red by a
/// connection whose owner sleeps past what a call over the shared socket drove in.
#[test]
fn a_connection_is_due_at_once_for_input_the_endpoint_holds() {
    let pki = Pki::new();
    let host = pki.host();
    let (dial, accepted, listening) = meet(&host, &host, QuicStreams::DEFAULT);
    assert_eq!(accepted.try_read(&mut [0u8; 8]), Ok(None));
    assert_ne!(accepted.step_due_ms(), Some(0), "CONTROL: nothing held");
    let sent = frame(b"driven in by a call that reads nothing");
    write_all(&dial, &sent, Priority::Control);
    // The listener's calls drive the endpoint the accepted end shares with it.
    until(|| {
        assert!(listening.accept().expect("a sound listener").is_none());
        (accepted.step_due_ms() == Some(0)).then_some(())
    });
    assert_eq!(read(&accepted, &dial, sent.len()), sent);
    let due = accepted
        .step_due_ms()
        .expect("an open connection keeps a timer");
    assert!(due <= 30_000, "no later than the idle timeout: {due}");
}

/// An end that shuts its connection down is read by the other as the end of the stream. Turned
/// red by a close the peer reads as a failure, or never reads.
#[test]
fn a_shutdown_is_the_end_of_the_peers_stream() {
    let pki = Pki::new();
    let host = pki.host();
    let (dial, accepted, _listening) = meet(&host, &host, QuicStreams::DEFAULT);
    accepted.shutdown();
    let mut buf = [0u8; 8];
    until(|| match dial.try_read(&mut buf) {
        Ok(Some(0)) => Some(()),
        Ok(None) => None,
        other => panic!("the end of the stream, not {other:?}"),
    });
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
        .listen(LOOPBACK, QuicStreams::DEFAULT)
        .expect("a listener");
    let mut dial = dialler
        .dial(listening.local(), QuicStreams::DEFAULT, DialPeer::NONE)
        .expect("a dial");
    let refused = until(|| {
        assert!(listening.accept().expect("a sound listener").is_none());
        match dial.connected() {
            Ok(false) => None,
            Ok(true) => panic!("a server no root vouches for"),
            Err(error) => Some(error),
        }
    });
    assert_eq!(refused, QuicError::Failed);
}

/// A host whose trust holds no roots dials nothing, and one that holds no identity listens on
/// nothing: both for good. Turned red by an end opened without the material its handshake needs.
#[test]
fn a_host_opens_only_the_ends_its_trust_makes() {
    let pki = Pki::new();
    let dial_only = host(None, Some(pki.roots));
    let listen_only = host(Some(pki.server), None);
    assert!(matches!(
        dial_only.listen(LOOPBACK, QuicStreams::DEFAULT),
        Err(LinkOpenError::Unsupported)
    ));
    let at = SocketAddr::from((Ipv4Addr::LOCALHOST, 7447));
    assert!(matches!(
        listen_only.dial(at, QuicStreams::DEFAULT, DialPeer::NONE),
        Err(LinkOpenError::Unsupported)
    ));
}
