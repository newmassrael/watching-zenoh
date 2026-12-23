// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Two sessions meet in memory: each is handed a stream below that is a queue of bytes the other
//! reads, so what is verified is the session and its policy alone.

use std::boxed::Box;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::Arc;
use std::vec::Vec;

use core::net::{IpAddr, Ipv4Addr};

use rcgen::ExtendedKeyUsagePurpose;
use wz_runtime_coop::tls_stream::{
    ChannelError, ChannelPolicy, DialName, Io, Refused, Role, SealedChannel, Step, Transport, Want,
};
use wz_session_core::transport_refusal::LinkOpenError;

use super::{Authority, End};
use crate::{
    chain_expiry, Clock, Identity, MaterialCause, MaterialError, MaterialPart, QuicTls, Roots,
    RustlsChannel, RustlsError, RustlsPolicy, RustlsTrust, SharedIdentity, WALL_CLOCK,
};

impl Authority {
    /// The roots of this authority alone, for the program.
    fn roots(&self) -> &'static Roots {
        leak(Roots::of(Some(self.cert.pem().as_bytes())).expect("the roots"))
    }
}

impl End {
    fn identity(&self) -> SharedIdentity {
        Arc::new(
            Identity::from_pem(
                self.cert.pem().as_bytes(),
                self.key.serialize_pem().as_bytes(),
            )
            .expect("the end's identity"),
        )
    }
}

fn leak<T>(value: T) -> &'static T {
    Box::leak(Box::new(value))
}

/// A one-way dial's policy: `roots` verify the server, by name when `verify_name`.
fn dialer(roots: &'static Roots, verify_name: bool) -> RustlsPolicy {
    RustlsPolicy::chain(RustlsTrust {
        identity: None,
        roots: Some(roots),
        mutual: false,
        verify_name,
        clock: WALL_CLOCK,
    })
    .expect("the dial's policy")
}

/// A one-way listener's policy, presenting `identity`.
fn listener(identity: SharedIdentity) -> RustlsPolicy {
    RustlsPolicy::chain(RustlsTrust {
        identity: Some(identity),
        roots: None,
        mutual: false,
        verify_name: false,
        clock: WALL_CLOCK,
    })
    .expect("the listener's policy")
}

fn open(policy: &RustlsPolicy, role: Role, name: Option<DialName<'_>>) -> RustlsChannel {
    match policy.open(role, name) {
        Ok(channel) => channel,
        Err(e) => panic!("the session opens: {e:?}"),
    }
}

const LOCALHOST: DialName<'static> = DialName::Host("localhost");

/// One direction of a connection in memory: the bytes one end sent that the other has not read,
/// at most `room` of them, and whether the sending end ended it.
struct Lane {
    bytes: RefCell<VecDeque<u8>>,
    room: Cell<usize>,
    ended: Cell<bool>,
}

impl Default for Lane {
    /// A lane of less room than one whole record, so a record crosses it in parts.
    fn default() -> Self {
        Self {
            bytes: RefCell::default(),
            room: Cell::new(4_096),
            ended: Cell::new(false),
        }
    }
}

/// A connection in memory between a client and a server.
#[derive(Default)]
struct Pipe {
    /// What the client sends.
    up: Lane,
    /// What the server sends.
    down: Lane,
}

impl Pipe {
    /// The stream below the client.
    fn client(&self) -> Side<'_> {
        Side {
            out: &self.up,
            inbound: &self.down,
        }
    }

    /// The stream below the server.
    fn server(&self) -> Side<'_> {
        Side {
            out: &self.down,
            inbound: &self.up,
        }
    }
}

/// The stream below one end of a [`Pipe`]: what it sends goes on `out`, what it reads comes off
/// `inbound`. Neither ever waits.
struct Side<'a> {
    out: &'a Lane,
    inbound: &'a Lane,
}

impl Transport for Side<'_> {
    fn send(&self, buf: &[u8]) -> Io {
        let mut bytes = self.out.bytes.borrow_mut();
        let n = buf
            .len()
            .min(self.out.room.get().saturating_sub(bytes.len()));
        if n == 0 {
            return Io::WouldBlock;
        }
        bytes.extend(&buf[..n]);
        Io::Done(n)
    }

    fn recv(&self, buf: &mut [u8]) -> Io {
        let mut bytes = self.inbound.bytes.borrow_mut();
        if bytes.is_empty() {
            return if self.inbound.ended.get() {
                Io::Done(0)
            } else {
                Io::WouldBlock
            };
        }
        let n = buf.len().min(bytes.len());
        for (to, from) in buf.iter_mut().zip(bytes.drain(..n)) {
            *to = from;
        }
        Io::Done(n)
    }
}

/// Turn both handshakes over `pipe` until each has ended or neither moves: how each ended,
/// `None` for one still waiting.
type Outcome = Option<Result<(), RustlsError>>;

fn meet_over(pipe: &Pipe, client: &RustlsChannel, server: &RustlsChannel) -> (Outcome, Outcome) {
    let turn = |channel: &RustlsChannel, io: &Side<'_>, outcome: &mut Outcome| {
        if outcome.is_none() {
            match channel.handshake(io) {
                Ok(Step::Done(())) => *outcome = Some(Ok(())),
                Ok(Step::Wait(_)) => {}
                Err(e) => *outcome = Some(Err(e)),
            }
        }
    };
    let (mut c, mut s) = (None, None);
    for _ in 0..64 {
        turn(client, &pipe.client(), &mut c);
        turn(server, &pipe.server(), &mut s);
        if c.is_some() && s.is_some() {
            break;
        }
    }
    (c, s)
}

/// [`meet_over`] a pipe of its own.
fn meet(client: &RustlsChannel, server: &RustlsChannel) -> (Outcome, Outcome) {
    meet_over(&Pipe::default(), client, server)
}

/// Write `bytes` on `from` as the stream's write does, handing on what it did not take, and read
/// them on `to`: what `to` read.
fn send(from: (&RustlsChannel, Side<'_>), to: (&RustlsChannel, Side<'_>), bytes: &[u8]) -> Vec<u8> {
    let mut taken = 0;
    let mut got = Vec::new();
    let mut buf = [0u8; 700];
    for _ in 0..10_000 {
        if got.len() == bytes.len() {
            return got;
        }
        if taken < bytes.len() {
            taken += from.0.write(&from.1, &bytes[taken..]).expect("write");
        }
        while let Step::Done(n) = to.0.read(&to.1, &mut buf).expect("read") {
            assert!(n > 0, "the session did not end");
            got.extend_from_slice(&buf[..n]);
        }
    }
    panic!("{} of {} bytes crossed", got.len(), bytes.len());
}

fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

/// A dial by the server's name meets a listener, carries bytes each way across many records, and
/// names the server by its key's zid and the suite TLS 1.3 chose; the server, which asked for no
/// certificate, has none to name the client by. Turned red by a seal that loses or repeats a
/// record's bytes (`Session::seal`'s `taken`), a read that drops what it had no room for
/// (`on_state`'s `plain.push`), or a zid read off the wrong certificate (`Session::peer_zid`).
#[test]
fn a_dial_by_name_meets_a_listener_and_carries_bytes_both_ways() {
    let ca = Authority::new();
    let end = ca.server();
    let client = open(&dialer(ca.roots(), true), Role::Client, Some(LOCALHOST));
    let server = open(&listener(end.identity()), Role::Server, None);
    let pipe = Pipe::default();
    assert_eq!(
        meet_over(&pipe, &client, &server),
        (Some(Ok(())), Some(Ok(())))
    );

    assert_eq!(client.peer_zid(), Ok(end.zid()));
    assert_eq!(server.peer_zid(), Err(RustlsError::NoPeer));
    assert!(
        client
            .suite()
            .is_some_and(|suite| suite.starts_with("TLS13_")),
        "{:?}",
        client.suite()
    );

    let up = pattern(40_000);
    assert_eq!(
        send((&client, pipe.client()), (&server, pipe.server()), &up),
        up
    );
    let down = pattern(3_000);
    assert_eq!(
        send((&server, pipe.server()), (&client, pipe.client()), &down),
        down
    );
    assert!(!server.holds_unread() && !client.holds_unread());
}

/// A dial by address is checked against the certificate's IP address: the loopback it covers
/// meets, another address does not, unless the name check is off, when the chain alone is
/// verified. Turned red by an address handed to rustls as anything but an IP name
/// (`server_name`), or a policy that drops the check when told to keep it (`client_config`).
#[test]
fn a_dial_by_address_is_checked_against_the_certificates_address() {
    let ca = Authority::new();
    let end = ca.server();
    let identity = end.identity();
    let roots = ca.roots();
    let dial = |verify_name: bool, at: [u8; 4]| {
        let name = DialName::Address(IpAddr::V4(Ipv4Addr::from(at)));
        let client = open(&dialer(roots, verify_name), Role::Client, Some(name));
        let server = open(&listener(identity.clone()), Role::Server, None);
        meet(&client, &server).0
    };
    assert_eq!(dial(true, [127, 0, 0, 1]), Some(Ok(())));
    assert_eq!(
        dial(true, [10, 0, 0, 1]),
        Some(Err(RustlsError::Certificate))
    );
    assert_eq!(dial(false, [10, 0, 0, 1]), Some(Ok(())));
}

/// A host name the certificate does not cover is refused with the check on and forgiven with it
/// off; a chain from another authority is refused either way. Turned red by the any-name verifier
/// skipping the chain (`AnyServerName::verify_server_cert`), or a name check that reads the
/// wrong flag.
#[test]
fn the_name_check_forgives_a_name_and_never_a_chain() {
    let ca = Authority::new();
    let stranger = Authority::new();
    let roots = ca.roots();
    let dial = |end: &End, verify_name: bool, host: &'static str| {
        let client = open(
            &dialer(roots, verify_name),
            Role::Client,
            Some(DialName::Host(host)),
        );
        let server = open(&listener(end.identity()), Role::Server, None);
        meet(&client, &server).0
    };
    let ours = ca.server();
    assert_eq!(
        dial(&ours, true, "router.example"),
        Some(Err(RustlsError::Certificate))
    );
    assert_eq!(dial(&ours, false, "router.example"), Some(Ok(())));
    let theirs = stranger.server();
    assert_eq!(
        dial(&theirs, false, "localhost"),
        Some(Err(RustlsError::Certificate))
    );
    assert_eq!(
        dial(&theirs, true, "localhost"),
        Some(Err(RustlsError::Certificate))
    );
}

/// The dates are read against the policy's clock: a certificate valid only in 2000 is refused on
/// the host's clock and accepted on a clock that reads June 2000; a clock with no time refuses the
/// policy when it is made. Turned red by a config that skips the dates or reads another clock
/// (`RustlsPolicy::chain`'s time provider), or a policy made with no time.
#[test]
fn the_dates_are_read_against_the_policys_clock() {
    let ca = Authority::new();
    let end = ca.issue(ExtendedKeyUsagePurpose::ServerAuth, Some((2000, 2001)));
    let identity = end.identity();
    let roots = ca.roots();
    let dial = |clock: Clock| {
        let trust = |identity, roots| RustlsTrust {
            identity,
            roots,
            mutual: false,
            verify_name: true,
            clock,
        };
        let dial = RustlsPolicy::chain(trust(None, Some(roots))).expect("the dial's policy");
        let listen =
            RustlsPolicy::chain(trust(Some(identity.clone()), None)).expect("the listen's");
        let client = open(&dial, Role::Client, Some(LOCALHOST));
        let server = open(&listen, Role::Server, None);
        meet(&client, &server).0
    };
    assert_eq!(dial(WALL_CLOCK), Some(Err(RustlsError::Certificate)));
    // 2000-06-01T00:00:00Z.
    assert_eq!(dial(Clock(|| Some((959_817_600, 0)))), Some(Ok(())));

    let stopped = RustlsPolicy::chain(RustlsTrust {
        identity: None,
        roots: Some(roots),
        mutual: false,
        verify_name: true,
        clock: Clock(|| None),
    });
    assert!(matches!(stopped, Err(RustlsError::NoClock)));
}

/// 2001-01-01T00:00:00Z, when a certificate issued for the year 2000 ends.
const ENDS_2001: u64 = 978_307_200;
/// 4096-01-01T00:00:00Z, when a certificate the tests issue with no dates ends.
const ENDS_4096: u64 = 67_090_118_400;

/// A channel answers when the chain its peer presented expires, once its handshake is done: a
/// dial reads the end of the listener's certificate off the encoding the listener sent, a
/// listener that asked its client for no chain has none to read, and under mutual TLS it reads
/// its client's; a chain's expiry is its first certificate's to end, the end certificate's here
/// and not its authority's. CONTROL: the channel before its handshake, which has no chain.
/// Turned red by a `peer_chain_expiry` left at the provided `None`, one that reads the
/// channel's own chain, and a reader that misreads a certificate an issuer really writes.
#[test]
fn a_channel_answers_when_the_chain_its_peer_presented_expires() {
    let ca = Authority::new();
    let end = ca.issue(ExtendedKeyUsagePurpose::ServerAuth, Some((2000, 2001)));
    // 2000-06-01T00:00:00Z, within the certificate's year.
    let trust = |identity, roots| RustlsTrust {
        identity,
        roots,
        mutual: false,
        verify_name: true,
        clock: Clock(|| Some((959_817_600, 0))),
    };
    let dial = RustlsPolicy::chain(trust(None, Some(ca.roots()))).expect("the dial's policy");
    let listen = RustlsPolicy::chain(trust(Some(end.identity()), None)).expect("the listen's");
    let client = open(&dial, Role::Client, Some(LOCALHOST));
    let server = open(&listen, Role::Server, None);
    assert_eq!(
        client.peer_chain_expiry(),
        Ok(None),
        "CONTROL: no chain before the handshake"
    );
    assert_eq!(meet(&client, &server), (Some(Ok(())), Some(Ok(()))));
    assert_eq!(client.peer_chain_expiry(), Ok(Some(ENDS_2001)));
    assert_eq!(
        server.peer_chain_expiry(),
        Ok(None),
        "a client that was asked for no chain"
    );
    assert_eq!(
        chain_expiry(&[end.cert.der().clone(), ca.cert.der().clone()]),
        Ok(Some(ENDS_2001)),
        "the first to end, behind which the authority's stands"
    );
    assert_eq!(chain_expiry(&[ca.cert.der().clone()]), Ok(Some(ENDS_4096)));

    let server_end = ca.server();
    let client_end = ca.issue(ExtendedKeyUsagePurpose::ClientAuth, Some((2000, 2001)));
    let mutual = |identity| {
        RustlsPolicy::chain(RustlsTrust {
            identity: Some(identity),
            roots: Some(ca.roots()),
            mutual: true,
            verify_name: true,
            clock: Clock(|| Some((959_817_600, 0))),
        })
        .expect("a mutual policy")
    };
    let client = open(
        &mutual(client_end.identity()),
        Role::Client,
        Some(LOCALHOST),
    );
    let server = open(&mutual(server_end.identity()), Role::Server, None);
    assert_eq!(meet(&client, &server), (Some(Ok(())), Some(Ok(()))));
    assert_eq!(server.peer_chain_expiry(), Ok(Some(ENDS_2001)));
    assert_eq!(client.peer_chain_expiry(), Ok(Some(ENDS_4096)));
}

/// The TLS of a QUIC stack keeps the wall clock it is told its connections close at their peers'
/// expiry on, and its halves with it; told none, as it is made, it keeps none. Turned red by a
/// `closing_at_expiry` that keeps no clock or another's.
#[test]
fn a_quic_stacks_tls_keeps_the_clock_its_connections_close_at_expiry_on() {
    let ca = Authority::new();
    let made = QuicTls::chain(RustlsTrust {
        identity: None,
        roots: Some(ca.roots()),
        mutual: false,
        verify_name: true,
        clock: WALL_CLOCK,
    })
    .expect("a dial's TLS");
    assert!(
        made.expiry_clock().is_none(),
        "CONTROL: a stack as it is made closes at no date"
    );
    let told = made.closing_at_expiry(Some(Clock(|| Some((7, 9)))));
    assert_eq!(
        told.expiry_clock().and_then(|clock| (clock.0)()),
        Some((7, 9))
    );
    assert!(told.client().is_some(), "the halves are kept");
    assert!(told.closing_at_expiry(None).expiry_clock().is_none());
}

/// The DER a channel lends of the end certificate its peer presented, if any.
fn peer_end(channel: &RustlsChannel) -> Option<Vec<u8>> {
    let mut lent = None;
    channel.lend_peer_end(&mut |der| lent = Some(der.to_vec()));
    lent
}

/// Each end lends the end certificate its peer presented, the listener the client's under mutual
/// TLS; a listener that asked for none lends nothing, and no end lends before its handshake.
/// Turned red by a `lend_peer_end` left at the provided form, or one that lends the root, the
/// end's own certificate or another of the chain (`Session::lend_peer_end`).
#[test]
fn each_end_lends_the_end_certificate_its_peer_presented() {
    let ca = Authority::new();
    let roots = ca.roots();
    let server_end = ca.server();
    let client = open(&dialer(roots, true), Role::Client, Some(LOCALHOST));
    let server = open(&listener(server_end.identity()), Role::Server, None);
    assert_eq!(peer_end(&client), None, "nothing before the handshake");
    assert_eq!(meet(&client, &server), (Some(Ok(())), Some(Ok(()))));
    assert_eq!(
        peer_end(&client).as_deref(),
        Some(server_end.cert.der().as_ref())
    );
    assert_eq!(
        peer_end(&server),
        None,
        "no client certificate was asked for"
    );

    let mutual = |identity| {
        RustlsPolicy::chain(RustlsTrust {
            identity: Some(identity),
            roots: Some(roots),
            mutual: true,
            verify_name: true,
            clock: WALL_CLOCK,
        })
        .expect("a mutual policy")
    };
    let client_end = ca.client();
    let client = open(
        &mutual(client_end.identity()),
        Role::Client,
        Some(LOCALHOST),
    );
    let server = open(&mutual(server_end.identity()), Role::Server, None);
    assert_eq!(meet(&client, &server), (Some(Ok(())), Some(Ok(()))));
    assert_eq!(
        peer_end(&server).as_deref(),
        Some(client_end.cert.der().as_ref())
    );
    assert_eq!(
        peer_end(&client).as_deref(),
        Some(server_end.cert.der().as_ref())
    );
}

/// Under mutual TLS each end names the other by its key, and a client whose chain reaches another
/// authority is refused by the listener; a mutual policy missing a half refuses every session,
/// either end. Turned red by a client config that does not present its chain (`client_config`'s
/// `own`), or a listener that does not require one (`server_config`'s `clients`).
#[test]
fn mutual_tls_names_each_end_and_refuses_a_client_of_another_authority() {
    let ca = Authority::new();
    let roots = ca.roots();
    let server_end = ca.server();
    let mutual = |identity| {
        RustlsPolicy::chain(RustlsTrust {
            identity: Some(identity),
            roots: Some(roots),
            mutual: true,
            verify_name: true,
            clock: WALL_CLOCK,
        })
        .expect("a mutual policy")
    };
    let listen = mutual(server_end.identity());

    let client_end = ca.client();
    let client = open(
        &mutual(client_end.identity()),
        Role::Client,
        Some(LOCALHOST),
    );
    let server = open(&listen, Role::Server, None);
    assert_eq!(meet(&client, &server), (Some(Ok(())), Some(Ok(()))));
    assert_eq!(server.peer_zid(), Ok(client_end.zid()));
    assert_eq!(client.peer_zid(), Ok(server_end.zid()));

    let stranger = Authority::new().client();
    let theirs = RustlsPolicy::chain(RustlsTrust {
        identity: Some(stranger.identity()),
        roots: Some(roots),
        mutual: true,
        verify_name: true,
        clock: WALL_CLOCK,
    })
    .expect("their policy");
    let client = open(&theirs, Role::Client, Some(LOCALHOST));
    let server = open(&listen, Role::Server, None);
    assert_eq!(
        meet(&client, &server).1,
        Some(Err(RustlsError::Certificate))
    );

    let half = RustlsPolicy::chain(RustlsTrust {
        identity: None,
        roots: Some(roots),
        mutual: true,
        verify_name: true,
        clock: WALL_CLOCK,
    });
    let half = half.expect("a mutual policy missing a half is made");
    for role in [Role::Client, Role::Server] {
        assert!(matches!(
            half.open(role, Some(LOCALHOST)),
            Err(Refused::Channel(RustlsError::NoTrust))
        ));
    }
}

/// An identity is held by the policy that presents it and by each session of that policy, and ends
/// with the last of them: a session under way holds it once the policy and the maker's own count
/// are gone, and nothing holds it after that session. CONTROL: it is there while the maker holds
/// it. Turned red by a config that takes a copy of the identity in place of its count
/// (`Presented`), or one that keeps it past its sessions.
#[test]
fn an_identity_ends_with_the_last_session_that_presents_it() {
    let ca = Authority::new();
    let identity = ca.server().identity();
    let held = Arc::downgrade(&identity);
    let policy = listener(identity.clone());
    drop(identity);
    assert!(held.upgrade().is_some(), "held by the policy");
    let client = open(&dialer(ca.roots(), true), Role::Client, Some(LOCALHOST));
    let server = open(&policy, Role::Server, None);
    drop(policy);
    assert!(held.upgrade().is_some(), "held by the session under way");
    assert_eq!(meet(&client, &server), (Some(Ok(())), Some(Ok(()))));
    drop(server);
    assert!(held.upgrade().is_none(), "gone with the last session");
}

/// A policy opens only the ends its material makes: a dial needs roots, a listen an identity, and
/// a dial states a name. PEM with no certificate, or a key that is not the certificate's, is no
/// identity, and PEM with no certificate is no roots. Turned red by a role opened from a config it
/// does not have (`RustlsPolicy::open`), or material accepted that a handshake would only refuse
/// at its end (`Identity::from_pem`, `Roots::of`).
#[test]
fn a_policy_opens_only_the_ends_its_material_makes() {
    let ca = Authority::new();
    let end = ca.server();
    let refused = |policy: &RustlsPolicy, role, name| match policy.open(role, name) {
        Err(Refused::Channel(e)) => Some(e),
        _ => None,
    };
    assert_eq!(
        refused(&dialer(ca.roots(), true), Role::Server, None),
        Some(RustlsError::NoTrust)
    );
    assert_eq!(
        refused(&listener(end.identity()), Role::Client, Some(LOCALHOST)),
        Some(RustlsError::NoTrust)
    );
    assert_eq!(
        refused(&dialer(ca.roots(), true), Role::Client, None),
        Some(RustlsError::NoTrust)
    );

    let key = end.key.serialize_pem();
    let cert = end.cert.pem();
    assert!(matches!(
        Identity::from_pem(b"", key.as_bytes()),
        Err(MaterialError {
            part: MaterialPart::Chain,
            cause: MaterialCause::Unusable(rustls::Error::NoCertificatesPresented)
        })
    ));
    let other = ca.server().key.serialize_pem();
    assert!(matches!(
        Identity::from_pem(cert.as_bytes(), other.as_bytes()),
        Err(MaterialError {
            part: MaterialPart::Key,
            cause: MaterialCause::Unusable(_)
        })
    ));
    assert!(matches!(
        Roots::of(Some(b"no PEM here")),
        Err(MaterialError {
            part: MaterialPart::Roots,
            cause: MaterialCause::Verifier(rustls::server::VerifierBuilderError::NoRootAnchors)
        })
    ));
    assert!(Roots::of(None).is_ok());
}

/// A mutual dial whose roots are a dial's ([`Roots::for_dial`], which name no verifier of a client)
/// presents its chain and meets a mutual listener, as one whose roots a listener could read does
/// (the CONTROL); the accept of that policy is refused, having no roots to verify a client by, and
/// a QUIC stack takes the dial from such a trust. Turned red by `configs` refusing the whole
/// policy for the listener half a dial does not use.
#[test]
fn a_mutual_dial_over_a_dials_roots_meets_a_mutual_listener() {
    let ca = Authority::new();
    let server_end = ca.server();
    let client_end = ca.client();
    let mutual = |identity, roots| RustlsTrust {
        identity: Some(identity),
        roots: Some(roots),
        mutual: true,
        verify_name: true,
        clock: WALL_CLOCK,
    };
    let listen = RustlsPolicy::chain(mutual(server_end.identity(), ca.roots())).expect("listen");
    let dial_roots: &'static Roots =
        leak(Roots::for_dial(ca.cert.pem().as_bytes()).expect("a dial's roots"));
    for (roots, what) in [(ca.roots(), "CONTROL"), (dial_roots, "a dial's roots")] {
        let dial = RustlsPolicy::chain(mutual(client_end.identity(), roots)).expect(what);
        let client = open(&dial, Role::Client, Some(LOCALHOST));
        let server = open(&listen, Role::Server, None);
        assert_eq!(
            meet(&client, &server),
            (Some(Ok(())), Some(Ok(()))),
            "{what}"
        );
        assert_eq!(server.peer_zid(), Ok(client_end.zid()), "{what}");
    }
    let dial = RustlsPolicy::chain(mutual(client_end.identity(), dial_roots)).expect("made");
    assert!(matches!(
        dial.open(Role::Server, None),
        Err(Refused::Channel(RustlsError::NoTrust))
    ));
    let one_way = RustlsTrust {
        identity: Some(server_end.identity()),
        roots: None,
        mutual: false,
        verify_name: false,
        clock: WALL_CLOCK,
    };
    let quic = QuicTls::of_roles(mutual(client_end.identity(), dial_roots), one_way)
        .expect("a stack of a mutual dial");
    assert!(quic.client().is_some() && quic.server().is_some());
}

/// A QUIC connection's TLS makes the halves its trust holds, as a policy does: a dial's client
/// config from roots, a listener's server config from an identity, neither under mutual TLS that
/// misses a half, and nothing from a clock with no time. Each offers no application protocol of
/// its own, for the link to state. Turned red by a half made from material it does not have, or a
/// mutual trust that falls back to one-way TLS.
#[test]
fn a_quic_connections_tls_makes_the_halves_its_trust_holds() {
    let ca = Authority::new();
    let end = ca.server();
    let trust = |identity, roots, mutual| RustlsTrust {
        identity,
        roots,
        mutual,
        verify_name: true,
        clock: WALL_CLOCK,
    };
    let dial = QuicTls::chain(trust(None, Some(ca.roots()), false)).expect("a dial's TLS");
    assert!(dial.client().is_some_and(|c| c.alpn_protocols.is_empty()));
    assert!(dial.server().is_none());
    let listen = QuicTls::chain(trust(Some(end.identity()), None, false)).expect("a listen's TLS");
    assert!(listen.server().is_some_and(|c| c.alpn_protocols.is_empty()));
    assert!(listen.client().is_none());
    let half = QuicTls::chain(trust(Some(end.identity()), None, true)).expect("made");
    assert!(half.client().is_none() && half.server().is_none());
    let both = QuicTls::chain(trust(Some(end.identity()), Some(ca.roots()), true)).expect("made");
    assert!(both.client().is_some() && both.server().is_some());
    let stopped = RustlsTrust {
        clock: Clock(|| None),
        ..trust(None, Some(ca.roots()), false)
    };
    assert!(matches!(QuicTls::chain(stopped), Err(RustlsError::NoClock)));
}

/// A QUIC stack whose dial and listener are each given a trust of their own takes the client half
/// of the dial's and the server half of the listener's, and a half its role's trust cannot make
/// is not made from the other's. Turned red by halves taken from the wrong trust.
#[test]
fn a_quic_stacks_tls_takes_each_half_from_its_roles_trust() {
    let ca = Authority::new();
    let end = ca.server();
    let trust = |identity, roots| RustlsTrust {
        identity,
        roots,
        mutual: false,
        verify_name: true,
        clock: WALL_CLOCK,
    };
    let dial = trust(None, Some(ca.roots()));
    let listen = trust(Some(end.identity()), None);
    let both = QuicTls::of_roles(dial, listen).expect("made");
    assert!(both.client().is_some() && both.server().is_some());
    let swapped = QuicTls::of_roles(
        trust(Some(end.identity()), None),
        trust(None, Some(ca.roots())),
    )
    .expect("made");
    assert!(swapped.client().is_none() && swapped.server().is_none());
}

/// A stack's listener is refused as its trust is, and its dial is held only where its trust makes
/// one: a dial with no trust, or with a clock that gives no time, holds none and the listener is
/// still made; the dial and the listener of whole trusts are the control. Turned red by
/// `QuicTls::of_listener_and_dial` refusing the stack for its dial, or keeping a dial of no trust.
#[test]
fn a_quic_stacks_dial_that_makes_no_config_leaves_the_listener() {
    let ca = Authority::new();
    let end = ca.server();
    let trust = |identity, roots, clock| RustlsTrust {
        identity,
        roots,
        mutual: false,
        verify_name: true,
        clock,
    };
    let listen = || trust(Some(end.identity()), None, WALL_CLOCK);
    let both =
        QuicTls::of_listener_and_dial(Some(trust(None, Some(ca.roots()), WALL_CLOCK)), listen())
            .expect("CONTROL");
    assert!(
        both.client().is_some() && both.server().is_some(),
        "CONTROL"
    );
    let listener_alone = QuicTls::of_listener_and_dial(None, listen()).expect("made");
    assert!(listener_alone.client().is_none() && listener_alone.server().is_some());
    let stopped = Clock(|| None);
    let no_clock =
        QuicTls::of_listener_and_dial(Some(trust(None, Some(ca.roots()), stopped)), listen())
            .expect("made");
    assert!(no_clock.client().is_none() && no_clock.server().is_some());
    assert!(matches!(
        QuicTls::of_listener_and_dial(None, trust(Some(end.identity()), None, stopped)),
        Err(RustlsError::NoClock)
    ));
}

/// The notice one end sends ends the other's reads; the stream below ending mid-handshake ends the
/// handshake. Turned red by a close that sends nothing (`Session::close`, `Session::flush`), a
/// read that waits after the peer closed (`Session::open`), a read that takes the end of the
/// stream for no bytes (`Session::fill`), or a handshake that waits on a stream that ended
/// (`Session::step_handshake`).
#[test]
fn a_close_ends_the_peers_reads_and_an_ended_stream_ends_the_handshake() {
    let ca = Authority::new();
    let end = ca.server();
    let client = open(&dialer(ca.roots(), true), Role::Client, Some(LOCALHOST));
    let server = open(&listener(end.identity()), Role::Server, None);
    let pipe = Pipe::default();
    assert_eq!(
        meet_over(&pipe, &client, &server),
        (Some(Ok(())), Some(Ok(())))
    );
    let mut buf = [0u8; 64];
    assert_eq!(
        server.read(&pipe.server(), &mut buf),
        Ok(Step::Wait(Want::Read))
    );
    client.close_notify(&pipe.client());
    assert_eq!(server.read(&pipe.server(), &mut buf), Ok(Step::Done(0)));

    let client = open(&dialer(ca.roots(), true), Role::Client, Some(LOCALHOST));
    let ended = Pipe::default();
    ended.down.ended.set(true);
    let mut outcome = client.handshake(&ended.client());
    for _ in 0..8 {
        if !matches!(outcome, Ok(Step::Wait(_))) {
            break;
        }
        ended.up.bytes.borrow_mut().clear();
        outcome = client.handshake(&ended.client());
    }
    assert_eq!(outcome, Err(RustlsError::Closed));
}

/// A write before the session is open, and a write handed fewer bytes than the record that
/// reached the stream below in part was sealed from, are out of order; the refusals read as a dial
/// states them. CONTROL: the next write handed the same bytes counts them once the record has
/// reached the stream below. Turned red by a seal that encrypts during the handshake, one that
/// counts bytes it was not handed or a record before all of it was sent (`Session::seal`,
/// `Session::write`), or a refusal mapped to the wrong retry (`RustlsError::link_open`).
#[test]
fn a_write_out_of_order_is_refused_and_refusals_read_as_a_dial_states_them() {
    let ca = Authority::new();
    let end = ca.server();
    let client = open(&dialer(ca.roots(), true), Role::Client, Some(LOCALHOST));
    assert_eq!(
        client.write(&Pipe::default().client(), b"early"),
        Err(RustlsError::State)
    );

    let bytes = pattern(100);
    // A pipe that takes part of one record, then, once that part is read, room for the rest.
    let in_part = |handed: &[u8]| {
        let client = open(&dialer(ca.roots(), true), Role::Client, Some(LOCALHOST));
        let server = open(&listener(end.identity()), Role::Server, None);
        let pipe = Pipe::default();
        assert_eq!(
            meet_over(&pipe, &client, &server),
            (Some(Ok(())), Some(Ok(())))
        );
        pipe.up.room.set(50);
        assert_eq!(client.write(&pipe.client(), &bytes), Ok(0));
        assert_eq!(pipe.up.bytes.borrow().len(), 50);
        pipe.up.bytes.borrow_mut().clear();
        pipe.up.room.set(4_096);
        client.write(&pipe.client(), handed)
    };
    assert_eq!(in_part(&bytes[..10]), Err(RustlsError::State));
    assert_eq!(
        in_part(&bytes),
        Ok(100),
        "CONTROL: the same bytes handed again"
    );

    assert_eq!(
        RustlsError::OutOfMemory.link_open(),
        LinkOpenError::Exhausted
    );
    assert_eq!(RustlsError::NoTrust.link_open(), LinkOpenError::Unsupported);
    assert_eq!(RustlsError::NoClock.link_open(), LinkOpenError::Unsupported);
    assert_eq!(RustlsError::Certificate.link_open(), LinkOpenError::Refused);
}
