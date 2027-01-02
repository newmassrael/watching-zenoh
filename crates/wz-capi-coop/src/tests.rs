// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The engine against a router stand-in over the host's UDP sockets: a plain acceptor session on
//! a thread of its own, stepped there, told by the test what to declare and send, and reporting
//! what reached it.

use std::net::UdpSocket;
#[cfg(any(feature = "push", feature = "listen"))]
use std::sync::atomic::AtomicUsize;
#[cfg(any(feature = "push", feature = "listen"))]
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
#[cfg(feature = "query")]
use wz_session_core::query_sink::AnswerParts;

use crate::EngineHold;
use wz_capi_port::{
    FilterPlane, FilteredPut, PeerLists, SessionApi, SessionDrive, SubscriberSink, WireKey,
};
#[cfg(all(feature = "push", feature = "threads"))]
use wz_runtime_coop::ip_stack::IpLinks;
use wz_runtime_coop::owned_session::{owned_actions, spawn_owned_session};
use wz_runtime_coop::session_drive::{
    AfterUnit, OpenedLink, SessionDatagramLink, SessionDriveConfig, SessionLinks, SessionRole,
    SharedPump,
};
#[cfg(all(feature = "push", feature = "threads"))]
use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, WaitOn};
use wz_runtime_coop::session_runtime::SessionHandle;
use wz_runtime_coop::sync::Shared;
#[cfg(all(feature = "push", feature = "threads"))]
use wz_runtime_coop::udp_link::{DatagramSocket, Received};
use wz_runtime_coop::{ClockSource, CoopLocalJoinHandle, CoopLocalSet, CoopRuntime, CoopTime};
use wz_runtime_posix::host;
use wz_session_core::close_reason::CloseReason;
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::driver_loop::{DriverOutcome, IterationEvent};
use wz_session_core::entropy::EntropySource;
use wz_session_core::link::BoxedLinkDriver;
use wz_session_core::locality::Locality;
#[cfg(any(
    feature = "push",
    feature = "query",
    all(feature = "listen", feature = "interest-answer")
))]
#[cfg(any(
    feature = "push",
    feature = "query",
    all(feature = "listen", feature = "interest-answer", feature = "queryable")
))]
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::observer::ApplicationLayerObserver;
use wz_session_core::publish_options::PublishOptions;
#[cfg(feature = "query")]
use wz_session_core::query_sink::{BoxedQuerySink, QueryRef, ReplyOut};
use wz_session_core::reliability::Reliability;
use wz_session_core::session_init_params::{
    KeepAliveConf, LinkRxConf, SessionInitParams, TxQueueConf,
};
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::signing_key::SigningKey;
use wz_session_core::sink::{BoxedSink, SampleRef};
use wz_session_core::WhatAmI;
use wz_session_mcu::app_layer::dispatch_to;

use crate::{CoopConfig, Session};
#[cfg(feature = "listen")]
pub(crate) use stated::listened;
pub(crate) use stated::Stated;

#[cfg(feature = "link-takeover")]
std::thread_local! {
    /// The answer of the package this thread opens its sessions under
    /// ([`under_takeover_package`]), or none: the build's own.
    static TAKEOVER_PACKAGE: core::cell::Cell<
        Option<Option<wz_session_core::link_admission::TakesOver>>,
    > = const { core::cell::Cell::new(None) };
}

/// The answer of the package a session this thread opens is under, where a test opens it under one
/// of its own ([`under_takeover_package`]).
#[cfg(feature = "link-takeover")]
pub(crate) fn takeover_package() -> Option<Option<wz_session_core::link_admission::TakesOver>> {
    TAKEOVER_PACKAGE.with(core::cell::Cell::get)
}

/// What `opening` returns, each session it opens on this thread under the package `P` as though its
/// `link-takeover` were `package`: a test's package stands where the build's slot states no
/// answer, and so where the build's domain cannot hold `package`. The sessions opened after it are
/// the build's own again.
#[cfg(all(
    feature = "link-takeover",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
pub(crate) fn under_takeover_package<P: wz_session_core::package_face::Package, R>(
    opening: impl FnOnce() -> R,
) -> R {
    use wz_session_core::link_admission::takeover_by;
    use wz_session_core::policy::LinkTakeover;
    TAKEOVER_PACKAGE.with(|answer| answer.set(Some(takeover_by::<P>(LinkTakeover::Package))));
    let opened = opening();
    TAKEOVER_PACKAGE.with(|answer| answer.set(None));
    opened
}

/// The host's links as [`host_links`] makes them: counted as the engine's sessions count the parts
/// of a link ([`crate::LinkCount`]), each held by one owner, its session's sink, as the engine's
/// form holds a link, read as the one type the engine composes of them
/// (`ComposedLinks::Closed`), and drawing from the host's source.
pub(crate) type HostLinks = <<wz_runtime_posix::host::Links<crate::LinkCount> as crate::ComposedLinks>::Closed as crate::ComposedLinks>::Drawing<host::Entropy>;

/// The host's links bound on `local`, whose `tcp/` dial is `dial`, counted as the engine's
/// sessions count a link's parts and held as its form holds them.
pub(crate) fn host_links(local: impl Into<std::net::IpAddr>, dial: host::TcpDial) -> HostLinks {
    wz_runtime_posix::host::Links::new(local, dial)
        .counted_by::<crate::LinkCount>()
        .closed()
        .drawing()
}

/// The common name of the subject of the server certificate of [`tls_material`].
#[cfg(all(
    feature = "push",
    feature = "listen",
    any(
        feature = "quic",
        all(
            feature = "threads",
            any(feature = "tls-rustls", feature = "tls-mbedtls")
        )
    )
))]
pub(crate) const SERVER_COMMON_NAME: &str = "router.example";

/// How many Interests the read passed and how many it handed (`DirectSink::passes_interests`), of
/// one that came to a link that answers none: a build that counts its records hands each.
#[cfg(wz_initial_final)]
pub(crate) const PASSED_AND_HANDED: (usize, usize) = if cfg!(feature = "transport-stats") {
    (0, 1)
} else {
    (1, 0)
};

/// [`PASSED_AND_HANDED`] over a link that may lose a declaration: a build that asks again for what a
/// link lost hands each, as one may ask for the key of a lost declaration, and a build that asks for
/// nothing passes it as over any other link.
#[cfg(wz_initial_final)]
pub(crate) const PASSED_AND_HANDED_LOSSY: (usize, usize) =
    if wz_session_core::sn::LOST_DECLARATIONS_ARE_ASKED {
        (0, 1)
    } else {
        PASSED_AND_HANDED
    };

/// The TLS block of both ends of a test's secure link (`tls/`, `quic/`): the roots of an
/// authority, and the chain and key of a server it issued for 127.0.0.1, named
/// [`SERVER_COMMON_NAME`], which a dial of that address checks.
#[cfg(all(
    feature = "push",
    feature = "listen",
    any(
        feature = "quic",
        all(
            feature = "threads",
            any(feature = "tls-rustls", feature = "tls-mbedtls")
        )
    )
))]
pub(crate) fn tls_material() -> wz_platform::tls_material::CapiTlsConfig {
    tls_material_ending(None)
}

/// [`tls_material`] whose server's certificate ends at the Unix second `ends_at`, when one is
/// given: with none, at the date the issuer gives a certificate it is told none for.
#[cfg(all(
    feature = "push",
    feature = "listen",
    any(
        feature = "quic",
        all(
            feature = "threads",
            any(feature = "tls-rustls", feature = "tls-mbedtls")
        )
    )
))]
pub(crate) fn tls_material_ending(
    ends_at: Option<u64>,
) -> wz_platform::tls_material::CapiTlsConfig {
    let ca_key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
    let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
    params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    params.key_usages = vec![
        rcgen::KeyUsagePurpose::KeyCertSign,
        rcgen::KeyUsagePurpose::CrlSign,
    ];
    let ca = params.self_signed(&ca_key).expect("a root");
    let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
    let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
    params.subject_alt_names.push(rcgen::SanType::IpAddress(
        std::net::Ipv4Addr::LOCALHOST.into(),
    ));
    params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
    if let Some(ends_at) = ends_at {
        params.not_after =
            rcgen::date_time_ymd(1970, 1, 1) + core::time::Duration::from_secs(ends_at);
    }
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, SERVER_COMMON_NAME);
    let cert = params.signed_by(&key, &ca, &ca_key).expect("a server");
    wz_platform::tls_material::CapiTlsConfig {
        root_ca_pem: Some(ca.pem().into_bytes()),
        listen_cert_pem: Some(cert.pem().into_bytes()),
        listen_key_pem: Some(key.serialize_pem().into_bytes().into()),
        verify_name_on_connect: true,
        ..wz_platform::tls_material::CapiTlsConfig::default()
    }
}

/// The program's transport as the engine's links, counted as its sessions count a link's parts and
/// held as its form holds them. Used by the group's tests, the listener's and the publishing client's
/// over the program's transport, so built only with one of them.
/// They draw from a source of `E`: the host's, or the seed's of a simulation.
#[cfg(all(
    feature = "app-transport",
    any(feature = "group", feature = "listen", feature = "push")
))]
pub(crate) type AppLinks<E = host::Entropy> =
    crate::app_link::AppLinks<crate::LinkCount, crate::app_link::AppSockets, E>;

/// The links over `transport`, counted as the engine's sessions count a link's parts and held as
/// its form holds them, drawing from a source of `E`.
#[cfg(all(
    feature = "app-transport",
    any(feature = "group", feature = "listen", feature = "push")
))]
pub(crate) fn app_links<E: wz_session_core::entropy::EntropyHolding + Send + 'static>(
    transport: wz_session_core::app_transport::SessionTransport,
) -> AppLinks<E> {
    crate::app_link::AppLinks::new(transport)
        .counted_by::<crate::LinkCount>()
        .drawing::<E>()
}

const LOOPBACK: [u8; 4] = [127, 0, 0, 1];

/// The group the tests of an open name in its config.
const A_GROUP: &str = "udp/239.7.7.7:7447#iface=lan7";

/// The identity of the advanced publisher the router stands in for, and the key its cache and its
/// liveliness token share (`<base>/@adv/pub/<zid in hex>/<eid>/_`).
#[cfg(all(
    feature = "advanced",
    feature = "ticker",
    feature = "query",
    feature = "liveliness"
))]
const ADVANCED_PUBLISHER_ZID: [u8; 1] = [0x02];
#[cfg(all(
    feature = "advanced",
    feature = "ticker",
    feature = "query",
    feature = "liveliness"
))]
const ADVANCED_PUBLISHER_EID: u32 = 7;
#[cfg(all(
    feature = "advanced",
    feature = "ticker",
    feature = "query",
    feature = "liveliness"
))]
const ADVANCED_PUBLISHER_KEY: &str = "demo/data/@adv/pub/2/7/_";

type Engine = Session<HostLinks, host::Clock>;

/// A queryable's callback that answers each query it is handed with what `answer` writes into a
/// responder of it, through the engine `engine` holds, reached without holding it, by the query's
/// row: how a test's queryable that answers inside its callback is declared.
#[cfg(feature = "queryable")]
pub(crate) fn answering<H>(
    engine: &H,
    answer: impl Fn(
            &wz_session_core::query_sink::QueryRef<'_>,
            &mut dyn wz_session_core::query_sink::ReplyOut,
        ) + Send
        + Sync
        + 'static,
) -> wz_capi_port::QueryableSink
where
    H: wz_capi_port::EngineHolder,
    H::Handle: 'static,
{
    let session = H::downgrade(engine);
    wz_capi_port::QueryableSink::shared(move |query, row, _queryable| {
        if let Some(engine) = H::upgrade(&session) {
            let answered = wz_capi_port::answer_query(&*engine, row, query.keyexpr, &mut |out| {
                answer(query, out)
            });
            assert_eq!(
                answered,
                Ok(()),
                "the query a callback is handed has a route"
            );
        }
    })
}

/// The id of the declaration `hold` holds, read at its row's count; `0` for a hold of nothing.
// Every hold a test reads is of an engine that test holds open past the read, which is the
// read's contract; one helper says so once for every test.
fn held_mapping(hold: &wz_capi_port::KeyHold) -> wz_session_core::wire_id::ExprId {
    // SAFETY: the engine the hold was taken of stands for the test that reads it.
    unsafe { hold.mapping_id() }
}

/// How an entity of a test that is told on the caller's key and retracted by it states its key: its
/// own declaration covers `cut` of it, the caller's being `held`.
fn own_key(
    cut: wz_capi_port::OwnPrefix,
    held: Option<wz_capi_port::HeldDeclaration>,
) -> wz_session_core::session_tables::own_key::KeyStated {
    wz_session_core::session_tables::own_key::KeyStated {
        cut,
        held,
        retracts: true,
        announced: true,
        gated: true,
        needs_link: false,
        owner: core::ptr::null(),
    }
}

/// How a publisher of a test states its key: its own declaration covers the whole of it, the
/// caller's being `held`, and its filter's Interest names it and ends by its id alone.
fn filter_key(
    held: Option<wz_capi_port::HeldDeclaration>,
) -> wz_session_core::session_tables::own_key::KeyStated {
    wz_session_core::session_tables::own_key::KeyStated {
        cut: wz_capi_port::OwnPrefix::Whole,
        held,
        retracts: false,
        announced: false,
        gated: true,
        needs_link: false,
        owner: core::ptr::null(),
    }
}

/// What a client's publisher that sends with `levels` asks of its row: a filter that always asks,
/// for an aggregated answer, its put of nothing of its own going the plain way where `plain`.
fn publisher_ask<'k>(
    levels: wz_session_core::qos::QosLevels,
    plain: bool,
) -> wz_session_core::session_tables::own_key::FilterAsk<'k> {
    use wz_session_core::session_tables::own_key::{Asking, FilterAsk};
    let publishers = wz_session_core::session_tables::Plane::Subscribers;
    let mut ask = FilterAsk::new(publishers, levels.to_bits(), Asking::Always);
    ask.aggregate = true;
    ask.plain = plain;
    ask
}

/// The levels of a put with no options of its own that goes to `destination`.
fn levels_to(destination: Locality) -> wz_session_core::qos::QosLevels {
    wz_session_core::qos::QosLevels::of_options(&PublishOptions::put().with_locality(destination))
}

/// The id of the declaration the loan at `words` is lent with; `0` for none.
// Every loan a test reads is of a record that test holds standing past the read.
fn lent_id(
    words: core::ptr::NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>,
) -> wz_session_core::wire_id::ExprId {
    // SAFETY: the words are a standing record's loan, written as the record was made.
    unsafe { wz_session_core::session_tables::KeyLoan::lent_with(words) }.map_or(0, |own| own.id())
}

/// What the loan at `words` lends, read where the engine lent it
/// ([`KeyLoan::lend`](wz_session_core::session_tables::KeyLoan::lend)): the text, the id of the
/// declaration it is lent with, read at the row it names (`0` for none), and how many bytes of
/// the key the declaration covers, read there too ([`Session::key_covers`]).
// Every loan a test reads is of a record that test holds standing past the read.
fn lent_of(
    words: core::ptr::NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>,
) -> (String, wz_session_core::wire_id::ExprId, usize) {
    // SAFETY: the words are a standing record's loan, written as the record was made; a non-zero
    // count is the head of the declaration's row, which the record holds while it stands.
    unsafe {
        // The word read as the pointer it was written as, not as a number.
        let row = words
            .cast::<Option<core::ptr::NonNull<wz_session_core::session_tables::KeyexprFacts>>>()
            .add(2)
            .read();
        let (id, covers) = row.map_or((0, 0), |at| (at.as_ref().id(), Engine::key_covers(at)));
        (
            wz_session_core::session_tables::KeyLoan::lent_text(words).to_owned(),
            id,
            covers,
        )
    }
}

/// The lease a router stand-in's session advertises unless its node states another.
const ROUTER_LEASE_MS: u64 = 10_000;

/// The size of a request id a stand-in's INIT states unless its node states another, as its code
/// there: 32 bits.
const STAND_IN_IDS: u8 = 2;

pub(crate) fn params(whatami: WhatAmI, zid: u8) -> SessionInitParams {
    SessionInitParams {
        whatami,
        zid: [zid; 4].into(),
        seq_num_res: wz_session_core::policy::SnResolution::Bits32,
        req_id_res: STAND_IN_IDS,
        batch_size: 1024,
        lease_ms: ROUTER_LEASE_MS,
        keep_alive: KeepAliveConf::PICO,
        initial_sn: 0,
        cookie: Default::default(),
        tx_queue: TxQueueConf::of_snapshot(
            &wz_session_core::policy::SessionPolicy::defaults(),
            &wz_session_core::limits::SessionLimits::BUILD,
        ),
        link_rx: LinkRxConf::default(),
        policy: wz_session_core::policy::SessionPolicy::defaults(),
        limits: wz_session_core::limits::SessionLimits::BUILD,
        cookie_signing_key: SigningKey::new(vec![7u8; 32]).expect("key").into(),
        region: None,
    }
}

/// What the test tells the router to do.
enum Command {
    DeclareSubscriber(wz_session_core::wire_id::EntityId, &'static str),
    /// Answer Interest `.0` with subscriber `.1` on the key `.2`, stamped with the Interest, as a
    /// router answers one: the stand-in is then a peer that answers the session's Interests.
    #[cfg(all(feature = "push", feature = "declare"))]
    AnswerSubscriber(u64, wz_session_core::wire_id::EntityId, &'static str),
    /// Send the message as it is: one no session of this library writes
    /// (`tests::vouched_peer` builds it).
    #[cfg(all(
        feature = "shared-key-ids",
        feature = "push",
        feature = "listen",
        feature = "declare",
        feature = "query",
        feature = "queryable",
        feature = "liveliness-get"
    ))]
    Say(Box<NetworkMessage>),
    /// Declare queryable `.0` on the key, complete as `.2` says. Declared only: it answers
    /// nothing, which is all a test of what matches needs. Only the builds whose tests watch or
    /// match a peer's queryables send it: a key's matching listener, a querier's key told as it first
    /// matches, the names of keys by shared ids, a declaration watch of the queryables, a cache a
    /// peer that ended its declarations is asked at.
    #[cfg(any(
        feature = "key-matching-listener",
        all(
            feature = "push",
            feature = "listen",
            feature = "query",
            feature = "queryable",
            any(
                feature = "local-queryable",
                all(feature = "shared-key-ids", feature = "liveliness-get")
            )
        ),
        all(
            any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ),
            any(feature = "query", feature = "queryable")
        ),
        all(
            feature = "advanced",
            feature = "link-facts",
            feature = "listen",
            feature = "liveliness",
            feature = "push",
            feature = "query",
            feature = "ticker"
        )
    ))]
    DeclareQueryable(wz_session_core::wire_id::EntityId, &'static str, bool),
    /// Send that queryable `.0` went. Sent by the tests of what matches a peer's queryables and by
    /// those of a watch of them.
    #[cfg(any(
        feature = "key-matching-listener",
        all(
            any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ),
            any(feature = "query", feature = "queryable")
        )
    ))]
    UndeclareQueryable(u64),
    #[cfg(feature = "push")]
    Push(&'static str, &'static [u8]),
    /// [`Command::Push`] on the best-effort channel. Sent only by the tests of the faces' Routers
    /// (`tests::face_routers`), and compiled where they are.
    #[cfg(all(feature = "listen", feature = "push"))]
    PushBestEffort(&'static str, &'static [u8]),
    /// Push `.1` samples on the key in one batch window, so that one frame carries them all; the
    /// payload of each is its index.
    #[cfg(feature = "push")]
    PushBatch(&'static str, u8),
    /// [`Command::Push`] stamped with a time by the router.
    #[cfg(feature = "push")]
    PushStamped(&'static str, &'static [u8]),
    /// Push `.1` on the key, or delete the key where there is none, with the attachment `.2` where
    /// there is one. Sent only by the tests of the runs of Pushes (`tests::push_runs`), and compiled
    /// where they are.
    #[cfg(wz_push_runs)]
    PushAttached(&'static str, Option<&'static [u8]>, Option<&'static [u8]>),
    /// Push each of `.1` on the key in one batch window, so that one frame carries them all. Sent
    /// where [`Command::PushAttached`] is.
    #[cfg(wz_push_runs)]
    PushEach(&'static str, Vec<Said>),
    /// Push on each key of `.0` in one batch window, so that one frame carries them all, the place
    /// of each its payload: a key whole where its id is 0, and else the router's id with what follows
    /// it. Sent where [`Command::PushAttached`] is.
    #[cfg(wz_push_runs)]
    PushNamed(Vec<(wz_session_core::wire_id::ExprId, Option<&'static str>)>),
    /// Two Pushes naming id `.0` of the router's space, the place of each its payload, and behind them
    /// what each of `.1` says of that id, a key it declares or that it undeclares it, in one batch window,
    /// so that one frame carries them all. Sent where [`Command::PushAttached`] is.
    #[cfg(wz_push_runs)]
    PushThenName(
        wz_session_core::wire_id::ExprId,
        &'static [Option<&'static str>],
    ),
    /// Push `.1` naming id `.0` in the RECEIVER's space, as a zenoh router does for a subscriber it
    /// routes to once the subscriber has declared a key expression to it: the id is one the
    /// session under test declared, and the key is what that declaration says.
    #[cfg(feature = "push")]
    PushReceiverAlias(wz_session_core::wire_id::ExprId, &'static [u8]),
    /// From now on, answer each Push that reaches the stand-in in the turn that read it, with a
    /// Push naming id `.0` in the RECEIVER's space, as a router routes another node's answer to a
    /// put back within the time the put takes to return. Sent only by the tests of a routed ping
    /// (`tests::routed_ping`), and compiled where they are.
    #[cfg(all(feature = "threads", feature = "push"))]
    AnswerPushes(wz_session_core::wire_id::ExprId),
    /// Answer Interest `.0` as a zenoh router answers a client's aggregated Interest on a key the
    /// client declared as id `.2` of its own space while a subscriber of another node matches it:
    /// in one batch window, so that one frame carries both, subscriber `.1` on that id of the
    /// RECEIVER's space with no suffix, stamped with the Interest, then the Interest's final. Sent
    /// only by the tests of a routed ping (`tests::routed_ping`), and compiled where they are.
    #[cfg(all(feature = "threads", feature = "push", feature = "liveliness-get"))]
    AnswerSubscriberByAlias(u64, u64, wz_session_core::wire_id::ExprId),
    /// Declare the key `.1` under id `.0` in the router's own space, as a peer that names its
    /// keys by alias does.
    #[cfg(any(
        feature = "push",
        all(feature = "listen", feature = "interest-answer", feature = "queryable")
    ))]
    DeclareKeyexpr(wz_session_core::wire_id::ExprId, &'static str),
    /// Declare subscriber `.1` on the key id `.0` of the sender's space names, with no suffix.
    /// Sent only by the tests of a filter's scope (`tests::filter_scope`), and compiled where they
    /// are, as the next.
    #[cfg(all(feature = "push", feature = "listen", feature = "declare"))]
    DeclareSubscriberById(
        wz_session_core::wire_id::ExprId,
        wz_session_core::wire_id::EntityId,
    ),
    /// In one batch window: undeclare id `.0` of the sender's space, then declare the key `.1`
    /// under it.
    #[cfg(all(feature = "push", feature = "listen", feature = "declare"))]
    RebindKeyexpr(wz_session_core::wire_id::ExprId, &'static str),
    /// Push `.1` naming id `.0` of the router's space with no suffix, as a peer that declared the
    /// key by alias does. Sent only by the tests of the receive key plans (`tests::in_place`), and
    /// compiled where they are.
    #[cfg(all(feature = "push", feature = "rx-key-plans"))]
    PushAlias(wz_session_core::wire_id::ExprId, &'static [u8]),
    /// Push `.2` naming id `.0` of the router's space with `.1` after it, where there is one. Sent
    /// only by the tests of keys named by number, and compiled where the least of them is
    /// (`tests::dropped`, and the router's `tests::router_role`).
    #[cfg(all(feature = "push", any(feature = "query", feature = "router")))]
    PushById(
        wz_session_core::wire_id::ExprId,
        Option<&'static str>,
        &'static [u8],
    ),
    /// In one batch window, so that one frame carries all three: push `.1` naming id `.0` of the
    /// router's space with no suffix, undeclare the id, and push `.1` on it again, which the
    /// receiver can no longer resolve.
    #[cfg(feature = "push")]
    PushAliasThenUndeclare(wz_session_core::wire_id::ExprId, &'static [u8]),
    /// As zenoh-pico's `z_put` example sends them, each in a batch of its own and nothing between
    /// them: declare the key `.1` under id `.0` of the sender's space, push `.2` naming that id
    /// with no suffix, undeclare the id, then close the session and stop. Sent only by the tests of
    /// a client's declared put (`tests::declared_put`), and compiled where they are.
    #[cfg(all(feature = "push", feature = "listen"))]
    DeclaredPutThenClose(
        wz_session_core::wire_id::ExprId,
        &'static str,
        &'static [u8],
    ),
    /// In one batch window, so that one frame carries both: push `.2` on the key `.1`, then
    /// retract subscriber `.0` of the router's.
    #[cfg(feature = "push")]
    PushThenUndeclareSubscriber(u64, &'static str, &'static [u8]),
    /// In one batch window: declare the key `.1` under id `.0` of the router's space, push `.2`
    /// naming the id, send a KeepAlive and push `.3` naming the id again. The KeepAlive drains the
    /// open batch before it, so the declaration and the first Push share a frame and the second
    /// Push follows the KeepAlive.
    #[cfg(feature = "push")]
    DeclarePushKeepAlivePush(
        wz_session_core::wire_id::ExprId,
        &'static str,
        &'static [u8],
        &'static [u8],
    ),
    /// Declare each subscriber `.0` names, id and key, in one batch window, so that one frame
    /// carries them all.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    DeclareSubscriberBatch(&'static [(wz_session_core::wire_id::EntityId, &'static str)]),
    /// Send the final of the initial declarations, as a peer does once it has declared what it
    /// held when the link came up.
    #[cfg(any(
        all(
            feature = "push",
            any(feature = "listen", feature = "std"),
            feature = "declare"
        ),
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event",
        feature = "declaration-sync-lose-link"
    ))]
    FinishInitial,
    /// Spend the next number of the reliable channel and send nothing on it: the next reliable
    /// frame is one past the number its peer expects after a frame, a jump of the channel.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event",
        all(feature = "push", any(feature = "query", feature = "router"))
    ))]
    SkipReliable,
    /// [`Command::SkipReliable`] of the best-effort channel. Sent only by the tests of what a get
    /// hears of a loss (`tests::dropped`), and compiled where they are.
    #[cfg(all(feature = "listen", feature = "push", feature = "query"))]
    SkipBestEffort,
    /// Declare each subscriber and each token named, id and key, as an answer to Interest `ask`, and
    /// end that answer where `whole`.
    #[cfg(all(
        feature = "lost-declarations-asked",
        feature = "push",
        feature = "udp-listen",
        feature = "query",
        feature = "queryable",
        feature = "connectivity",
        feature = "liveliness"
    ))]
    SayAgain {
        ask: u64,
        subscribers: &'static [(u64, &'static str)],
        tokens: &'static [(u64, &'static str)],
        whole: bool,
    },
    /// From now on answer each Interest with these entities, each key named by the number it was
    /// given before and said no more, as zenoh does.
    #[cfg(all(
        feature = "lost-declarations-asked",
        feature = "push",
        feature = "udp-listen",
        feature = "query",
        feature = "queryable",
        feature = "connectivity",
        feature = "liveliness"
    ))]
    AnswersByNumber(ByNumber),
    /// Close the session and stop, as a router that goes away does.
    Close,
    /// Ask a query of request id `.0` on the key.
    Query(wz_session_core::wire_id::RequestId, &'static str),
    /// Send a Request of id `.0` on the key `.1` whose body is a Put of `.2`, or a Del where
    /// there is none: a publication whose sender asks to be answered with a Final.
    #[cfg(all(feature = "push", feature = "request-put-del"))]
    RequestPublication(
        wz_session_core::wire_id::RequestId,
        &'static str,
        Option<&'static [u8]>,
    ),
    /// Ask a query of request id `.0` on the key `.1`, of the QoS `.2`.
    #[cfg(feature = "queryable")]
    QueryOf(
        wz_session_core::wire_id::RequestId,
        &'static str,
        wz_session_core::sample::QosLevel,
    ),
    /// Ask a query of request id `.0` on the key `.1` that accepts replies under any key
    /// (`_anyke`).
    #[cfg(feature = "queryable")]
    QueryAnyke(wz_session_core::wire_id::RequestId, &'static str),
    /// Ask a query of request id `.0` on the key `.1` whose parameters take `.2` bytes: past a
    /// batch, the Request crosses as a chain of fragments. Sent only in the forms that read a
    /// datagram with no lock of the session's held, and compiled where they are.
    #[cfg(all(wz_owes_answers, not(wz_one_lock)))]
    QueryLong(wz_session_core::wire_id::RequestId, &'static str, usize),
    /// Ask `.1` queries on the key in one batch window, so that one frame carries them all; their
    /// request ids count up from `.0`.
    #[cfg(feature = "queryable")]
    QueryBatch(wz_session_core::wire_id::RequestId, u8, &'static str),
    /// In one batch window, so that one frame carries all three: push on the key `.0`, ask a
    /// query of request id `.1` on the key `.2`, and push on `.0` again.
    #[cfg(all(feature = "push", feature = "queryable"))]
    QueryBetweenPushes(
        &'static str,
        wz_session_core::wire_id::RequestId,
        &'static str,
    ),
    /// In one batch window, so that one frame carries all three: ask a query of request id `.0`
    /// on the key `.1`, push on the key `.2`, and ask a query of request id `.0` + 1 on `.1`.
    #[cfg(all(feature = "push", feature = "queryable"))]
    PushBetweenQueries(
        wz_session_core::wire_id::RequestId,
        &'static str,
        &'static str,
    ),
    /// Ask a query of request id `.0` naming its key by id `.1` in the sender's space, declared
    /// before it or one of the key ids both ends share, and the rest `.2` where one follows. Sent
    /// by the shared key ids' tests (`tests::shared_key_ids`) and by the direct receive's, and
    /// compiled where they are.
    #[cfg(all(
        feature = "queryable",
        any(
            feature = "push",
            all(
                feature = "shared-key-ids",
                feature = "listen",
                feature = "query",
                feature = "threads"
            )
        )
    ))]
    QueryById(
        wz_session_core::wire_id::RequestId,
        wz_session_core::wire_id::ExprId,
        Option<&'static str>,
    ),
    /// Ask a query of request id `.0` naming id `.1` in the RECEIVER's space, as a peer does for a
    /// key the session under test declared to it. Sent only by the tests of a session that becomes a
    /// node (`tests::router_role`), and compiled where they are.
    #[cfg(all(feature = "router", feature = "queryable", feature = "query"))]
    QueryReceiverAlias(
        wz_session_core::wire_id::RequestId,
        wz_session_core::wire_id::ExprId,
    ),
    /// Hold a queryable on the key that answers each query with the payload, on the query's key.
    #[cfg(feature = "query")]
    Answer(&'static str, &'static [u8]),
    /// Hold a queryable on the key `.0` that answers each query, on the query's key, once with each
    /// payload of `.1`, stamped by the router's clock so many ticks past its first stamp.
    #[cfg(all(feature = "push", feature = "query"))]
    AnswerStamped(&'static str, &'static [(u64, &'static [u8])]),
    /// Hold a queryable on the key `.0` that answers each query once on each of the keys `.1`,
    /// each with the payload `.2`, as a get on a wildcard is answered by a key of each.
    #[cfg(feature = "query")]
    AnswerOnKeys(&'static str, &'static [&'static str], &'static [u8]),
    /// Hold a queryable on the key `.0` that answers each query with the replies `.1`, each a key,
    /// the ticks past the router's first stamp it is stamped at, and a payload.
    #[cfg(all(feature = "push", feature = "query"))]
    AnswerOnKeysStamped(&'static str, &'static [(String, u64, &'static [u8])]),
    /// Answer no query from now on, as a peer gone quiet: a frame that carries one is dropped.
    #[cfg(feature = "query")]
    Silence,
    /// Tell the timeout of the query of request id `.0` the stand-in holds, as a node whose own
    /// deadline for it passed does: an Err "Timeout" naming the stand-in as its responder, with no
    /// Final after it, as a node whose Final is still to come.
    #[cfg(feature = "query")]
    TellTimeout(wz_session_core::wire_id::RequestId),
    /// [`Command::TellTimeout`] of request `.0` and then of `.1` in one batch window, so that one
    /// frame carries both.
    #[cfg(feature = "query")]
    TellTimeouts(
        wz_session_core::wire_id::RequestId,
        wz_session_core::wire_id::RequestId,
    ),
    /// Reply `.2` times to request `.0` on the key `.1` in one batch window, so that one frame
    /// carries the replies, with no Final after them.
    #[cfg(feature = "query")]
    ReplyBatch(wz_session_core::wire_id::RequestId, &'static str, u8),
    /// Reply once to request `.0` on the key `.1` and end its replies, both in one frame.
    #[cfg(all(
        feature = "query",
        feature = "queryable",
        feature = "listen",
        feature = "push",
        feature = "threads"
    ))]
    ReplyAndEnd(wz_session_core::wire_id::RequestId, &'static str),
    /// End the replies to request `.0`, asked or not.
    #[cfg(feature = "query")]
    EndReplies(wz_session_core::wire_id::RequestId),
    /// Answer no Interest from now on, as a peer gone quiet: a frame that carries one is dropped
    /// (after it is counted).
    #[cfg(any(
        feature = "liveliness-get",
        all(feature = "std", feature = "push", feature = "declare")
    ))]
    MuteInterests,
    /// End the answer to Interest `.0`, and answer Interest `.1` whole with a token on the key `.2`, all
    /// in one frame.
    #[cfg(all(
        feature = "liveliness-get",
        feature = "queryable",
        feature = "listen",
        feature = "threads"
    ))]
    EndAndAnswer(u64, u64, &'static str),
    /// Answer Interest `.0` with a token on the key `.1` and no DeclFinal.
    #[cfg(all(
        feature = "liveliness-get",
        feature = "queryable",
        feature = "listen",
        feature = "push",
        feature = "threads"
    ))]
    AnswerToken(u64, &'static str),
    /// Answer Interest `.0` whole with a token on the key `.2` and Interest `.1` with the same token, then
    /// put on the key `.3`, all in one frame.
    #[cfg(all(
        feature = "liveliness-get",
        feature = "queryable",
        feature = "listen",
        feature = "push",
        feature = "threads"
    ))]
    AnswerBothAndPut(u64, u64, &'static str, &'static str),
    /// Answer Interest `.0` with token `.1` on the key `.2` and no DeclFinal.
    #[cfg(all(
        feature = "liveliness-get",
        feature = "listen",
        feature = "std",
        feature = "push"
    ))]
    AnswerTokenOf(u64, u64, &'static str),
    /// End the answer to Interest `.0`, as a router does once it told what it holds of it.
    #[cfg(all(feature = "std", feature = "push", feature = "declare"))]
    EndAnswer(u64),
    /// Send the message as it is given, for what no command says: a declaration under an id of the
    /// test's own in answer to an Interest, a retraction naming its id alone. Sent only by the tests
    /// of what an Interest's end takes with it (`tests::answers_end`), and compiled where they are.
    #[cfg(all(feature = "std", feature = "push", feature = "declare"))]
    Tell(wz_session_core::network_message::NetworkMessage),
    /// Hold token `.0` on the key and announce it.
    #[cfg(feature = "liveliness")]
    DeclareToken(wz_session_core::wire_id::EntityId, &'static str),
    /// Retract token `.0`.
    #[cfg(feature = "liveliness")]
    UndeclareToken(u64),
    /// Hold token `.0` on the key without announcing it: a peer learns it only by asking for the
    /// tokens alive.
    #[cfg(feature = "liveliness")]
    HoldToken(u64, &'static str),
    /// Answer each Interest that reaches the stand-in also with token `.0` on the key `.1`,
    /// whatever key the Interest asks: a peer that keeps no rule of the protocol's.
    #[cfg(feature = "liveliness-get")]
    StrayToken(u64, &'static str),
    /// Hold each token `.0` names, id and key, and tell them in one batch window as declarations
    /// of the initial interest, then that interest's Final: what a zenoh-pico peer sends a peer it
    /// meets (`vendor/zenoh-pico/src/session/interest.c` @
    /// `z_result_t _z_interest_push_declarations_to_peer(_z_session_t *zn, void *peer) {`).
    #[cfg(feature = "liveliness-get")]
    InitialTokens(&'static [(u64, &'static str)]),
    /// Tell the encoded link-state list whole, as a node does a new link: one of no entry is what
    /// a zenoh router tells a peer.
    #[cfg(all(feature = "open-plan", feature = "gossip", feature = "liveliness"))]
    TellList(&'static [u8]),
    /// End the initial declarations, of which it made none: the Final of the initial interest, as
    /// a zenoh peer that holds nothing tells a peer it meets.
    #[cfg(all(feature = "open-plan", feature = "gossip", feature = "liveliness"))]
    EndDeclarations,
    /// Push `.1` on the key as the advanced publisher of identity `(zid 2, eid 7)` would, with
    /// sequence number `.2`.
    #[cfg(all(
        feature = "advanced",
        feature = "ticker",
        feature = "query",
        feature = "liveliness"
    ))]
    PushSequenced(&'static str, &'static [u8], u32),
    /// Ask the session, as Interest `.0`, for its subscribers on the key, those it holds now and
    /// those it declares later. Sent by the tests of a link's answer, with and without this
    /// crate's `interest-answer`, which a build that listens or whose session core answers has.
    #[cfg(wz_initial_final)]
    AskSubscribers(u64, &'static str),
    /// Ask the session, as Interest `.0`, for its declarations of the kinds `.2` on the key the
    /// stand-in declared as id `.1` of its own space, those it holds now and those it makes later,
    /// aggregated, with the key expressions: the Interest zenoh-pico's client asks the node it
    /// dials for the write filter of a publisher (the subscribers) or of a querier (the
    /// queryables), which names its key by the sender's mapping with no suffix.
    #[cfg(all(
        feature = "listen",
        feature = "declare",
        any(
            feature = "push",
            all(feature = "interest-answer", feature = "queryable")
        )
    ))]
    AskAggregated(
        u64,
        wz_session_core::wire_id::ExprId,
        wz_session_core::interest_build::InterestKinds,
    ),
    /// Ask the session, as Interest `.0`, for its declarations as `.1` asks, on the key `.2`
    /// named whole: put on the wire as asked, past the rule of what a link of the stand-in's own
    /// role carries (`SessionLinkActions::carries_interest`), since the node it stands in for may
    /// ask what a wz node of that role does not, such as a CURRENT Interest of entities, which
    /// zenoh's receivers drop and zenoh-pico's answer.
    #[cfg(any(
        all(feature = "listen", feature = "interest-answer"),
        all(
            feature = "std",
            feature = "interest-answer",
            feature = "query",
            feature = "queryable",
            feature = "push",
            debug_assertions,
            wz_dial_alone
        )
    ))]
    Ask(
        u64,
        wz_session_core::session_actions::InterestAsk,
        &'static str,
    ),
    /// Interest `.0` as `.1` says on key `.2`, and the declaration of a subscriber of id `.3` on key
    /// `.4` behind it, in one batch window, so that one frame carries both.
    #[cfg(all(
        feature = "listen",
        feature = "push",
        feature = "interest-answer",
        feature = "liveliness",
        feature = "remote-declaration-watch"
    ))]
    AskThenSubscribe(
        u64,
        wz_session_core::session_actions::InterestAsk,
        &'static str,
        wz_session_core::wire_id::EntityId,
        &'static str,
    ),
    /// CURRENT Interests for subscriber declarations, each of id `.0` on key `.1`, made in one
    /// batch window, so that one frame carries them all: what the tests of an id asked again in a
    /// frame send (`repeated-current-interest`).
    #[cfg(all(
        feature = "std",
        feature = "interest-answer",
        any(feature = "listen", wz_dial_alone),
        feature = "query",
        feature = "queryable",
        feature = "push",
        debug_assertions,
        wz_place_waits
    ))]
    AskInFrame(Vec<(u64, &'static str)>),
    /// End Interest `.0`, which the stand-in asked.
    #[cfg(any(
        all(feature = "listen", feature = "interest-answer"),
        all(
            feature = "std",
            feature = "interest-answer",
            feature = "query",
            feature = "queryable",
            feature = "push",
            debug_assertions,
            wz_dial_alone
        )
    ))]
    EndInterest(u64),
    /// Hold the cache of that advanced publisher: a queryable on its `@adv` key that answers as
    /// the publisher's own cache does, out of the samples with the sequence numbers `.0`, each
    /// carrying its number as its payload. The selectors it is asked are recorded.
    #[cfg(all(
        feature = "advanced",
        feature = "ticker",
        feature = "query",
        feature = "liveliness"
    ))]
    HoldCache(&'static [u8]),
    /// [`Command::HoldCache`] whose sample of the number `.1` is a delete.
    #[cfg(all(
        feature = "advanced",
        feature = "ticker",
        feature = "query",
        feature = "liveliness"
    ))]
    HoldCacheDeleting(&'static [u8], u8),
    /// Hold a cache at the advanced publisher's key `.0` whose samples, one for each number of
    /// `.1` carried as its payload, say no source: the cache of a publisher that numbers nothing.
    #[cfg(all(
        feature = "advanced",
        feature = "ticker",
        feature = "query",
        feature = "liveliness"
    ))]
    HoldUnnumberedCache(&'static str, &'static [u8]),
    /// Push `.1` on the key stamped with the time `.2` by the clock of the one-byte id `.3`, and no
    /// source: a sample of an advanced publisher that stamps and does not number.
    #[cfg(all(
        feature = "advanced",
        feature = "ticker",
        feature = "query",
        feature = "liveliness",
        feature = "push"
    ))]
    PushStampedBy(&'static str, &'static [u8], u64, u8),
}

/// What one Push of a frame says beside its key ([`Command::PushEach`]): its payload, none of a
/// deletion, its time, the packed id and the schema of its encoding, the zid and the number of its
/// source, and its attachment.
#[cfg(wz_push_runs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Said {
    payload: Option<&'static [u8]>,
    time: Option<u64>,
    encoding: Option<(u32, Option<&'static [u8]>)>,
    source: Option<(&'static [u8], u32)>,
    attachment: Option<&'static [u8]>,
}

impl Command {
    /// Whether the stand-in stops once it did the command, its end let go of.
    fn ends_the_stand_in(&self) -> bool {
        match self {
            Self::Close => true,
            #[cfg(all(feature = "push", feature = "listen"))]
            Self::DeclaredPutThenClose(..) => true,
            _ => false,
        }
    }
}

/// The name [`Seen::declaration_order`] gives the declaration `body`: its kind, as zenoh names it,
/// and `other` for a kind no test of the order reads.
#[cfg(all(
    feature = "liveliness",
    any(feature = "push", feature = "listen", wz_initial_final)
))]
fn declaration_kind(body: &wz_codecs::declare::DeclareViewVariant<'_>) -> &'static str {
    use wz_codecs::declare::DeclareViewVariant as V;
    match body {
        V::CodecZenohDeclKexpr(_) => "keyexpr",
        V::CodecZenohUndeclKexpr(_) => "undeclare-keyexpr",
        V::CodecZenohDeclSubscriber(_) => "subscriber",
        V::CodecZenohUndeclSubscriber(_) => "undeclare-subscriber",
        V::CodecZenohDeclQueryable(_) => "queryable",
        V::CodecZenohDeclToken(_) => "token",
        V::CodecZenohUndeclToken(_) => "undeclare-token",
        V::CodecZenohDeclFinal(_) => "final",
        _ => "other",
    }
}

/// The name [`Seen::entity_changes`] gives the declaration `body` where it declares or retracts a
/// subscriber, a queryable or a token, and `None` for any other.
#[cfg(feature = "push")]
fn entity_change(body: &wz_codecs::declare::DeclareViewVariant<'_>) -> Option<&'static str> {
    use wz_codecs::declare::DeclareViewVariant as V;
    Some(match body {
        V::CodecZenohDeclSubscriber(_) => "subscriber",
        V::CodecZenohUndeclSubscriber(_) => "undeclare-subscriber",
        V::CodecZenohDeclQueryable(_) => "queryable",
        V::CodecZenohUndeclQueryable(_) => "undeclare-queryable",
        V::CodecZenohDeclToken(_) => "token",
        V::CodecZenohUndeclToken(_) => "undeclare-token",
        _ => return None,
    })
}

/// What an Interest asks, as its peer reads it: whether it asks for what is declared now, whether
/// for what is declared later, and its options byte, whose bits
/// `wz_session_core::interest_build::InterestKinds` names.
#[cfg(feature = "listen")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InterestShape {
    current: bool,
    future: bool,
    options: u8,
}

/// The shape of the Interest whose arm is `arm`, `None` for a Final, which carries no arm.
#[cfg(feature = "listen")]
fn interest_shape(
    arm: &Option<
        wz_codecs::interest::InterestHeaderCOrF<wz_codecs::interest_body::InterestBodyView<'_>>,
    >,
) -> Option<InterestShape> {
    use wz_codecs::interest::InterestHeaderCOrF as Arm;
    arm.as_ref().map(|arm| {
        let (current, future, body) = match arm {
            Arm::C { body } => (true, false, body),
            Arm::CF { body } => (true, true, body),
            Arm::F { body } => (false, true, body),
        };
        InterestShape {
            current,
            future,
            options: body.header,
        }
    })
}

/// What reached the router.
#[derive(Default)]
struct Seen {
    declares: usize,
    /// Each declaration and retraction of a subscriber, a queryable or a token the router was told,
    /// as [`entity_change`] names it, with how many samples the router had received when it
    /// arrived, in the order they arrived: what a test reads whether a declaration came whole
    /// behind a put by (`tests::short_writes`).
    #[cfg(feature = "push")]
    entity_changes: Vec<(&'static str, usize)>,
    /// Whether the router's session read a Close of its peer, rather than the end of its link
    /// alone.
    #[cfg(feature = "push")]
    read_a_close: bool,
    /// The id of each subscriber the router was declared, in the order the declarations arrived.
    subscribers: Vec<u64>,
    /// The id of each queryable the router was declared, in the order the declarations arrived.
    #[cfg(feature = "queryable")]
    queryables: Vec<u64>,
    /// The kind of each key expression and subscriber declaration the router was told, in the
    /// order they arrived: what the replay's order of kinds is read by.
    declared_kinds: Vec<&'static str>,
    /// The place among the declarations of each `DeclareFinal` of the initial interest the router
    /// was told: the count of declarations that had arrived with it, itself included.
    initial_finals: Vec<usize>,
    /// The kind of every declaration the router was told, in the one order they arrived
    /// (`declaration_kind`): what a test reads the whole wire order of a session's declarations by.
    #[cfg(all(
        feature = "liveliness",
        any(feature = "push", feature = "listen", wz_initial_final)
    ))]
    declaration_order: Vec<&'static str>,
    /// How many declarations the router had been told as each Interest came.
    #[cfg(all(feature = "liveliness", feature = "interest-answer"))]
    declares_before_interests: Vec<usize>,
    /// The id of each subscriber the router was told went, in the order the retractions arrived
    /// (the direct read's tests read it).
    undeclared_subscribers: Vec<u64>,
    /// The id of each queryable the router was told went, in the order the retractions arrived.
    #[cfg(any(
        all(
            feature = "router",
            feature = "interest-answer",
            feature = "query",
            feature = "queryable",
            feature = "local-queryable"
        ),
        all(feature = "listen", feature = "interest-answer", feature = "queryable")
    ))]
    undeclared_queryables: Vec<u64>,
    /// Each subscriber's declaration (`true`) and retraction (`false`) the router was told, by
    /// id, in the one order they arrived in.
    subscriber_changes: Vec<(bool, u64)>,
    /// The id of each key expression the router was declared, in the order the declarations
    /// arrived.
    keyexprs: Vec<u64>,
    /// The id of each key expression the router was told went, in the order the retractions
    /// arrived.
    undeclared_keyexprs: Vec<u64>,
    /// How each Push the router was sent named its key on the wire: its id and the rest after it,
    /// in the order they arrived.
    #[cfg(feature = "push")]
    push_keys: Vec<(wz_session_core::wire_id::ExprId, Option<String>)>,
    /// The QoS each Push the router was sent carried, the wire's default where it left the
    /// extension out, in the order they arrived.
    #[cfg(feature = "push")]
    push_qos: Vec<wz_session_core::sample::QosLevel>,
    /// The id each Push the router was sent named its key by where no declaration of that id had
    /// reached the router before it, in the order they arrived: a put that overtook the
    /// declaration it names, which the router's peer cannot resolve.
    #[cfg(feature = "push")]
    undeclared_pushes: Vec<wz_session_core::wire_id::ExprId>,
    /// How each query the session asked named its key on the wire: its id and the rest after it,
    /// in the order they arrived.
    #[cfg(feature = "query")]
    request_wire: Vec<(wz_session_core::wire_id::ExprId, Option<String>)>,
    /// As `undeclared_pushes`, of the queries.
    #[cfg(feature = "query")]
    undeclared_requests: Vec<wz_session_core::wire_id::ExprId>,
    interests: usize,
    /// The id of each Interest the router was sent, in the order they arrived.
    interest_ids: Vec<u64>,
    /// The shape of each Interest the router was sent, in the order they arrived, `None` for a
    /// Final (`tests::wire_legality` reads which of them the stand-in's role refuses).
    #[cfg(feature = "listen")]
    interest_shapes: Vec<Option<InterestShape>>,
    /// Each message the router was sent that names a key, in the order they arrived, with the id
    /// it names the key by (0 for a whole key; a key expression declaration's own id): what a
    /// link under `on-use` declares and when (`tests::declare_on_use` reads it).
    #[cfg(feature = "keyexpr-declare-on-use")]
    on_use_wire: Vec<(&'static str, u64)>,
    /// The Interest each subscriber declaration that answers one names, in the order they arrived.
    #[cfg(wz_initial_final)]
    subscriber_answers: Vec<u64>,
    /// The Interest each declaration Final names, in the order they arrived.
    #[cfg(wz_initial_final)]
    interest_finals: Vec<u64>,
    /// The Interest the envelope of each subscriber declaration names (`None` for none), in the
    /// order they arrived: what the push to a new peer is read by (`tests::replay`).
    #[cfg(wz_initial_final)]
    subscriber_envelopes: Vec<Option<u64>>,
    /// How each subscriber declaration names its key on the wire, in the order they arrived: the
    /// id of the key expression declaration (`0` for none) and the suffix, `None` for none
    /// (`tests::replay` reads it).
    subscriber_names: Vec<(u16, Option<String>)>,
    /// Each subscriber declaration the router was told: the Interest it answers (`None` for none),
    /// its id and its key where the declaration names it whole, in the order they arrived
    /// (`tests::link_interest` reads it).
    #[cfg(any(
        all(feature = "listen", feature = "interest-answer"),
        all(
            feature = "std",
            feature = "interest-answer",
            feature = "query",
            feature = "queryable",
            feature = "push",
            debug_assertions,
            wz_dial_alone
        )
    ))]
    subscribers_told: Vec<(Option<u64>, u64, Option<String>)>,
    /// The Interest each queryable declaration that answers one names, with whether it says the
    /// queryable is complete, in the order they arrived (`tests::link_interest` reads it).
    #[cfg(all(feature = "listen", feature = "interest-answer", feature = "queryable"))]
    queryable_answers: Vec<(u64, bool)>,
    /// Each queryable declaration the router was told: the Interest it answers (`None` for none)
    /// and its id, in the order they arrived (`tests::link_interest` reads it).
    #[cfg(all(feature = "listen", feature = "interest-answer", feature = "queryable"))]
    queryables_told: Vec<(Option<u64>, u64)>,
    /// Each queryable's declaration (`true`) and retraction (`false`) the router was told, by id, in
    /// the one order they arrived in (`tests::link_interest` reads it).
    #[cfg(all(feature = "listen", feature = "interest-answer", feature = "queryable"))]
    queryable_changes: Vec<(bool, u64)>,
    /// Each token declaration the router was told: the Interest it answers (`None` for none) and
    /// its id, in the order they arrived (`tests::link_interest` reads it).
    #[cfg(all(
        feature = "listen",
        feature = "interest-answer",
        feature = "liveliness"
    ))]
    tokens_told: Vec<(Option<u64>, u64)>,
    /// The id of each token the router was told went, in the order the retractions arrived.
    #[cfg(all(
        feature = "listen",
        feature = "interest-answer",
        feature = "liveliness"
    ))]
    undeclared_tokens: Vec<u64>,
    /// Each token's declaration (`true`) and retraction (`false`) the router was told, by id, in
    /// the one order they arrived in (`tests::congestion` reads it).
    #[cfg(all(
        feature = "listen",
        feature = "interest-answer",
        feature = "liveliness"
    ))]
    token_changes: Vec<(bool, u64)>,
    #[cfg(any(feature = "push", all(feature = "connectivity", feature = "listen")))]
    pushes: usize,
    /// The sequence number of the frame each Push the router was sent came in, in the order they
    /// arrived (`tests::udp_loss` reads the numbers a lost datagram leaves missing).
    #[cfg(feature = "push")]
    push_sns: Vec<u64>,
    /// The key each subscriber declaration names whole on the wire, in the order they arrived
    /// (`tests::namespace` reads what a namespace put the keys under, `tests::aggregation` what
    /// an aggregate declared).
    #[cfg(any(feature = "routing-namespace", feature = "open-plan"))]
    subscriber_keys: Vec<String>,
    /// What each Interest the router was sent asks about, in the order they arrived: the key it
    /// names whole, or `None` for a Final; one naming its key otherwise is not recorded
    /// (`tests::aggregation` reads it).
    #[cfg(feature = "open-plan")]
    interest_asks: Vec<Option<String>>,
    /// The key each query the session asked names whole on the wire, in the order they arrived.
    #[cfg(all(feature = "routing-namespace", feature = "query"))]
    request_keys: Vec<String>,
    /// The key each Response to the router's queries names whole on the wire, in the order they
    /// arrived.
    #[cfg(all(feature = "routing-namespace", feature = "queryable"))]
    response_keys: Vec<String>,
    /// What the router's catch-all subscriber received, when it holds one.
    samples: Vec<(String, Vec<u8>)>,
    /// The reliability of the frame each of `samples` came in, in their order.
    reliabilities: Vec<Reliability>,
    /// The answers to the router's queries, in the order they arrived: `reply` for a Response,
    /// `final` for a ResponseFinal. A build that reads a publication's Request keeps the Finals
    /// even where it answers no query, so that a test reads that none came.
    #[cfg(any(feature = "queryable", feature = "request-put-del"))]
    answers: Vec<&'static str>,
    /// How many declarations the router had heard as each of `answers` arrived
    /// (`tests::queryable` reads it).
    #[cfg(all(wz_owes_answers, not(wz_told_at_once)))]
    declares_before: Vec<usize>,
    /// The sequence number of the frame each of `answers` came in, in their order
    /// (`tests::router_role` reads which of them one frame carried).
    #[cfg(all(
        feature = "router",
        feature = "queryable",
        feature = "query-replies-with-final"
    ))]
    answer_sns: Vec<u64>,
    /// The request id each of `answers` names, in their order.
    #[cfg(any(feature = "queryable", feature = "request-put-del"))]
    answer_ids: Vec<u32>,
    /// Each Response to the router's queries, in the order they arrived: the payload of an Err,
    /// `None` for a reply.
    #[cfg(feature = "queryable")]
    responses: Vec<Option<Vec<u8>>>,
    /// The request id and the payload of each reply with a value, in the order they arrived
    /// (`tests::held_puts::answers` reads it).
    #[cfg(all(
        wz_owes_answers,
        not(wz_one_link),
        any(feature = "push", all(feature = "replay-cache", feature = "listen"))
    ))]
    replies: Vec<(u32, Vec<u8>)>,
    /// The header of each ResponseFinal, in the order they arrived: its Z flag says whether an
    /// extension, the QoS of the query it ends, follows.
    #[cfg(feature = "queryable")]
    final_headers: Vec<u8>,
    /// How each Response named its key on the wire: its id, the rest after it and the mapping bit
    /// (`true` is the sender's space).
    #[cfg(all(feature = "queryable", feature = "shared-key-ids"))]
    reply_keys: Vec<(wz_session_core::wire_id::ExprId, Option<String>, bool)>,
    /// How each Interest that names a key named it on the wire: its id and the rest after it, in
    /// the order the Interests arrived (the key tests' module reads it).
    #[cfg(all(
        feature = "shared-key-ids",
        feature = "listen",
        feature = "query",
        feature = "queryable"
    ))]
    interest_keys: Vec<(wz_session_core::wire_id::ExprId, Option<String>)>,
    /// How each subscriber's declaration (`true`) and retraction (`false`) named its key on the
    /// wire, in the order they arrived: its id and the rest after it, `None` for no rest. A
    /// retraction that names no key is not recorded (the key tests' module reads it).
    #[cfg(all(
        feature = "shared-key-ids",
        feature = "listen",
        feature = "query",
        feature = "queryable"
    ))]
    subscriber_wire: Vec<(bool, wz_session_core::wire_id::ExprId, Option<String>)>,
    /// How each message named its key on the wire, with its kind, in the one order they arrived: a
    /// key expression's declaration, by its id and its text; a subscriber, a queryable and a token
    /// declared or retracted, but for a retraction that names none; an Interest, a query and a put
    /// (`tests::vouched_peer` reads it).
    #[cfg(all(
        feature = "shared-key-ids",
        feature = "push",
        feature = "listen",
        feature = "declare",
        feature = "query",
        feature = "queryable",
        feature = "liveliness-get"
    ))]
    names: Vec<(
        &'static str,
        (wz_session_core::wire_id::ExprId, Option<String>),
    )>,
    /// How each entity declared in answer to an Interest of the stand-in's named its key on the
    /// wire: the Interest, the entity's id, the key's id and the rest after it, in the order they
    /// arrived (the key tests' module reads it).
    #[cfg(all(
        feature = "shared-key-ids",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "interest-answer",
        feature = "liveliness"
    ))]
    answer_keys: Vec<(u64, u64, wz_session_core::wire_id::ExprId, Option<String>)>,
    /// The queries the session asked.
    #[cfg(feature = "query")]
    queries: usize,
    /// The request id each query the session asked carried, in the order they arrived.
    #[cfg(feature = "query")]
    request_ids: Vec<wz_session_core::wire_id::RequestId>,
    /// The consolidation byte each query the session asked carried, none where it left the field
    /// out, in the order they arrived.
    #[cfg(feature = "query")]
    consolidations: Vec<Option<u64>>,
    /// The QoS each query the session asked carried, the wire's default where it left the
    /// extension out, in the order they arrived.
    #[cfg(feature = "query")]
    request_qos: Vec<wz_session_core::sample::QosLevel>,
    /// The target each query the session asked carried, none where it left the extension out, in
    /// the order they arrived.
    #[cfg(all(
        feature = "advanced",
        feature = "ticker",
        feature = "query",
        feature = "liveliness"
    ))]
    request_targets: Vec<Option<wz_session_core::query_mode::QueryTarget>>,
    /// The parameters of each query the held cache was asked, in the order they arrived.
    #[cfg(all(
        feature = "advanced",
        feature = "ticker",
        feature = "query",
        feature = "liveliness"
    ))]
    selectors: Vec<String>,
    /// Whether the router has done what the test told it about queries: holds the queryable it
    /// was told to, or has gone quiet.
    #[cfg(feature = "query")]
    settled: bool,
    /// The tokens the session holds, by the id it announced them under.
    #[cfg(feature = "liveliness")]
    tokens: Vec<(u64, String)>,
    /// How many tokens the router has been told to hold, once each is registered, so a test that
    /// asks right after is not answered before the router holds what it asked about.
    #[cfg(feature = "liveliness")]
    held: usize,
}

/// Whether the router holds a catch-all subscriber, which records what reaches it. It is a
/// subscriber like any other: the router declares it in answer to an Interest, which its session
/// answers only with `interest-answer`, so a test of what a session learns from declarations
/// starts without it, and a test that needs a filter opened in every build has the router declare
/// a subscriber (`Command::DeclareSubscriber`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum CatchAll {
    Held,
    None,
}

/// The zid every router stand-in has unless a test gives it another: a session holds one face for
/// each zid, so a test that holds two routers at once gives them two (`Router::start_as`).
const ROUTER_ZID: u8 = 0xc3;
struct Router {
    port: u16,
    commands: std::sync::mpsc::Sender<Command>,
    seen: Arc<Mutex<Seen>>,
    thread: Option<JoinHandle<()>>,
}

impl Router {
    /// A stand-in that accepts on a free port. Its acceptor starts at the first datagram that
    /// reaches the port (`run_router`) and arms its accept window
    /// (`SessionTimeouts::accepting_inactivity_ms`, one second) then, closing silently once the
    /// window passes with no handshake.
    fn start(catch_all: CatchAll) -> Self {
        Self::start_as(ROUTER_ZID, catch_all)
    }

    /// A router that is the node `zid` (four bytes of it).
    fn start_as(zid: u8, catch_all: CatchAll) -> Self {
        Self::start_on_as(router_port(), zid, catch_all)
    }

    /// A router on `port`, which a router before it may have held.
    fn start_on(port: u16, catch_all: CatchAll) -> Self {
        Self::start_on_as(port, ROUTER_ZID, catch_all)
    }

    fn start_on_as(port: u16, zid: u8, catch_all: CatchAll) -> Self {
        Self::start_announcing(port, zid, WhatAmI::Router, catch_all)
    }

    /// A stand-in that announces itself as `whatami`: a peer is told what a router is not (the
    /// key form of the shared key ids, whose rule sends a router the declared form).
    fn start_announcing(port: u16, zid: u8, whatami: WhatAmI, catch_all: CatchAll) -> Self {
        Self::start_at(port, (zid, whatami), catch_all)
    }

    /// A stand-in that accepts on `port`, the node `zid` announcing itself as `whatami`.
    fn start_at(port: u16, node: (u8, WhatAmI), catch_all: CatchAll) -> Self {
        Self::start_leasing_at(port, node, ROUTER_LEASE_MS, catch_all)
    }

    /// [`Self::start_at`] whose session advertises `lease_ms`.
    fn start_leasing_at(
        port: u16,
        (zid, whatami): (u8, WhatAmI),
        lease_ms: u64,
        catch_all: CatchAll,
    ) -> Self {
        let (commands, inbox) = channel();
        let (ready, bound) = channel();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let reported = seen.clone();
        let thread = std::thread::spawn(move || {
            run_router(
                port,
                (zid, whatami),
                (lease_ms, catch_all),
                inbox,
                reported,
                ready,
            )
        });
        bound.recv().expect("the router bound its port");
        Self {
            port,
            commands,
            seen,
            thread: Some(thread),
        }
    }

    fn endpoint(&self) -> String {
        format!("udp/127.0.0.1:{}", self.port)
    }

    fn send(&self, command: Command) {
        self.commands.send(command).expect("the router runs");
    }

    fn seen<T>(&self, read: impl FnOnce(&Seen) -> T) -> T {
        read(&self.seen.lock().unwrap())
    }
}

impl Drop for Router {
    fn drop(&mut self) {
        let (closed, _) = channel();
        self.commands = closed;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The lowest port the host gives a bind of port 0: Linux states its range
/// (`ip_local_port_range`), and the other hosts these tests run on start theirs at the dynamic
/// range.
fn ephemeral_floor() -> u16 {
    std::fs::read_to_string("/proc/sys/net/ipv4/ip_local_port_range")
        .ok()
        .and_then(|range| range.split_whitespace().next()?.parse().ok())
        .unwrap_or(49_152)
}

/// A free port for a router stand-in, below the ports the host gives a bind of port 0: a test
/// lets the stand-in go and starts one again on its port, and in between no socket another test
/// binds on port 0 can be given it, as it could a port the host handed out. Within the process
/// each port is handed once (a counter from an offset of the process's own, so another process
/// starts elsewhere), and a port some socket holds is passed over.
fn router_port() -> u16 {
    use std::sync::atomic::{AtomicU32, Ordering};
    const FLOOR: u32 = 10_000;
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let span = u32::from(ephemeral_floor()).saturating_sub(FLOOR).max(1);
    let offset = std::process::id().wrapping_mul(7_919) % span;
    for _ in 0..span {
        let at = FLOOR + (offset + NEXT.fetch_add(1, Ordering::Relaxed)) % span;
        let port = u16::try_from(at).expect("below the host's ephemeral ports");
        if UdpSocket::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
    panic!("no free port below the host's ephemeral ports");
}

/// A router dialled once its accept window has passed since it started answers all the same: the
/// window counts from the datagram that opens its link (`first_datagram`), so a session whose dial
/// reaches the router late, after another endpoint's refusal the host took seconds to give, opens.
/// Turned red by a stand-in whose acceptor starts, and arms its window, as it binds its port.
#[test]
fn a_router_dialled_past_its_accept_window_from_its_start_answers() {
    let router = Router::start(CatchAll::None);
    let window_ms = SessionTimeouts::spec_defaults().accepting_inactivity_ms;
    std::thread::sleep(Duration::from_millis(window_ms + 500));
    let engine = open(&router);
    assert_eq!(engine.faces_up(), 1, "the router answers the late dial");
}

/// A stand-in's port lies below the ports the host gives a bind of port 0 and is handed once in
/// the process. Turned red by a port the host could give another socket, or one handed twice.
#[test]
fn a_router_port_is_below_the_ephemeral_ports_and_handed_once() {
    let (first, second) = (router_port(), router_port());
    assert!(first < ephemeral_floor() && second < ephemeral_floor());
    assert_ne!(first, second, "each port is handed once");
}

/// The slots the router stand-in's link lends its session. The stand-in is built with the session
/// core the engine under test is built with, so a lend-only build (`tx-lend-only`) gives it the
/// send that has no heap frame to fall back on: a frame with no slot free is not sent, the InitAck
/// included. Two, because the stand-in's session batches and holds one slot open while it encodes
/// into another; a link holds at least the slots its session needs whatever it is given
/// (`SESSION_TX_SLOTS`).
const ROUTER_TX_SLOTS: usize = 2;

/// The host's links of the router stand-in, counted for one task: the stand-in's session runs on
/// a runtime of its own on its own thread, whichever form the engine under test takes, so its
/// link's parts are counted as that runtime's are and not as the engine's.
type RouterLinks = wz_runtime_posix::host::Links<wz_runtime_coop::link_cells::OneTask>;

/// The host's links the router stand-in accepts on: each lends its session [`ROUTER_TX_SLOTS`]
/// slots of the stand-in's batch, `batch_size` bytes, in every build of the crate, and is held
/// by the session's sink, its one owner.
fn router_links(batch_size: u16) -> RouterLinks {
    RouterLinks::new(LOOPBACK, host::TcpDial::DEFAULT)
        .with_tx_buffers(ROUTER_TX_SLOTS, usize::from(batch_size))
}

/// Answer each CURRENT Interest in tokens that `event` carries with the tokens `observer` holds:
/// one `DeclToken` for each that matches, then the `DeclareFinal`, written into `sink` as the
/// session core writes them where it answers a peer's Interest (`interest-answer`), through the
/// same writer (`local_token::answer_record` for the Interest the receive lends), answered from
/// the stand-in's tokens. The router stand-in's session is built with the session core of the
/// engine under test, and a core built without `interest-answer` (`wz_interest_answer`, the
/// zenoh-pico preset's peer that joins no group) answers none; a router answers every one, so the
/// stand-in answers here.
#[cfg(all(feature = "liveliness", not(wz_interest_answer)))]
fn answer_token_interests(
    observer: &ApplicationLayerObserver,
    event: IterationEvent<'_, '_>,
    sink: &dyn wz_session_core::response_sink::DeclareReplySink,
) {
    use wz_session_core::declare::local_token::answer_record;
    // A lent Interest is taken by its kind, as the session core's own planes take it.
    if let IterationEvent::InPlace(record) = event {
        observer.read_parts(|app, face| {
            answer_record(
                app.local_tokens,
                wz_session_core::link_restriction::FaceLink::UNNAMED,
                &record,
                face.subscribers.mapping_spaces(),
                sink,
            );
        });
    }
}

/// End the answer to each CURRENT Interest `event` carries in anything but tokens, which
/// `answer_token_interests` answers whole: a router ends every one with its `DeclareFinal`, whether
/// or not it held a match, and a stand-in whose session core answers no Interest holds none.
#[cfg(all(feature = "declare", not(wz_interest_answer)))]
fn end_interest_answer(
    event: IterationEvent<'_, '_>,
    sink: &dyn wz_session_core::response_sink::DeclareReplySink,
) {
    let IterationEvent::InPlace(record) = event else {
        return;
    };
    if let Some(interest) = record.interest() {
        let tokens = wz_session_core::interest_build::interest_body(&interest.header_c_or_f)
            .is_some_and(|body| body.to());
        if interest.c() && !tokens {
            let _ = sink.send_declare_final_reply(interest.interest_id);
        }
    }
}

fn run_router(
    port: u16,
    (zid, whatami): (u8, WhatAmI),
    (lease_ms, catch_all): (u64, CatchAll),
    inbox: Receiver<Command>,
    seen: Arc<Mutex<Seen>>,
    ready: std::sync::mpsc::Sender<()>,
) {
    let links = router_links(params(whatami, zid).batch_size);
    let opened = wz_runtime_coop::ip_link::opened_behind_tables(
        links.open_acceptor(port).expect("bind the router's end"),
    );
    let _ = ready.send(());
    let mut early = Vec::new();
    if !first_datagram(opened.pump(), &inbox, &mut early) {
        return;
    }
    let stand_in = StandInSession::start(
        opened,
        StandInNode {
            zid,
            whatami,
            role: SessionRole::Acceptor,
            catch_all,
            lease_ms,
            req_id_res: STAND_IN_IDS,
            #[cfg(feature = "shared-key-ids")]
            dictionary: None,
        },
        seen,
        host::Entropy,
        host::Clock,
    );
    for command in early {
        if !stand_in.apply(command) {
            return;
        }
    }
    loop {
        stand_in.run_until_idle();
        match inbox.try_recv() {
            Ok(command) => {
                if !stand_in.apply(command) {
                    return;
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => return,
        }
    }
}

/// Wait until a datagram reaches the router's port, kept for its session's first receive, taking
/// what the test sends meanwhile into `early`: `false` once the test let the router go first.
/// An acceptor's accept window counts from the datagram that opens its link, as upstream's UDP
/// listener makes a link of a source's first datagram
/// (`io/zenoh-links/zenoh-link-udp/src/unicast.rs` @ `A new peers has sent data to this socket`),
/// so a session that reaches the router only after another endpoint's dial refused (a host that
/// retries a refused connect refuses it seconds later) finds the router answering.
fn first_datagram(
    link: &impl SessionDatagramLink,
    inbox: &Receiver<Command>,
    early: &mut Vec<Command>,
) -> bool {
    loop {
        link.service();
        if let Some(unit) = link.next_unit() {
            link.unit_over(unit, AfterUnit::Keep);
            return true;
        }
        loop {
            match inbox.try_recv() {
                Ok(command) => early.push(command),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
    }
}

/// Who a router stand-in is: its node (four bytes of `zid`), what it announces itself as, which
/// end of its link its session holds, whether it holds the router's catch-all subscriber, the
/// lease its session advertises, the size of a request id its INIT states, and the dictionary of key
/// ids its handshake announces, if any.
struct StandInNode {
    zid: u8,
    whatami: WhatAmI,
    role: SessionRole,
    catch_all: CatchAll,
    lease_ms: u64,
    req_id_res: u8,
    #[cfg(feature = "shared-key-ids")]
    dictionary: Option<wz_session_core::shared_key_ids::KeyIds>,
}

/// The router stand-in's session wherever it runs: on a thread of its own over the host's links
/// (`run_router`), or on the test's thread in the simulated world (`tests::sim`). What it records
/// of what reaches it and what each [`Command`] makes it do are this one body's, so both homes
/// stand in for the same router.
struct StandInSession<C: ClockSource + 'static> {
    /// The session's task, let go of before what it runs on.
    _task: CoopLocalJoinHandle<DriverOutcome>,
    actions: SessionHandle<C>,
    local: CoopLocalSet<C>,
    _runtime: CoopRuntime<C>,
    #[cfg(any(feature = "push", feature = "query"))]
    zid: u8,
    /// What reached the stand-in, which its commands add to and whoever holds the stand-in reads.
    seen: Arc<Mutex<Seen>>,
    /// The stand-in's tables, which a command adds a queryable or a token to.
    #[cfg(any(feature = "liveliness", feature = "query"))]
    observer: std::rc::Rc<std::cell::RefCell<ApplicationLayerObserver>>,
    /// Whether a frame that carries a query is dropped.
    #[cfg(feature = "query")]
    silent: std::rc::Rc<std::cell::Cell<bool>>,
    /// Whether a frame that carries an Interest is dropped.
    #[cfg(any(
        feature = "liveliness-get",
        all(feature = "std", feature = "push", feature = "declare")
    ))]
    muted: std::rc::Rc<std::cell::Cell<bool>>,
    /// The token each Interest is answered with besides those it asks for
    /// ([`Command::StrayToken`]).
    #[cfg(feature = "liveliness-get")]
    stray: StrayCell,
    /// What each Interest is answered with, if anything but what the session core says
    /// ([`Command::AnswersByNumber`]).
    #[cfg(all(
        feature = "lost-declarations-asked",
        feature = "push",
        feature = "udp-listen",
        feature = "query",
        feature = "queryable",
        feature = "connectivity",
        feature = "liveliness"
    ))]
    numbered: std::rc::Rc<std::cell::Cell<Option<ByNumber>>>,
    /// The id each Push that reaches the stand-in is answered on at once
    /// ([`Command::AnswerPushes`]).
    #[cfg(all(feature = "threads", feature = "push"))]
    echo: EchoCell,
}

/// The id of the receiver's space a stand-in answers each Push on, `None` while it answers none.
#[cfg(all(feature = "threads", feature = "push"))]
type EchoCell = std::rc::Rc<std::cell::Cell<Option<wz_session_core::wire_id::ExprId>>>;

/// A Push of `value` naming id `id` in the RECEIVER's space with no suffix.
#[cfg(feature = "push")]
fn push_on_receivers_id(id: wz_session_core::wire_id::ExprId, value: &[u8]) -> NetworkMessage {
    // The aliased builder names the SENDER's space; this Push names the receiver's.
    let mut push = wz_session_core::push_build::build_push_aliased(id, None, value)
        .expect("a Push naming an id");
    push.keyexpr.body = receivers_id(id);
    NetworkMessage::Push(Box::new(push))
}

/// The key a message names by id `id` of the RECEIVER's space, with nothing after it.
#[cfg(feature = "push")]
fn receivers_id(
    id: wz_session_core::wire_id::ExprId,
) -> wz_session_core::wire::parts::WireexprOwnedVariant {
    wz_session_core::wire::parts::WireexprOwnedVariant::WireexprNonlocal(
        wz_session_core::wire::parts::WireexprNonlocalOwned {
            id,
            suffix_len: Default::default(),
            suffix: Default::default(),
        },
    )
}

/// The query of request id `rid` whose key is id `id` of the RECEIVER's space.
#[cfg(all(feature = "router", feature = "queryable", feature = "query"))]
fn query_on_receivers_id(
    rid: wz_session_core::wire_id::RequestId,
    id: wz_session_core::wire_id::ExprId,
) -> NetworkMessage {
    let mut request = wz_session_core::request_build::build_request_query(
        rid,
        wz_session_core::wire_key::WireKey::from_parts(id, None).expect("an id names a key"),
    )
    .expect("a query naming an id");
    request.keyexpr.body = receivers_id(id);
    NetworkMessage::Request(Box::new(request))
}

/// The Request of id `rid` on `key` whose body is a Put of `value`, or a Del where there is
/// none, written as the Push of that body is, under the Request's kind.
#[cfg(all(feature = "push", feature = "request-put-del"))]
fn request_publication(
    rid: wz_session_core::wire_id::RequestId,
    key: &str,
    value: Option<&[u8]>,
) -> NetworkMessage {
    use wz_session_core::push_build::{build_push_del_literal, build_push_literal};
    use wz_session_core::wire::{PushOwnedVariant, RequestOwned, RequestOwnedVariant};
    let push = match value {
        Some(value) => build_push_literal(key, value),
        None => build_push_del_literal(key),
    }
    .expect("a publication");
    let body = match push.body {
        PushOwnedVariant::CodecZenohMsgPut(put) => RequestOwnedVariant::CodecZenohMsgPut(put),
        PushOwnedVariant::CodecZenohMsgDel(del) => RequestOwnedVariant::CodecZenohMsgDel(del),
        PushOwnedVariant::Default { .. } => unreachable!("the builders write a Put or a Del"),
    };
    // The flags of the key and the chain sit where they sit in a Push; the kind is the Request's.
    NetworkMessage::Request(Box::new(RequestOwned {
        header: (push.header & !0x1f) | 0x1c,
        rid,
        keyexpr: push.keyexpr,
        extensions: push.extensions,
        body,
    }))
}

/// The entities a stand-in declares, each by its id and the number its key was given on the link.
#[cfg(all(
    feature = "lost-declarations-asked",
    feature = "push",
    feature = "udp-listen",
    feature = "query",
    feature = "queryable",
    feature = "connectivity",
    feature = "liveliness"
))]
#[derive(Clone, Copy)]
struct ByNumber {
    subscribers: &'static [(u64, wz_session_core::wire_id::ExprId)],
    tokens: &'static [(u64, wz_session_core::wire_id::ExprId)],
}

#[cfg(all(
    feature = "lost-declarations-asked",
    feature = "push",
    feature = "udp-listen",
    feature = "query",
    feature = "queryable",
    feature = "connectivity",
    feature = "liveliness"
))]
impl ByNumber {
    /// Answer `interest` over `actions` as zenoh answers one once it numbered the keys on the link:
    /// each entity of a kind it asks for by the number alone, the key said no more
    /// (`zenoh/src/net/routing/dispatcher/resource.rs` @
    /// `if let Some(expr_id) = ctx.local_expr_id {`), then the end. The end of an Interest is
    /// answered with nothing.
    fn answer<C: ClockSource + 'static>(
        self,
        actions: &SessionHandle<C>,
        interest: &wz_codecs::interest::InterestView<'_>,
    ) {
        use wz_session_core::response_sink::DeclareReplySink as _;
        use wz_session_core_test_support as fx;
        let Some(body) = wz_session_core::interest_build::interest_body(&interest.header_c_or_f)
        else {
            return;
        };
        let say = |declare| {
            let declare = fx::answering(fx::stamped(declare), interest.interest_id);
            let declare = NetworkMessage::Declare(Box::new(declare));
            let _ = actions.send_network_message(declare, true, false);
        };
        for &(id, number) in self.subscribers.iter().filter(|_| body.su()) {
            say(fx::declare(fx::decl_subscriber(id, number, None)));
        }
        for &(id, number) in self.tokens.iter().filter(|_| body.to()) {
            say(fx::declare(fx::decl_token(id, number, None)));
        }
        let _ = actions.send_declare_final_reply(interest.interest_id);
    }
}

/// The token a stand-in answers each Interest with besides those it asks for.
#[cfg(feature = "liveliness-get")]
type StrayCell = std::rc::Rc<std::cell::Cell<Option<(u64, &'static str)>>>;

impl<C: ClockSource + 'static> StandInSession<C> {
    /// The stand-in `node` over the link `opened`, which its session owns, recording what reaches
    /// it in `seen`, its draws taken from `entropy` and its time from `clock`.
    fn start<P>(
        opened: OpenedLink<P>,
        node: StandInNode,
        seen: Arc<Mutex<Seen>>,
        entropy: impl EntropySource + 'static,
        clock: C,
    ) -> Self
    where
        P: SharedPump<Sink = dyn BoxedLinkDriver> + SessionDatagramLink + 'static,
    {
        let runtime = CoopRuntime::try_new(clock).expect("the heap has room");
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        // An acceptor mints a cookie per InitAck, from the entropy it is handed.
        let (_key, link) = owned_actions::<C, dyn BoxedLinkDriver, Shared, P>(
            opened,
            SessionInitParams {
                lease_ms: node.lease_ms,
                req_id_res: node.req_id_res,
                ..params(node.whatami, node.zid)
            },
            CoopTime::new(&runtime),
        )
        .expect("the heap has room");
        // The session's own handle on its actions, which the stand-in reads while its task, which
        // keeps them, runs: the stand-in's local set holds the task as long as it does.
        let actions = link.actions().clone();
        #[cfg(feature = "shared-key-ids")]
        if let Some(ids) = &node.dictionary {
            actions.install_link_keys(wz_session_core::shared_key_ids::LinkKeys::new(
                Some(ids.clone()),
                wz_session_core::policy::KeyWireForm::Declared,
                1,
            ));
        }
        let observer = std::rc::Rc::new(std::cell::RefCell::new(ApplicationLayerObserver::new()));
        if node.catch_all == CatchAll::Held {
            let samples = seen.clone();
            observer
                .borrow_mut()
                .register_subscriber(
                    "**",
                    Locality::Any,
                    BoxedSink::new(move |sample: &SampleRef<'_>| {
                        let mut record = samples.lock().unwrap();
                        record
                            .samples
                            .push((sample.keyexpr.to_owned(), sample.payload.to_vec()));
                        record.reliabilities.push(sample.reliability);
                    }),
                )
                .expect("the router's catch-all");
        }
        #[cfg(any(feature = "liveliness", feature = "query"))]
        let commanded = observer.clone();
        #[cfg(any(
            feature = "liveliness-get",
            all(feature = "std", feature = "push", feature = "declare")
        ))]
        let muted = std::rc::Rc::new(std::cell::Cell::new(false));
        #[cfg(any(
            feature = "liveliness-get",
            all(feature = "std", feature = "push", feature = "declare")
        ))]
        let muting = muted.clone();
        #[cfg(feature = "liveliness-get")]
        let stray: StrayCell = std::rc::Rc::new(std::cell::Cell::new(None));
        #[cfg(feature = "liveliness-get")]
        let (strayed, stray_sink) = (stray.clone(), actions.clone());
        #[cfg(all(
            feature = "lost-declarations-asked",
            feature = "push",
            feature = "udp-listen",
            feature = "query",
            feature = "queryable",
            feature = "connectivity",
            feature = "liveliness"
        ))]
        let numbered = std::rc::Rc::new(std::cell::Cell::new(None::<ByNumber>));
        #[cfg(all(
            feature = "lost-declarations-asked",
            feature = "push",
            feature = "udp-listen",
            feature = "query",
            feature = "queryable",
            feature = "connectivity",
            feature = "liveliness"
        ))]
        let (by_number, number_sink) = (numbered.clone(), actions.clone());
        #[cfg(feature = "liveliness")]
        {
            let declared = seen.clone();
            let undeclared = seen.clone();
            let mut observer = observer.borrow_mut();
            observer
                .with_app(|app| {
                    app.liveliness.on_token_declared(move |token| {
                        declared
                            .lock()
                            .unwrap()
                            .tokens
                            .push((token.id(), token.keyexpr().to_owned()));
                    })
                })
                .expect("no quota is stated on this table");
            observer
                .with_app(|app| {
                    app.liveliness.on_token_undeclared(move |id| {
                        undeclared.lock().unwrap().tokens.retain(|(t, _)| *t != id);
                    })
                })
                .expect("no quota is stated on this table");
        }
        #[cfg(feature = "query")]
        let silent = std::rc::Rc::new(std::cell::Cell::new(false));
        #[cfg(feature = "query")]
        let silenced = silent.clone();
        // What the stand-in answers itself where its session core answers no Interest
        // (`answer_token_interests`, `end_interest_answer`).
        #[cfg(all(feature = "liveliness", not(wz_interest_answer)))]
        let (token_answers, token_answer_sink) = (observer.clone(), actions.clone());
        #[cfg(all(feature = "declare", not(wz_interest_answer)))]
        let answer_end_sink = actions.clone();
        #[cfg(all(feature = "threads", feature = "push"))]
        let echo: EchoCell = std::rc::Rc::new(std::cell::Cell::new(None));
        #[cfg(all(feature = "threads", feature = "push"))]
        let (echoed, echo_sink) = (echo.clone(), actions.clone());
        let mut dispatch = dispatch_to(observer, actions.clone());
        let counted = seen.clone();
        #[cfg(feature = "push")]
        let closing = actions.clone();
        let task = spawn_owned_session(
            &local,
            link,
            wz_runtime_coop::session_runtime::SessionEntropy::try_new(entropy)
                .expect("the heap has room"),
            SessionDriveConfig {
                timeouts: SessionTimeouts::spec_defaults(),
                role: node.role,
                max_iters: None,
            },
            move |event| {
                // Read here and not once the session ended: its actions go with its task.
                #[cfg(feature = "push")]
                if matches!(event, IterationEvent::Poll(_))
                    && closing.handshake_loss()
                        == Some(wz_session_core::transport_refusal::HandshakeLoss::ClosedByPeer)
                {
                    counted.lock().unwrap().read_a_close = true;
                }
                // The records the router's session reads where their frame lies, counted by kind.
                if let IterationEvent::InPlace(record) = event {
                    let mut seen = counted.lock().unwrap();
                    if let Some(declare) = record.declare() {
                        seen.declares += 1;
                        #[cfg(feature = "push")]
                        if let Some(kind) = entity_change(&declare.body) {
                            let heard = seen.samples.len();
                            seen.entity_changes.push((kind, heard));
                        }
                        #[cfg(all(
                            feature = "liveliness",
                            any(feature = "push", feature = "listen", wz_initial_final)
                        ))]
                        seen.declaration_order.push(declaration_kind(&declare.body));
                        match &declare.body {
                            wz_codecs::declare::DeclareViewVariant::CodecZenohDeclSubscriber(
                                subscriber,
                            ) => {
                                seen.subscribers.push(subscriber.id);
                                let (id, rest, _) =
                                    wz_session_core::wireexpr_resolve::id_suffix_and_space_viewed(
                                        &subscriber.keyexpr.body,
                                    );
                                seen.subscriber_names.push((id, rest.map(str::to_owned)));
                                seen.subscriber_changes.push((true, subscriber.id));
                                seen.declared_kinds.push("subscriber");
                                #[cfg(all(
                                    feature = "shared-key-ids",
                                    feature = "listen",
                                    feature = "query",
                                    feature = "queryable"
                                ))]
                                {
                                    let (id, rest, _) =
                                        wz_session_core::wireexpr_resolve::id_suffix_and_space_viewed(
                                            &subscriber.keyexpr.body,
                                        );
                                    seen.subscriber_wire
                                        .push((true, id, rest.map(str::to_owned)));
                                }
                                #[cfg(any(feature = "routing-namespace", feature = "open-plan"))]
                                if let (0, Some(whole), _) =
                                    wz_session_core::wireexpr_resolve::id_suffix_and_space_viewed(
                                        &subscriber.keyexpr.body,
                                    )
                                {
                                    seen.subscriber_keys.push(whole.to_owned());
                                }
                                #[cfg(any(
                                    all(feature = "listen", feature = "interest-answer"),
                                    all(
                                        feature = "std",
                                        feature = "interest-answer",
                                        feature = "query",
                                        feature = "queryable",
                                        feature = "push",
                                        debug_assertions,
                                        wz_dial_alone
                                    )
                                ))]
                                {
                                    let (mapping, rest, _) =
                                        wz_session_core::wireexpr_resolve::id_suffix_and_space_viewed(
                                            &subscriber.keyexpr.body,
                                        );
                                    let whole = rest.filter(|_| mapping == 0).map(str::to_owned);
                                    seen.subscribers_told.push((
                                        declare.interest_id.as_option().copied(),
                                        subscriber.id,
                                        whole,
                                    ));
                                }
                            }
                            wz_codecs::declare::DeclareViewVariant::CodecZenohDeclKexpr(key) => {
                                seen.declared_kinds.push("keyexpr");
                                seen.keyexprs.push(key.id);
                            }
                            wz_codecs::declare::DeclareViewVariant::CodecZenohUndeclSubscriber(
                                gone,
                            ) => {
                                seen.undeclared_subscribers.push(gone.id);
                                seen.subscriber_changes.push((false, gone.id));
                                #[cfg(all(
                                    feature = "shared-key-ids",
                                    feature = "listen",
                                    feature = "query",
                                    feature = "queryable"
                                ))]
                                // The key the undeclaration names is the entry its view kept.
                                if let Some((_, id, rest)) = gone
                                    .wire_expr
                                    .as_option()
                                    .map(wz_session_core::declare_ext_keyexpr::ExtKeyexpr::kept)
                                    .and_then(
                                        wz_session_core::declare_ext_keyexpr::ExtKeyexpr::parts,
                                    )
                                {
                                    let rest = Some(rest).filter(|rest| !rest.is_empty());
                                    seen.subscriber_wire
                                        .push((false, id, rest.map(str::to_owned)));
                                }
                            }
                            #[cfg(feature = "queryable")]
                            wz_codecs::declare::DeclareViewVariant::CodecZenohDeclQueryable(
                                queryable,
                            ) => {
                                seen.queryables.push(queryable.id);
                                #[cfg(all(feature = "listen", feature = "interest-answer"))]
                                seen.queryables_told
                                    .push((declare.interest_id.as_option().copied(), queryable.id));
                                #[cfg(all(feature = "listen", feature = "interest-answer"))]
                                seen.queryable_changes.push((true, queryable.id));
                            }
                            #[cfg(any(
                                all(
                                    feature = "router",
                                    feature = "interest-answer",
                                    feature = "query",
                                    feature = "queryable",
                                    feature = "local-queryable"
                                ),
                                all(
                                    feature = "listen",
                                    feature = "interest-answer",
                                    feature = "queryable"
                                )
                            ))]
                            wz_codecs::declare::DeclareViewVariant::CodecZenohUndeclQueryable(
                                gone,
                            ) => {
                                seen.undeclared_queryables.push(gone.id);
                                #[cfg(all(feature = "listen", feature = "interest-answer"))]
                                seen.queryable_changes.push((false, gone.id));
                            }
                            wz_codecs::declare::DeclareViewVariant::CodecZenohUndeclKexpr(gone) => {
                                seen.undeclared_keyexprs.push(gone.id);
                            }
                            #[cfg(all(
                                feature = "listen",
                                feature = "interest-answer",
                                feature = "liveliness"
                            ))]
                            wz_codecs::declare::DeclareViewVariant::CodecZenohDeclToken(token) => {
                                seen.tokens_told
                                    .push((declare.interest_id.as_option().copied(), token.id));
                                seen.token_changes.push((true, token.id));
                            }
                            #[cfg(all(
                                feature = "listen",
                                feature = "interest-answer",
                                feature = "liveliness"
                            ))]
                            wz_codecs::declare::DeclareViewVariant::CodecZenohUndeclToken(gone) => {
                                seen.undeclared_tokens.push(gone.id);
                                seen.token_changes.push((false, gone.id));
                            }
                            _ => {}
                        }
                        #[cfg(all(
                            feature = "shared-key-ids",
                            feature = "listen",
                            feature = "query",
                            feature = "queryable",
                            feature = "interest-answer",
                            feature = "liveliness"
                        ))]
                        if let Some(asked) = declare.interest_id.as_option().copied() {
                            use wz_codecs::declare::DeclareViewVariant as V;
                            let named = match &declare.body {
                                V::CodecZenohDeclSubscriber(one) => Some((one.id, &one.keyexpr)),
                                V::CodecZenohDeclQueryable(one) => Some((one.id, &one.keyexpr)),
                                V::CodecZenohDeclToken(one) => Some((one.id, &one.keyexpr)),
                                _ => None,
                            };
                            if let Some((entity, keyexpr)) = named {
                                let (id, rest, _) =
                                    wz_session_core::wireexpr_resolve::id_suffix_and_space_viewed(
                                        &keyexpr.body,
                                    );
                                seen.answer_keys
                                    .push((asked, entity, id, rest.map(str::to_owned)));
                            }
                        }
                        #[cfg(all(
                            feature = "shared-key-ids",
                            feature = "push",
                            feature = "listen",
                            feature = "declare",
                            feature = "query",
                            feature = "queryable",
                            feature = "liveliness-get"
                        ))]
                        if let Some(named) = vouched_peer::named_by(&declare.body) {
                            seen.names.push(named);
                        }
                        #[cfg(feature = "keyexpr-declare-on-use")]
                        if let Some(told) = declare_on_use::named_by(&declare.body) {
                            seen.on_use_wire.push(told);
                        }
                        if declare.interest_id.as_option()
                            == Some(&wz_session_core::extbound::INITIAL_INTEREST_ID)
                            && matches!(
                                &declare.body,
                                wz_codecs::declare::DeclareViewVariant::CodecZenohDeclFinal(_)
                            )
                        {
                            let at = seen.declares;
                            seen.initial_finals.push(at);
                        }
                        #[cfg(wz_initial_final)]
                        if let wz_codecs::declare::DeclareViewVariant::CodecZenohDeclSubscriber(_) =
                            &declare.body
                        {
                            seen.subscriber_envelopes
                                .push(declare.interest_id.as_option().copied());
                        }
                        #[cfg(wz_initial_final)]
                        if let Some(interest) = declare.interest_id.as_option().copied() {
                            match &declare.body {
                                wz_codecs::declare::DeclareViewVariant::CodecZenohDeclSubscriber(_) => {
                                    seen.subscriber_answers.push(interest);
                                }
                                wz_codecs::declare::DeclareViewVariant::CodecZenohDeclFinal(_) => {
                                    seen.interest_finals.push(interest);
                                }
                                #[cfg(all(
                                    feature = "listen",
                                    feature = "interest-answer",
                                    feature = "queryable"
                                ))]
                                wz_codecs::declare::DeclareViewVariant::CodecZenohDeclQueryable(
                                    queryable,
                                ) => {
                                    let info = wz_session_core::queryable_info::read_queryable_info_of(
                                        wz_session_core::ext_view::walked(
                                            queryable.extensions.as_option(),
                                        ),
                                    );
                                    seen.queryable_answers.push((interest, info.complete));
                                }
                                _ => {}
                            }
                        }
                    }
                    if let Some(interest) = record.interest() {
                        seen.interests += 1;
                        #[cfg(all(feature = "liveliness", feature = "interest-answer"))]
                        {
                            let declares = seen.declares;
                            seen.declares_before_interests.push(declares);
                        }
                        seen.interest_ids.push(interest.interest_id);
                        #[cfg(feature = "listen")]
                        seen.interest_shapes
                            .push(interest_shape(&interest.header_c_or_f));
                        #[cfg(feature = "open-plan")]
                        match wz_session_core::interest_build::interest_body(
                            &interest.header_c_or_f,
                        ) {
                            None => seen.interest_asks.push(None),
                            Some(body) => {
                                if let Some((0, Some(whole), _)) = body.keyexpr.as_option().map(|keyexpr| {
                                    wz_session_core::wireexpr_resolve::id_suffix_and_space_viewed(
                                        &keyexpr.body,
                                    )
                                }) {
                                    seen.interest_asks.push(Some(whole.to_owned()));
                                }
                            }
                        }
                        #[cfg(all(
                            feature = "shared-key-ids",
                            feature = "listen",
                            feature = "query",
                            feature = "queryable"
                        ))]
                        if let Some(keyexpr) =
                            wz_session_core::interest_build::interest_body(&interest.header_c_or_f)
                                .and_then(|body| body.keyexpr.as_option())
                        {
                            let (id, rest, _sender) =
                                wz_session_core::wireexpr_resolve::id_suffix_and_space_viewed(
                                    &keyexpr.body,
                                );
                            seen.interest_keys.push((id, rest.map(str::to_owned)));
                            #[cfg(all(
                                feature = "push",
                                feature = "declare",
                                feature = "liveliness-get"
                            ))]
                            seen.names.push(("interest", (id, rest.map(str::to_owned))));
                        }
                    }
                    #[cfg(feature = "push")]
                    if let Some(push) = record.push() {
                        seen.pushes += 1;
                        seen.push_sns.push(record.sn());
                        let (id, rest, _sender) =
                            wz_session_core::wireexpr_resolve::id_suffix_and_space_viewed(
                                &push.keyexpr.body,
                            );
                        if id != 0 && !seen.keyexprs.contains(&u64::from(id)) {
                            seen.undeclared_pushes.push(id);
                        }
                        seen.push_keys.push((id, rest.map(str::to_owned)));
                        #[cfg(all(
                            feature = "shared-key-ids",
                            feature = "listen",
                            feature = "declare",
                            feature = "query",
                            feature = "queryable",
                            feature = "liveliness-get"
                        ))]
                        seen.names.push(("put", (id, rest.map(str::to_owned))));
                        seen.push_qos.push(
                            wz_session_core::sample::extract_qos_in(
                                wz_session_core::ext_view::walked(push.extensions.as_option()),
                            )
                            .unwrap_or(wz_session_core::sample::QosLevel::DEFAULT),
                        );
                    }
                    #[cfg(all(feature = "push", feature = "keyexpr-declare-on-use"))]
                    if let Some(push) = record.push() {
                        seen.on_use_wire
                            .push(("push", declare_on_use::id_of(&push.keyexpr.body)));
                    }
                    #[cfg(feature = "queryable")]
                    if let Some(response) = record.response() {
                        #[cfg(all(wz_owes_answers, not(wz_told_at_once)))]
                        {
                            let heard = seen.declares;
                            seen.declares_before.push(heard);
                        }
                        seen.answers.push("reply");
                        #[cfg(all(
                            feature = "router",
                            feature = "queryable",
                            feature = "query-replies-with-final"
                        ))]
                        seen.answer_sns.push(record.sn());
                        seen.answer_ids.push(response.request_id);
                        #[cfg(all(
                            wz_owes_answers,
                            not(wz_one_link),
                            any(
                                feature = "push",
                                all(feature = "replay-cache", feature = "listen")
                            )
                        ))]
                        if let wz_codecs::response::ResponseViewVariant::CodecZenohReply(reply) =
                            &response.body
                        {
                            if let wz_codecs::reply::ReplyViewVariant::CodecZenohMsgPut(put) =
                                &reply.body
                            {
                                if let wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                                    payload,
                                    ..
                                } = &put.extensions_has_0x12
                                {
                                    let payload = payload.into_inner().to_vec();
                                    seen.replies.push((response.request_id, payload));
                                }
                            }
                        }
                        seen.responses.push(match &response.body {
                            wz_codecs::response::ResponseViewVariant::CodecZenohErr(err) => {
                                Some(err.payload.into_inner().to_vec())
                            }
                            _ => None,
                        });
                        #[cfg(feature = "routing-namespace")]
                        if let (0, Some(whole), _) =
                            wz_session_core::wireexpr_resolve::id_suffix_and_space_viewed(
                                &response.keyexpr.body,
                            )
                        {
                            seen.response_keys.push(whole.to_owned());
                        }
                        #[cfg(feature = "shared-key-ids")]
                        {
                            let (id, rest, sender) =
                                wz_session_core::wireexpr_resolve::id_suffix_and_space_viewed(
                                    &response.keyexpr.body,
                                );
                            seen.reply_keys.push((id, rest.map(str::to_owned), sender));
                        }
                    }
                    #[cfg(any(feature = "queryable", feature = "request-put-del"))]
                    if let Some(response_final) = record.response_final() {
                        #[cfg(all(wz_owes_answers, not(wz_told_at_once)))]
                        {
                            let heard = seen.declares;
                            seen.declares_before.push(heard);
                        }
                        seen.answers.push("final");
                        #[cfg(all(
                            feature = "router",
                            feature = "queryable",
                            feature = "query-replies-with-final"
                        ))]
                        seen.answer_sns.push(record.sn());
                        seen.answer_ids.push(response_final.request_id);
                        #[cfg(feature = "queryable")]
                        seen.final_headers.push(response_final.header);
                    }
                    #[cfg(feature = "query")]
                    if let Some(request) = record.request() {
                        seen.queries += 1;
                        seen.request_ids.push(request.rid);
                        let (id, rest, _sender) =
                            wz_session_core::wireexpr_resolve::id_suffix_and_space_viewed(
                                &request.keyexpr.body,
                            );
                        if id != 0 && !seen.keyexprs.contains(&u64::from(id)) {
                            seen.undeclared_requests.push(id);
                        }
                        seen.request_wire.push((id, rest.map(str::to_owned)));
                        #[cfg(all(
                            feature = "shared-key-ids",
                            feature = "push",
                            feature = "listen",
                            feature = "declare",
                            feature = "queryable",
                            feature = "liveliness-get"
                        ))]
                        seen.names.push(("query", (id, rest.map(str::to_owned))));
                        seen.request_qos.push(
                            wz_session_core::sample::extract_qos_in(
                                wz_session_core::ext_view::walked(request.extensions.as_option()),
                            )
                            .unwrap_or(wz_session_core::sample::QosLevel::DEFAULT),
                        );
                        #[cfg(all(
                            feature = "advanced",
                            feature = "ticker",
                            feature = "query",
                            feature = "liveliness"
                        ))]
                        {
                            use wz_session_core::ext_view::{walked, ExtEntryView as _};
                            use wz_session_core::query_mode::{QueryTarget, TARGET_EXT_HEADER};
                            let target = walked(request.extensions.as_option())
                                .find(|ext| ext.eid() == TARGET_EXT_HEADER)
                                .and_then(|ext| ext.zint())
                                .and_then(QueryTarget::from_wire_byte);
                            seen.request_targets.push(target);
                        }
                        if let wz_codecs::request::RequestViewVariant::CodecZenohQuery(query) =
                            &request.body
                        {
                            seen.consolidations
                                .push(query.consolidation.as_option().copied());
                        }
                        #[cfg(feature = "routing-namespace")]
                        if let (0, Some(whole), _) =
                            wz_session_core::wireexpr_resolve::id_suffix_and_space_viewed(
                                &request.keyexpr.body,
                            )
                        {
                            seen.request_keys.push(whole.to_owned());
                        }
                    }
                    drop(seen);
                    // Answered in the turn that read it, as a router's route of another node's
                    // answer follows a put within the time the put takes to return.
                    #[cfg(all(feature = "threads", feature = "push"))]
                    if let (Some(id), true) = (echoed.get(), record.push().is_some()) {
                        let _ = echo_sink.send_network_message(
                            push_on_receivers_id(id, b"pong"),
                            true,
                            false,
                        );
                    }
                    #[cfg(feature = "query")]
                    if silenced.get() && record.request().is_some() {
                        return;
                    }
                    #[cfg(all(
                        feature = "lost-declarations-asked",
                        feature = "push",
                        feature = "udp-listen",
                        feature = "query",
                        feature = "queryable",
                        feature = "connectivity",
                        feature = "liveliness"
                    ))]
                    if let (Some(entities), Some(interest)) = (by_number.get(), record.interest()) {
                        // Zenoh's node drops an ask for the key of a number.
                        if interest.interest_id < wz_session_core::reask::key_ask(0) {
                            entities.answer(&number_sink, interest);
                        }
                        return;
                    }
                    #[cfg(any(
                        feature = "liveliness-get",
                        all(feature = "std", feature = "push", feature = "declare")
                    ))]
                    if muted.get() && record.interest().is_some() {
                        return;
                    }
                    // A stray token goes out before the answer the Interest is owed, ahead of
                    // its DeclareFinal.
                    #[cfg(feature = "liveliness-get")]
                    if let (Some((id, key)), Some(interest)) = (strayed.get(), record.interest()) {
                        use wz_session_core::response_sink::DeclareReplySink as _;
                        let _ = stray_sink.send_declare_token_reply(id, key, interest.interest_id);
                    }
                }
                #[cfg(all(feature = "liveliness", not(wz_interest_answer)))]
                answer_token_interests(&token_answers.borrow(), event, &*token_answer_sink);
                #[cfg(all(feature = "declare", not(wz_interest_answer)))]
                end_interest_answer(event, &*answer_end_sink);
                dispatch(event);
            },
        );
        Self {
            _task: task,
            actions,
            local,
            _runtime: runtime,
            #[cfg(any(feature = "push", feature = "query"))]
            zid: node.zid,
            seen,
            #[cfg(any(feature = "liveliness", feature = "query"))]
            observer: commanded,
            #[cfg(feature = "query")]
            silent,
            #[cfg(any(
                feature = "liveliness-get",
                all(feature = "std", feature = "push", feature = "declare")
            ))]
            muted: muting,
            #[cfg(feature = "liveliness-get")]
            stray,
            #[cfg(all(
                feature = "lost-declarations-asked",
                feature = "push",
                feature = "udp-listen",
                feature = "query",
                feature = "queryable",
                feature = "connectivity",
                feature = "liveliness"
            ))]
            numbered,
            #[cfg(all(feature = "threads", feature = "push"))]
            echo,
        }
    }

    /// Pass the stand-in's local set until nothing in it is ready.
    fn run_until_idle(&self) {
        self.local.run_until_idle();
    }

    /// Whether the session has ended: its task, the one its local set runs, is over, and the
    /// actions `Self::actions` names went with it.
    fn ended(&self) -> bool {
        self.local.live_local_task_count() == 0
    }

    /// Do what `command` says: whether the stand-in goes on, which a close ends. One given after
    /// the session ended says nothing, with nobody left to hear it.
    fn apply(&self, command: Command) -> bool {
        if self.ended() {
            return !command.ends_the_stand_in();
        }
        match command {
            Command::DeclareSubscriber(id, key) => {
                let _ = self.actions.send_declare_subscriber(
                    id,
                    wz_session_core::named_key::NamedKey::literal(key).expect("a key"),
                );
            }
            #[cfg(all(feature = "push", feature = "declare"))]
            Command::AnswerSubscriber(interest, id, key) => {
                use wz_session_core::response_sink::DeclareReplySink;
                let _ = self
                    .actions
                    .send_declare_subscriber_reply(u64::from(id), key, interest);
            }
            #[cfg(any(
                feature = "key-matching-listener",
                all(
                    feature = "push",
                    feature = "listen",
                    feature = "query",
                    feature = "queryable",
                    any(
                        feature = "local-queryable",
                        all(feature = "shared-key-ids", feature = "liveliness-get")
                    )
                ),
                all(
                    any(
                        feature = "remote-declaration-watch",
                        feature = "declarations-synced-event"
                    ),
                    any(feature = "query", feature = "queryable")
                ),
                all(
                    feature = "advanced",
                    feature = "link-facts",
                    feature = "listen",
                    feature = "liveliness",
                    feature = "push",
                    feature = "query",
                    feature = "ticker"
                )
            ))]
            Command::DeclareQueryable(id, key, complete) => {
                let _ = self.actions.send_declare_queryable(
                    id,
                    wz_session_core::named_key::NamedKey::literal(key).expect("a key"),
                    complete,
                );
            }
            #[cfg(any(
                feature = "key-matching-listener",
                all(
                    any(
                        feature = "remote-declaration-watch",
                        feature = "declarations-synced-event"
                    ),
                    any(feature = "query", feature = "queryable")
                )
            ))]
            Command::UndeclareQueryable(id) => {
                let _ = self.actions.send_undeclare_queryable(id);
            }
            #[cfg(wz_initial_final)]
            Command::AskSubscribers(id, key) => {
                let _ = self
                    .actions
                    .send_interest_subscribers(id, true, true, 0, Some(key));
            }
            #[cfg(all(
                feature = "listen",
                feature = "declare",
                any(
                    feature = "push",
                    all(feature = "interest-answer", feature = "queryable")
                )
            ))]
            Command::AskAggregated(id, key, kinds) => {
                use wz_session_core::interest_build::InterestKinds;
                let _ = self.actions.send_interest_kinds(
                    id,
                    wz_session_core::session_actions::InterestAsk {
                        kinds: InterestKinds::KEYEXPRS | kinds,
                        current: true,
                        future: true,
                        aggregate: true,
                    },
                    key,
                    None,
                );
            }
            #[cfg(any(
                all(feature = "listen", feature = "interest-answer"),
                all(
                    feature = "std",
                    feature = "interest-answer",
                    feature = "query",
                    feature = "queryable",
                    feature = "push",
                    debug_assertions,
                    wz_dial_alone
                )
            ))]
            Command::Ask(id, ask, key) => {
                let interest = wz_session_core::interest_build::build_interest_asked(
                    id,
                    ask,
                    self.actions.interest_form(),
                    0,
                    Some(key),
                )
                .expect("an Interest on a key named whole");
                let _ = self.actions.send_network_message(
                    NetworkMessage::Interest(interest),
                    true,
                    false,
                );
            }
            #[cfg(all(
                feature = "listen",
                feature = "push",
                feature = "interest-answer",
                feature = "liveliness",
                feature = "remote-declaration-watch"
            ))]
            Command::AskThenSubscribe(id, ask, asked, subscriber, key) => {
                let _ = self.actions.batch_start();
                self.apply(Command::Ask(id, ask, asked));
                self.apply(Command::DeclareSubscriber(subscriber, key));
                let _ = self.actions.batch_stop();
            }
            #[cfg(all(
                feature = "std",
                feature = "interest-answer",
                any(feature = "listen", wz_dial_alone),
                feature = "query",
                feature = "queryable",
                feature = "push",
                debug_assertions,
                wz_place_waits
            ))]
            Command::AskInFrame(asks) => {
                let _ = self.actions.batch_start();
                for (id, key) in asks {
                    let interest = wz_session_core::interest_build::build_interest_asked(
                        id,
                        wz_session_core::session_actions::InterestAsk {
                            kinds: wz_session_core::interest_build::InterestKinds::SUBSCRIBERS,
                            current: true,
                            future: false,
                            aggregate: false,
                        },
                        self.actions.interest_form(),
                        0,
                        Some(key),
                    )
                    .expect("an Interest on a key named whole");
                    let _ = self.actions.send_network_message(
                        NetworkMessage::Interest(interest),
                        true,
                        false,
                    );
                }
                let _ = self.actions.batch_stop();
            }
            #[cfg(any(
                all(feature = "listen", feature = "interest-answer"),
                all(
                    feature = "std",
                    feature = "interest-answer",
                    feature = "query",
                    feature = "queryable",
                    feature = "push",
                    debug_assertions,
                    wz_dial_alone
                )
            ))]
            Command::EndInterest(id) => {
                let _ = self.actions.send_interest_final(id);
            }
            #[cfg(any(
                feature = "liveliness-get",
                all(feature = "std", feature = "push", feature = "declare")
            ))]
            Command::MuteInterests => {
                self.muted.set(true);
                #[cfg(feature = "query")]
                {
                    self.seen.lock().unwrap().settled = true;
                }
            }
            #[cfg(all(
                feature = "liveliness-get",
                feature = "queryable",
                feature = "listen",
                feature = "push",
                feature = "threads"
            ))]
            Command::AnswerToken(answered, key) => {
                use wz_session_core::response_sink::DeclareReplySink;
                let _ = self.actions.send_declare_token_reply(8, key, answered);
            }
            #[cfg(all(
                feature = "liveliness-get",
                feature = "listen",
                feature = "std",
                feature = "push"
            ))]
            Command::AnswerTokenOf(answered, id, key) => {
                use wz_session_core::response_sink::DeclareReplySink;
                let _ = self.actions.send_declare_token_reply(id, key, answered);
            }
            #[cfg(all(
                feature = "liveliness-get",
                feature = "queryable",
                feature = "listen",
                feature = "push",
                feature = "threads"
            ))]
            Command::AnswerBothAndPut(whole, begun, key, put) => {
                use wz_session_core::response_sink::DeclareReplySink;
                let _ = self.actions.batch_start();
                let _ = self.actions.send_declare_token_reply(7, key, whole);
                let _ = self.actions.send_declare_final_reply(whole);
                let _ = self.actions.send_declare_token_reply(7, key, begun);
                let _ = self.actions.send_push_literal(put, b"v", true);
                let _ = self.actions.batch_stop();
            }
            #[cfg(all(
                feature = "liveliness-get",
                feature = "queryable",
                feature = "listen",
                feature = "threads"
            ))]
            Command::EndAndAnswer(ended, answered, key) => {
                use wz_session_core::response_sink::DeclareReplySink;
                let _ = self.actions.batch_start();
                let _ = self.actions.send_declare_final_reply(ended);
                let _ = self.actions.send_declare_token_reply(7, key, answered);
                let _ = self.actions.send_declare_final_reply(answered);
                let _ = self.actions.batch_stop();
            }
            #[cfg(all(feature = "std", feature = "push", feature = "declare"))]
            Command::EndAnswer(id) => {
                use wz_session_core::response_sink::DeclareReplySink;
                let _ = self.actions.send_declare_final_reply(id);
            }
            #[cfg(all(feature = "std", feature = "push", feature = "declare"))]
            Command::Tell(message) => {
                let _ = self.actions.send_network_message(message, true, false);
            }
            #[cfg(feature = "liveliness")]
            Command::DeclareToken(id, key) => {
                let _ = self
                    .observer
                    .borrow_mut()
                    .with_app(|app| app.local_tokens.register(u64::from(id), key));
                let _ = self.actions.send_declare_token(
                    id,
                    wz_session_core::named_key::NamedKey::literal(key).expect("a key"),
                );
            }
            #[cfg(feature = "liveliness")]
            Command::UndeclareToken(id) => {
                self.observer
                    .borrow_mut()
                    .with_app(|app| app.local_tokens.unregister(id));
                let _ = self.actions.send_undeclare_token(id);
            }
            #[cfg(feature = "liveliness-get")]
            Command::StrayToken(id, key) => self.stray.set(Some((id, key))),
            #[cfg(feature = "liveliness-get")]
            Command::InitialTokens(tokens) => {
                use wz_session_core::extbound::INITIAL_INTEREST_ID;
                use wz_session_core::response_sink::DeclareReplySink;
                let _ = self.actions.batch_start();
                for &(id, key) in tokens {
                    let _ = self
                        .observer
                        .borrow_mut()
                        .with_app(|app| app.local_tokens.register(id, key));
                    let _ = self
                        .actions
                        .send_declare_token_reply(id, key, INITIAL_INTEREST_ID);
                }
                let _ = self.actions.send_declare_final_reply(INITIAL_INTEREST_ID);
                let _ = self.actions.batch_stop();
            }
            #[cfg(all(feature = "open-plan", feature = "gossip", feature = "liveliness"))]
            Command::TellList(list) => {
                let _ = self.actions.send_linkstate_list(list, true);
            }
            #[cfg(all(feature = "open-plan", feature = "gossip", feature = "liveliness"))]
            Command::EndDeclarations => {
                use wz_session_core::extbound::INITIAL_INTEREST_ID;
                use wz_session_core::response_sink::DeclareReplySink;
                let _ = self.actions.send_declare_final_reply(INITIAL_INTEREST_ID);
            }
            #[cfg(feature = "liveliness")]
            Command::HoldToken(id, key) => {
                let _ = self
                    .observer
                    .borrow_mut()
                    .with_app(|app| app.local_tokens.register(id, key));
                self.seen.lock().unwrap().held += 1;
            }
            #[cfg(feature = "push")]
            Command::Push(key, value) => {
                let _ = self.actions.send_push_literal(key, value, true);
            }
            #[cfg(all(feature = "listen", feature = "push"))]
            Command::PushBestEffort(key, value) => {
                let _ = self.actions.send_push_literal(key, value, false);
            }
            #[cfg(any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ))]
            Command::DeclareSubscriberBatch(declared) => {
                let _ = self.actions.batch_start();
                for &(id, key) in declared {
                    let _ = self.actions.send_declare_subscriber(
                        id,
                        wz_session_core::named_key::NamedKey::literal(key).expect("a key"),
                    );
                }
                let _ = self.actions.batch_stop();
            }
            #[cfg(feature = "push")]
            Command::PushBatch(key, count) => {
                let _ = self.actions.batch_start();
                for index in 0..count {
                    let _ = self.actions.send_push_literal(key, &[index], true);
                }
                let _ = self.actions.batch_stop();
            }
            #[cfg(feature = "push")]
            Command::PushStamped(key, value) => {
                let stamp = router_stamp(self.zid);
                let meta = wz_session_core::metadata::PushMetadata {
                    timestamp: Some(&stamp),
                    ..Default::default()
                };
                let _ = self
                    .actions
                    .send_push_with_meta_literal(key, value, true, &meta);
            }
            #[cfg(wz_push_runs)]
            Command::PushAttached(key, value, attachment) => {
                use wz_session_core::push_build::{
                    build_push_del_literal_with_meta, build_push_literal_with_meta,
                };
                let meta = wz_session_core::metadata::PushMetadata {
                    attachment,
                    ..Default::default()
                };
                let push = match value {
                    Some(value) => build_push_literal_with_meta(key, value, &meta),
                    None => build_push_del_literal_with_meta(key, &meta),
                }
                .expect("a publication");
                let _ = self.actions.send_network_message(
                    NetworkMessage::Push(Box::new(push)),
                    true,
                    false,
                );
            }
            #[cfg(wz_push_runs)]
            Command::PushEach(key, each) => {
                use wz_session_core::sample::{EncodingRef, SourceInfo, TimestampHint};
                let _ = self.actions.batch_start();
                for said in each {
                    let source = said.source.map(|(zid, sn)| SourceInfo::new(zid, 7, sn));
                    let stamp = said
                        .time
                        .map(|time| TimestampHint::new(time, &[self.zid; 4]).unwrap());
                    let meta = wz_session_core::metadata::PushMetadata {
                        timestamp: stamp.as_ref(),
                        encoding: said
                            .encoding
                            .map(|(packed_id, schema)| EncodingRef { packed_id, schema }),
                        source_info: source.as_ref(),
                        attachment: said.attachment,
                        ..Default::default()
                    };
                    let _ = match said.payload {
                        Some(value) => self
                            .actions
                            .send_push_with_meta_literal(key, value, true, &meta),
                        None => self
                            .actions
                            .send_push_del_with_meta_literal(key, true, &meta),
                    };
                }
                let _ = self.actions.batch_stop();
            }
            #[cfg(wz_push_runs)]
            Command::PushNamed(keys) => {
                use wz_session_core::push_build::{build_push_aliased, build_push_literal};
                let _ = self.actions.batch_start();
                for ((id, text), place) in keys.into_iter().zip(0u8..) {
                    let push = match (id, text) {
                        (0, Some(key)) => build_push_literal(key, &[place]),
                        _ => build_push_aliased(id, text, &[place]),
                    }
                    .expect("a publication");
                    let _ = self.actions.send_network_message(
                        NetworkMessage::Push(Box::new(push)),
                        true,
                        false,
                    );
                }
                let _ = self.actions.batch_stop();
            }
            #[cfg(wz_push_runs)]
            Command::PushThenName(id, says) => {
                use wz_session_core_test_support as fx;
                let _ = self.actions.batch_start();
                for place in 0..2u8 {
                    let push = wz_session_core::push_build::build_push_aliased(id, None, &[place])
                        .expect("a Push naming an id");
                    let _ = self.actions.send_network_message(
                        NetworkMessage::Push(Box::new(push)),
                        true,
                        false,
                    );
                }
                for said in says {
                    let declare = match said {
                        Some(key) => fx::declare(fx::decl_kexpr(id.into(), key)),
                        None => fx::declare(fx::undecl_kexpr(id.into())),
                    };
                    let _ = self.actions.send_network_message(
                        NetworkMessage::Declare(Box::new(fx::stamped(declare))),
                        true,
                        false,
                    );
                }
                let _ = self.actions.batch_stop();
            }
            #[cfg(feature = "push")]
            Command::PushReceiverAlias(id, value) => {
                let _ =
                    self.actions
                        .send_network_message(push_on_receivers_id(id, value), true, false);
            }
            #[cfg(all(feature = "threads", feature = "push"))]
            Command::AnswerPushes(id) => self.echo.set(Some(id)),
            #[cfg(all(feature = "threads", feature = "push", feature = "liveliness-get"))]
            Command::AnswerSubscriberByAlias(interest, id, key) => {
                use wz_session_core_test_support as fx;
                let subscriber = fx::stamped(fx::answering(
                    fx::declare(fx::decl_subscriber_nonlocal(id, key, None)),
                    interest,
                ));
                let _ = self.actions.batch_start();
                let _ = self.actions.send_network_message(
                    NetworkMessage::Declare(Box::new(subscriber)),
                    true,
                    false,
                );
                let _ = self.actions.send_network_message(
                    NetworkMessage::Declare(Box::new(fx::stamped(fx::answering(
                        fx::declare(fx::decl_final()),
                        interest,
                    )))),
                    true,
                    false,
                );
                let _ = self.actions.batch_stop();
            }
            #[cfg(any(
                feature = "push",
                all(feature = "listen", feature = "interest-answer", feature = "queryable")
            ))]
            Command::DeclareKeyexpr(id, key) => {
                use wz_session_core_test_support as fx;
                let declare = fx::stamped(fx::declare(fx::decl_kexpr(id.into(), key)));
                let _ = self.actions.send_network_message(
                    NetworkMessage::Declare(Box::new(declare)),
                    true,
                    false,
                );
            }
            #[cfg(feature = "push")]
            Command::PushThenUndeclareSubscriber(id, key, value) => {
                let _ = self.actions.batch_start();
                let _ = self.actions.send_push_literal(key, value, true);
                let _ = self.actions.send_undeclare_subscriber(id);
                let _ = self.actions.batch_stop();
            }
            #[cfg(feature = "push")]
            Command::DeclarePushKeepAlivePush(id, key, first, second) => {
                use wz_session_core_test_support as fx;
                let aliased = |value: &[u8]| {
                    NetworkMessage::Push(Box::new(
                        wz_session_core::push_build::build_push_aliased(id, None, value)
                            .expect("a Push naming an id"),
                    ))
                };
                let declare = fx::stamped(fx::declare(fx::decl_kexpr(id.into(), key)));
                let _ = self.actions.batch_start();
                let _ = self.actions.send_network_message(
                    NetworkMessage::Declare(Box::new(declare)),
                    true,
                    false,
                );
                let _ = self
                    .actions
                    .send_network_message(aliased(first), true, false);
                let _ = self
                    .actions
                    .send_keep_alive(&mut wz_session_core::driver_loop::Unread);
                let _ = self
                    .actions
                    .send_network_message(aliased(second), true, false);
                let _ = self.actions.batch_stop();
            }
            #[cfg(all(feature = "push", feature = "rx-key-plans"))]
            Command::PushAlias(id, value) => {
                let push = wz_session_core::push_build::build_push_aliased(id, None, value)
                    .expect("a Push naming an id");
                let _ = self.actions.send_network_message(
                    NetworkMessage::Push(Box::new(push)),
                    true,
                    false,
                );
            }
            #[cfg(all(feature = "push", any(feature = "query", feature = "router")))]
            Command::PushById(id, rest, value) => {
                let push = wz_session_core::push_build::build_push_aliased(id, rest, value)
                    .expect("a Push naming an id");
                let _ = self.actions.send_network_message(
                    NetworkMessage::Push(Box::new(push)),
                    true,
                    false,
                );
            }
            #[cfg(all(feature = "push", feature = "listen", feature = "declare"))]
            Command::DeclareSubscriberById(key, id) => {
                use wz_session_core_test_support as fx;
                let declare = fx::stamped(fx::declare(fx::decl_subscriber(id.into(), key, None)));
                let _ = self.actions.send_network_message(
                    NetworkMessage::Declare(Box::new(declare)),
                    true,
                    false,
                );
            }
            #[cfg(all(feature = "push", feature = "listen", feature = "declare"))]
            Command::RebindKeyexpr(id, key) => {
                use wz_session_core_test_support as fx;
                let _ = self.actions.batch_start();
                for declare in [
                    fx::stamped(fx::declare(fx::undecl_kexpr(id.into()))),
                    fx::stamped(fx::declare(fx::decl_kexpr(id.into(), key))),
                ] {
                    let _ = self.actions.send_network_message(
                        NetworkMessage::Declare(Box::new(declare)),
                        true,
                        false,
                    );
                }
                let _ = self.actions.batch_stop();
            }
            #[cfg(feature = "push")]
            Command::PushAliasThenUndeclare(id, value) => {
                use wz_session_core_test_support as fx;
                let aliased = || {
                    NetworkMessage::Push(Box::new(
                        wz_session_core::push_build::build_push_aliased(id, None, value)
                            .expect("a Push naming an id"),
                    ))
                };
                let undeclare = fx::stamped(fx::declare(fx::undecl_kexpr(id.into())));
                let _ = self.actions.batch_start();
                let _ = self.actions.send_network_message(aliased(), true, false);
                let _ = self.actions.send_network_message(
                    NetworkMessage::Declare(Box::new(undeclare)),
                    true,
                    false,
                );
                let _ = self.actions.send_network_message(aliased(), true, false);
                let _ = self.actions.batch_stop();
            }
            #[cfg(all(feature = "push", feature = "listen"))]
            Command::DeclaredPutThenClose(id, key, value) => {
                use wz_session_core_test_support as fx;
                let declare = fx::stamped(fx::declare(fx::decl_kexpr(id.into(), key)));
                let push = wz_session_core::push_build::build_push_aliased(id, None, value)
                    .expect("a Push naming an id");
                let undeclare = fx::stamped(fx::declare(fx::undecl_kexpr(id.into())));
                for message in [
                    NetworkMessage::Declare(Box::new(declare)),
                    NetworkMessage::Push(Box::new(push)),
                    NetworkMessage::Declare(Box::new(undeclare)),
                ] {
                    let _ = self.actions.send_network_message(message, true, false);
                }
                self.actions.send_close_with_reason(CloseReason::Generic);
                self.local.run_until_idle();
                return false;
            }
            #[cfg(any(
                all(
                    feature = "push",
                    any(feature = "listen", feature = "std"),
                    feature = "declare"
                ),
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event",
                feature = "declaration-sync-lose-link"
            ))]
            Command::FinishInitial => {
                use wz_session_core::response_sink::DeclareReplySink;
                let _ = self
                    .actions
                    .send_declare_final_reply(wz_session_core::extbound::INITIAL_INTEREST_ID);
            }
            #[cfg(any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event",
                all(feature = "push", any(feature = "query", feature = "router"))
            ))]
            Command::SkipReliable => {
                let _ = self.actions.next_outbound_frame_sn(
                    wz_session_core::qos::Priority::DEFAULT,
                    true,
                    self.actions.negotiated_sn_mask(),
                );
            }
            #[cfg(all(feature = "listen", feature = "push", feature = "query"))]
            Command::SkipBestEffort => {
                let _ = self.actions.next_outbound_frame_sn(
                    wz_session_core::qos::Priority::DEFAULT,
                    false,
                    self.actions.negotiated_sn_mask(),
                );
            }
            #[cfg(all(
                feature = "lost-declarations-asked",
                feature = "push",
                feature = "udp-listen",
                feature = "query",
                feature = "queryable",
                feature = "connectivity",
                feature = "liveliness"
            ))]
            Command::SayAgain {
                ask,
                subscribers,
                tokens,
                whole,
            } => {
                use wz_session_core::response_sink::DeclareReplySink;
                for &(id, key) in subscribers {
                    let _ = self.actions.send_declare_subscriber_reply(id, key, ask);
                }
                for &(id, key) in tokens {
                    let _ = self.actions.send_declare_token_reply(id, key, ask);
                }
                if whole {
                    let _ = self.actions.send_declare_final_reply(ask);
                }
            }
            #[cfg(all(
                feature = "lost-declarations-asked",
                feature = "push",
                feature = "udp-listen",
                feature = "query",
                feature = "queryable",
                feature = "connectivity",
                feature = "liveliness"
            ))]
            Command::AnswersByNumber(entities) => self.numbered.set(Some(entities)),
            Command::Close => {
                self.actions.send_close_with_reason(CloseReason::Generic);
                self.local.run_until_idle();
                return false;
            }
            #[cfg(all(
                feature = "shared-key-ids",
                feature = "push",
                feature = "listen",
                feature = "declare",
                feature = "query",
                feature = "queryable",
                feature = "liveliness-get"
            ))]
            Command::Say(message) => {
                let _ = self.actions.send_network_message(*message, true, false);
            }
            Command::Query(rid, key) => {
                let _ = self.actions.send_request_query(rid, 0, Some(key));
            }
            #[cfg(all(feature = "push", feature = "request-put-del"))]
            Command::RequestPublication(rid, key, value) => {
                let _ = self.actions.send_network_message(
                    request_publication(rid, key, value),
                    true,
                    false,
                );
            }
            #[cfg(feature = "queryable")]
            Command::QueryOf(rid, key, qos) => {
                if let Some(key) = wz_session_core::wire_key::WireKey::from_parts(0, Some(key)) {
                    let _ = self
                        .actions
                        .send_get_parts(wz_session_core::query_parts::GetParts {
                            rid,
                            key,
                            query: &wz_session_core::query_parts::QueryParts {
                                qos,
                                ..wz_session_core::query_parts::QueryParts::PLAIN
                            },
                        });
                }
            }
            #[cfg(feature = "queryable")]
            Command::QueryAnyke(rid, key) => {
                if let Some(key) = wz_session_core::wire_key::WireKey::from_parts(0, Some(key)) {
                    let _ = self
                        .actions
                        .send_get_parts(wz_session_core::query_parts::GetParts {
                            rid,
                            key,
                            query: &wz_session_core::query_parts::QueryParts {
                                anyke: true,
                                ..wz_session_core::query_parts::QueryParts::PLAIN
                            },
                        });
                }
            }
            #[cfg(all(wz_owes_answers, not(wz_one_lock)))]
            Command::QueryLong(rid, key, bytes) => {
                if let Some(key) = wz_session_core::wire_key::WireKey::from_parts(0, Some(key)) {
                    let parameters = vec![b'a'; bytes];
                    let _ = self
                        .actions
                        .send_get_parts(wz_session_core::query_parts::GetParts {
                            rid,
                            key,
                            query: &wz_session_core::query_parts::QueryParts {
                                parameters: &parameters,
                                ..wz_session_core::query_parts::QueryParts::PLAIN
                            },
                        });
                }
            }
            #[cfg(feature = "queryable")]
            Command::QueryBatch(first, count, key) => {
                let _ = self.actions.batch_start();
                for index in 0..count {
                    let rid = first + wz_session_core::wire_id::RequestId::from(index);
                    let _ = self.actions.send_request_query(rid, 0, Some(key));
                }
                let _ = self.actions.batch_stop();
            }
            #[cfg(all(feature = "push", feature = "queryable"))]
            Command::QueryBetweenPushes(pushed, rid, asked) => {
                let _ = self.actions.batch_start();
                let _ = self.actions.send_push_literal(pushed, b"before", true);
                let _ = self.actions.send_request_query(rid, 0, Some(asked));
                let _ = self.actions.send_push_literal(pushed, b"after", true);
                let _ = self.actions.batch_stop();
            }
            #[cfg(all(feature = "push", feature = "queryable"))]
            Command::PushBetweenQueries(rid, asked, pushed) => {
                let _ = self.actions.batch_start();
                let _ = self.actions.send_request_query(rid, 0, Some(asked));
                let _ = self.actions.send_push_literal(pushed, b"between", true);
                let _ = self.actions.send_request_query(rid + 1, 0, Some(asked));
                let _ = self.actions.batch_stop();
            }
            #[cfg(all(
                feature = "queryable",
                any(
                    feature = "push",
                    all(
                        feature = "shared-key-ids",
                        feature = "listen",
                        feature = "query",
                        feature = "threads"
                    )
                )
            ))]
            Command::QueryById(rid, id, rest) => {
                let _ = self.actions.send_request_query(rid, id, rest);
            }
            #[cfg(all(feature = "router", feature = "queryable", feature = "query"))]
            Command::QueryReceiverAlias(rid, id) => {
                let _ =
                    self.actions
                        .send_network_message(query_on_receivers_id(rid, id), true, false);
            }
            #[cfg(feature = "query")]
            Command::Answer(key, value) => {
                self.observer
                    .borrow_mut()
                    .with_app(|app| {
                        app.queryables.register_sink(
                            key,
                            Locality::Any,
                            false,
                            BoxedQuerySink::new(
                                move |query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                                    let _ = out.send(AnswerParts::keyed(query.keyexpr, value));
                                },
                            ),
                        )
                    })
                    .expect("the router's queryable");
                self.seen.lock().unwrap().settled = true;
            }
            #[cfg(all(feature = "push", feature = "query"))]
            Command::AnswerStamped(key, values) => {
                let first = router_stamp(self.zid);
                self.observer
                    .borrow_mut()
                    .with_app(|app| {
                        app.queryables.register_sink(
                            key,
                            Locality::Any,
                            false,
                            BoxedQuerySink::new(
                                move |query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                                    for (later, value) in values {
                                        let mut stamp = first.clone();
                                        stamp.time += later;
                                        let _ = out.send(AnswerParts::keyed_stamped(
                                            query.keyexpr,
                                            value,
                                            None,
                                            (&stamp).into(),
                                        ));
                                    }
                                },
                            ),
                        )
                    })
                    .expect("the router's queryable");
                self.seen.lock().unwrap().settled = true;
            }
            #[cfg(all(feature = "push", feature = "query"))]
            Command::AnswerOnKeysStamped(key, replies) => {
                let first = router_stamp(self.zid);
                self.observer
                    .borrow_mut()
                    .with_app(|app| {
                        app.queryables.register_sink(
                            key,
                            Locality::Any,
                            false,
                            BoxedQuerySink::new(
                                move |_query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                                    for (answered, later, value) in replies {
                                        let mut stamp = first.clone();
                                        stamp.time += later;
                                        out.send(AnswerParts::keyed_stamped(
                                            answered,
                                            value,
                                            None,
                                            (&stamp).into(),
                                        ))
                                        .expect("the stand-in sends each reply");
                                    }
                                },
                            ),
                        )
                    })
                    .expect("the router's queryable");
                self.seen.lock().unwrap().settled = true;
            }
            #[cfg(feature = "query")]
            Command::AnswerOnKeys(key, keys, value) => {
                self.observer
                    .borrow_mut()
                    .with_app(|app| {
                        app.queryables.register_sink(
                            key,
                            Locality::Any,
                            false,
                            BoxedQuerySink::new(
                                move |_query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                                    for answered in keys {
                                        let _ = out.send(AnswerParts::keyed(answered, value));
                                    }
                                },
                            ),
                        )
                    })
                    .expect("the router's queryable");
                self.seen.lock().unwrap().settled = true;
            }
            #[cfg(feature = "query")]
            Command::Silence => {
                self.silent.set(true);
                self.seen.lock().unwrap().settled = true;
            }
            #[cfg(feature = "query")]
            Command::EndReplies(rid) => self
                .actions
                .send_response_final(rid, wz_session_core::sample::QosLevel::DEFAULT),
            #[cfg(feature = "query")]
            Command::TellTimeouts(first, second) => {
                let _ = self.actions.batch_start();
                self.apply(Command::TellTimeout(first));
                self.apply(Command::TellTimeout(second));
                let _ = self.actions.batch_stop();
            }
            #[cfg(all(
                feature = "query",
                feature = "queryable",
                feature = "listen",
                feature = "push",
                feature = "threads"
            ))]
            Command::ReplyAndEnd(rid, key) => {
                let reply = wz_session_core::response_build::build_response_reply(
                    rid,
                    wz_session_core::wire_key::WireKey::literal(key).expect("a literal key"),
                    b"v",
                )
                .expect("a reply of a few bytes");
                let _ = self.actions.batch_start();
                let _ = self.actions.send_network_message(
                    NetworkMessage::Response(Box::new(reply)),
                    true,
                    false,
                );
                self.apply(Command::EndReplies(rid));
                let _ = self.actions.batch_stop();
            }
            #[cfg(feature = "query")]
            Command::ReplyBatch(rid, key, count) => {
                let _ = self.actions.batch_start();
                for _ in 0..count {
                    let reply = wz_session_core::response_build::build_response_reply(
                        rid,
                        wz_session_core::wire_key::WireKey::literal(key).expect("a literal key"),
                        b"v",
                    )
                    .expect("a reply of a few bytes");
                    let _ = self.actions.send_network_message(
                        NetworkMessage::Response(Box::new(reply)),
                        true,
                        false,
                    );
                }
                let _ = self.actions.batch_stop();
            }
            #[cfg(feature = "query")]
            Command::TellTimeout(rid) => {
                let err =
                    wz_session_core::response_build::build_response_timeout_err(rid, &[self.zid])
                        .expect("a timeout naming its responder");
                let _ = self.actions.send_network_message(
                    NetworkMessage::Response(Box::new(err)),
                    true,
                    false,
                );
            }
            #[cfg(all(
                feature = "advanced",
                feature = "ticker",
                feature = "query",
                feature = "liveliness"
            ))]
            Command::PushSequenced(key, value, sn) => {
                let source = wz_session_core::sample::SourceInfo::new(
                    &ADVANCED_PUBLISHER_ZID,
                    ADVANCED_PUBLISHER_EID,
                    sn,
                );
                let meta = wz_session_core::metadata::PushMetadata {
                    source_info: Some(&source),
                    ..Default::default()
                };
                let _ = self
                    .actions
                    .send_push_with_meta_literal(key, value, true, &meta);
            }
            #[cfg(all(
                feature = "advanced",
                feature = "ticker",
                feature = "query",
                feature = "liveliness"
            ))]
            Command::HoldCache(sns) => {
                self.hold_cache(ADVANCED_PUBLISHER_KEY, sns, None, true);
            }
            #[cfg(all(
                feature = "advanced",
                feature = "ticker",
                feature = "query",
                feature = "liveliness"
            ))]
            Command::HoldCacheDeleting(sns, deleted) => {
                self.hold_cache(ADVANCED_PUBLISHER_KEY, sns, Some(deleted), true);
            }
            #[cfg(all(
                feature = "advanced",
                feature = "ticker",
                feature = "query",
                feature = "liveliness"
            ))]
            Command::HoldUnnumberedCache(key, sns) => {
                self.hold_cache(key, sns, None, false);
            }
            #[cfg(all(
                feature = "advanced",
                feature = "ticker",
                feature = "query",
                feature = "liveliness",
                feature = "push"
            ))]
            Command::PushStampedBy(key, value, time, clock) => {
                let stamp = wz_session_core::sample::TimestampHint::new(time, &[clock]).unwrap();
                let meta = wz_session_core::metadata::PushMetadata {
                    timestamp: Some(&stamp),
                    ..Default::default()
                };
                let _ = self
                    .actions
                    .send_push_with_meta_literal(key, value, true, &meta);
            }
        }
        true
    }

    /// Hold a cache at `key` that answers as an advanced publisher's own does, out of one sample
    /// for each number of `sns`: the number its payload, the one of `deleted` a delete, and
    /// each `numbered` by its source or by nothing.
    #[cfg(all(
        feature = "advanced",
        feature = "ticker",
        feature = "query",
        feature = "liveliness"
    ))]
    fn hold_cache(&self, key: &'static str, sns: &[u8], deleted: Option<u8>, numbered: bool) {
        use wz_ext_pubsub::advanced_cache::{CacheConfig, CacheStore, SampleBody};
        use wz_session_core::sample::{SampleKind, SourceInfo, TimestampHint};
        // The ring holds every sample it is given: the default depth is one, and a cache
        // of one answers a range with its last sample alone.
        let store = CacheStore::new(CacheConfig {
            max_samples: sns.len().max(1),
            ..CacheConfig::default()
        });
        for &sn in sns {
            let source = SourceInfo::new(
                &ADVANCED_PUBLISHER_ZID,
                ADVANCED_PUBLISHER_EID,
                u32::from(sn),
            );
            let payload = [sn];
            let body = if deleted == Some(sn) {
                SampleBody::of("demo/data", &[], SampleKind::Del)
            } else {
                SampleBody::of("demo/data", &payload, SampleKind::Put)
            };
            store.retain(
                body,
                numbered.then_some(source.view()),
                &TimestampHint::new(100 + u64::from(sn), &ADVANCED_PUBLISHER_ZID).unwrap(),
            );
        }
        let cache = store.query_handler(|| 0);
        let asked = self.seen.clone();
        self.observer
            .borrow_mut()
            .with_app(|app| {
                app.queryables.register_sink(
                    key,
                    Locality::Any,
                    false,
                    BoxedQuerySink::new(move |query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                        asked.lock().unwrap().selectors.push(
                            String::from_utf8_lossy(query.parameters.unwrap_or(&[])).into_owned(),
                        );
                        cache(query, out);
                    }),
                )
            })
            .expect("the router's cache");
        self.seen.lock().unwrap().settled = true;
    }
}

impl<C: ClockSource + 'static> Drop for StandInSession<C> {
    fn drop(&mut self) {
        // The session's task holds the stand-in's end: it goes first, so the end's address is
        // free for a stand-in made after this one.
        self.local.drop_tasks();
    }
}

/// The time the router stamps what it is told to stamp, under its own zid.
#[cfg(feature = "push")]
fn router_stamp(zid: u8) -> wz_session_core::sample::TimestampHint {
    wz_session_core::sample::TimestampHint::new(0x6000_0000_0000_0001, &[zid; 4]).unwrap()
}

/// The values a node selects when every node of its deployment holds one dictionary of key ids
/// and the others send no declarations: keys named by the dictionary, a zid headed by the node's
/// own address, the replay paced, a query on an id nobody declared answered at once, and a write
/// filter that asks no peer.
#[cfg(all(feature = "shared-key-ids", feature = "listen"))]
const SHARED_DICTIONARY_VALUES: [(&str, &str); 6] = [
    ("key-wire-form", "shared"),
    ("handshake-cookie", "fixed"),
    ("declaration-sync-pacing", "on"),
    ("query-unanswerable-final", "empty-final"),
    ("zid-derivation", "address-ports"),
    ("write-filter-scope", "off"),
];

/// The defaults with [`SHARED_DICTIONARY_VALUES`] over them. The test build keeps every value of
/// wz's own of every policy in its domain (`policy-selection`, a dev-dependency), so each value is selected.
/// Read by the tests of the dictionary's key ids and of the write filter, both of a listening build.
#[cfg(all(feature = "shared-key-ids", feature = "listen"))]
fn shared_dictionary_policy() -> wz_session_core::policy::SessionPolicy {
    use wz_session_core::policy::POLICIES;
    let mut policy = wz_session_core::policy::SessionPolicy::defaults();
    for (id, value) in SHARED_DICTIONARY_VALUES {
        let entry = POLICIES
            .iter()
            .find(|entry| entry.id() == id)
            .expect("each value names a declared policy");
        entry
            .select(&mut policy, value)
            .expect("policy-selection keeps every value in the test build's domain");
    }
    policy
}

/// A client's config for `router`, which redials none.
fn config(router: &Router) -> Stated {
    client_config().dial(vec![router.endpoint()])
}

/// The four-byte zid of `byte` a test's config states.
fn config_zid(byte: u8) -> Option<SessionZid> {
    SessionZid::new(&[byte; 4]).ok()
}

/// A declared entity's write that brings nothing of its own, of an entity whose plain way was kept
/// from `PublishOptions::put`, as the tests keep theirs unless they say otherwise: it rides as
/// that way does.
/// A session of a build without the Push answers each publish of the port by its own name, with
/// nothing sent: the general put, the plain put through a write filter and a filtered write. The
/// port's provided answers are what such a session gives, in a build where another crate asked the
/// port for its publishes. Red if a build that leaves the Push out sends a publish, or answers one
/// as sent or suppressed.
#[cfg(not(feature = "push"))]
#[test]
fn a_session_built_without_the_push_refuses_each_publish_by_name() {
    use wz_capi_port::FanoutError;
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let session: &Engine = &engine;
    let options = PublishOptions::put();
    assert_eq!(
        SessionApi::publish_on_wire_all(
            session,
            "demo/no-push",
            &WireKey::literal(),
            b"v",
            &options
        ),
        Err(FanoutError::NoPush),
        "the general put"
    );
    let filter = SessionApi::declare_write_filter(
        session,
        FilterPlane::Subscribers,
        "demo/no-push",
        &WireKey::literal(),
        None,
        Locality::Remote,
        None,
    )
    .expect("a session with ids left declares")
    .id;
    // Such a build reads no options as a plain put, so the facts of one are written out.
    let params = wz_session_core::publish_options::PlainPutParams {
        destination: Locality::Remote,
        qos: None,
        send: wz_session_core::publish_options::SendAs {
            reliable: true,
            express: false,
            priority: wz_session_core::qos::Priority::DEFAULT,
        },
    };
    assert_eq!(
        SessionApi::put_plain_filtered(session, filter, b"v", &params),
        FilteredPut::Sent(Err(FanoutError::NoPush)),
        "the plain put through a write filter"
    );
    assert_eq!(
        SessionApi::publish_filtered(
            session,
            filter,
            b"v",
            wz_capi_port::FilteredWrite::Options(&options)
        ),
        FilteredPut::Sent(Err(FanoutError::NoPush)),
        "a filtered write with options of its own"
    );
    SessionDrive::close(session);
}

/// A test's bare write, of an entity declared with a put's default options.
#[cfg(feature = "push")]
fn bare() -> wz_capi_port::FilteredWrite<'static> {
    wz_capi_port::FilteredWrite::Bare(
        bare_facts(),
        wz_session_core::publish_options::WriteOwn::NONE,
    )
}

/// The facts of an entity declared with a put's default options.
#[cfg(feature = "push")]
pub(crate) fn bare_facts() -> &'static wz_session_core::session_tables::FilterFacts {
    let params = PublishOptions::put()
        .plain_put_params()
        .expect("a put with no options of its own is plain");
    facts_of(wz_session_core::publish_options::QosLevels::of_plain(
        &params,
    ))
}

/// A test's put of the entity write filter `filter` is for, made as a publisher's door makes one:
/// a bare one is sent from the filter's plan where one stands (`SessionApi::publish_kept`), and
/// every other, and a bare one no plan stands for, through `SessionApi::publish_filtered`.
#[cfg(feature = "push")]
trait DoorPut: SessionApi {
    fn put_as_door(
        &self,
        filter: wz_capi_port::FilterId,
        payload: &[u8],
        write: wz_capi_port::FilteredWrite<'_>,
    ) -> FilteredPut {
        if let wz_capi_port::FilteredWrite::Bare(facts, own) = write {
            let kept = if own.is_none() {
                self.publish_kept(filter, payload, facts)
            } else {
                self.publish_kept_own(filter, &payload.into(), facts, &own.kept())
            };
            if let Some(sent) = kept {
                return FilteredPut::Sent(sent);
            }
        }
        self.publish_filtered(filter, payload, write)
    }

    /// [`Self::put_as_door`] of a bare put of an entity declared with a put's default options.
    fn put_bare(&self, filter: wz_capi_port::FilterId, payload: &[u8]) -> FilteredPut {
        self.put_as_door(filter, payload, bare())
    }
}

#[cfg(feature = "push")]
impl<T: SessionApi + ?Sized> DoorPut for T {}

/// A put of the entity write filter `filter` is for, made as its door makes one that brings nothing
/// of its own: from its plan where one stands, else the plain way its row keeps, and with `opts`, the options it was declared with,
/// where the session answers that it is not plain. What it came to, and whether it was sent with
/// them.
#[cfg(feature = "push")]
pub(crate) fn put_by_door(
    session: &(impl wz_capi_port::SessionApi + ?Sized),
    filter: wz_capi_port::FilterId,
    payload: &[u8],
    opts: &PublishOptions<'_>,
) -> (FilteredPut, bool) {
    use wz_capi_port::FilteredWrite;
    let facts = facts_of(wz_session_core::publish_options::QosLevels::of_options(
        opts,
    ));
    if let Some(sent) = session.publish_kept(filter, payload, facts) {
        return (FilteredPut::Sent(sent), false);
    }
    match session.put_as_door(
        filter,
        payload,
        FilteredWrite::Bare(facts, wz_session_core::publish_options::WriteOwn::NONE),
    ) {
        FilteredPut::NotPlain => (
            session.publish_filtered(filter, payload, FilteredWrite::Options(opts)),
            true,
        ),
        put => (put, false),
    }
}

/// A write that brings `body` and rides by its entity's levels.
#[cfg(all(feature = "push", wz_prepared_puts))]
pub(crate) fn brings<'a>(
    body: &'a wz_session_core::publish_options::WriteBody<'a>,
) -> wz_session_core::publish_options::WriteOwn<'a> {
    wz_session_core::publish_options::WriteOwn {
        body: Some(body),
        ..wz_session_core::publish_options::WriteOwn::NONE
    }
}

/// The facts of a test's entity that writes with `levels`, its word as a door's declaration
/// writes it in its filter's row: what a test's bare write is made with. One for each levels on
/// each thread, kept for the test's run.
#[cfg(feature = "push")]
pub(crate) fn facts_of(
    levels: wz_session_core::publish_options::QosLevels,
) -> &'static wz_session_core::session_tables::FilterFacts {
    use wz_session_core::session_tables::FilterFacts;
    std::thread_local! {
        static MADE: core::cell::RefCell<Vec<&'static FilterFacts>> =
            const { core::cell::RefCell::new(Vec::new()) };
    }
    let word = FilterFacts::word_of(levels, None).expect("levels and no encoding make a word");
    MADE.with(|made| {
        let mut made = made.borrow_mut();
        if let Some(facts) = made
            .iter()
            .find(|facts| facts.word().load(Ordering::Relaxed) == word)
        {
            return *facts;
        }
        let facts: &'static FilterFacts = Box::leak(Box::new(FilterFacts::zero()));
        facts.word().store(word, Ordering::Relaxed);
        made.push(facts);
        facts
    })
}

/// A batch under which the longest message a session rejoins (`PICO_FRAG_MAX_BYTES`) leaves in a
/// chain of more frames than a link's ring holds records, and which a session's links and its groups
/// both take as it opens, however long a message the build lets it rejoin.
#[cfg(all(
    feature = "push",
    any(
        wz_atomic_tx,
        all(wz_promises, feature = "threads", feature = "model"),
        all(
            feature = "publish-targets",
            feature = "listen",
            feature = "query",
            feature = "queryable",
            feature = "threads"
        )
    )
))]
const SHORT_BATCH: usize = {
    let opens = wz_session_core::limits::SessionLimits::defaults();
    let (link, group) = (
        opens.pico_unicast_batch_bytes(),
        opens.pico_multicast_batch_bytes(),
    );
    let opens = if group < link { group } else { link };
    let of_a_chain =
        wz_session_core::caps::PICO_FRAG_MAX_BYTES / (wz_session_core::tx_ring::RING_RECORDS + 3);
    if of_a_chain < opens {
        of_a_chain
    } else {
        opens
    }
};

/// A payload whose put leaves, under [`SHORT_BATCH`], in more frames than any link's ring holds,
/// and which the session that hears it rejoins.
#[cfg(all(
    feature = "push",
    any(
        wz_atomic_tx,
        all(wz_promises, feature = "threads", feature = "model"),
        all(
            feature = "publish-targets",
            feature = "listen",
            feature = "query",
            feature = "queryable",
            feature = "threads"
        )
    )
))]
fn longer_than_a_ring() -> Vec<u8> {
    (0..wz_session_core::caps::PICO_FRAG_MAX_BYTES - SHORT_BATCH)
        .map(|at| u8::try_from(at % 251).expect("below 251"))
        .collect()
}

/// `queue` with one batch a lane, as a link of the arena holds whatever its queue says: a link whose
/// peer takes nothing keeps no more than that, where it has lanes of its own (`link-pipeline`) too.
#[cfg(any(
    wz_owes_answers,
    all(feature = "listen", feature = "push", feature = "query")
))]
pub(crate) fn one_batch_a_lane(queue: TxQueueConf) -> TxQueueConf {
    TxQueueConf {
        sizes: [1; wz_session_core::qos::Priority::NUM],
        ..queue
    }
}

/// A client's config that dials nothing and listens on nothing: what a test states the endpoints
/// of itself. A droppable message behind another send's wait for room is dropped at once, as
/// zenoh-pico's is, whatever the build's `tx-held-wait`: a test of that wait states it.
pub(crate) fn client_config() -> Stated {
    Stated::of(
        CoopConfig {
            persistence: crate::OpenPersistence::default(),
            whatami: WhatAmI::Client,
            batch_size: 1024,
            lease_ms: 10_000,
            keep_alive: KeepAliveConf::PICO,
            sn_resolution: wz_session_core::policy::SnResolution::default(),
            link_rx: LinkRxConf::default(),
            tx_queue: TxQueueConf {
                held_drop: wz_session_core::session_init_params::HeldDrop::DropAtOnce,
                ..TxQueueConf::pico_of_snapshot(
                    &wz_session_core::policy::SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::defaults(),
                )
            },
            timeouts: SessionTimeouts::spec_defaults(),
            open_timeout_ms: 5_000,
            redial_ms: None,
            reconnect: crate::Reconnect::AT_ONCE,
            dial_from: crate::DialFrom::Listed,
            idle_wait_ms: 100,
            listen: crate::open_source::Counted::default(),
            accept_pending: crate::arena::admitted_handshakes(
                &wz_session_core::limits::SessionLimits::defaults(),
            )
            .expect("the build admits its own value"),
            listen_shares: Default::default(),
            max_faces: crate::arena::admitted_faces(
                &wz_session_core::limits::SessionLimits::defaults(),
            )
            .expect("the build admits its own value"),
            groups: 0,
            initial_final: crate::InitialFinal::NO_LINK,
            reply_keys: Default::default(),
            wire_dialect: Default::default(),
            liveliness_to_self: None,
            interest_timeout: None,
            gossip: None,
            node: None,
            node_at_south: None,
            transport_mode: None,
            lease_beside_read: None,
            region: None,
            traffic_policy: None,
            shared_memory: None,
            peer_slots: None,
            stats: None,
        },
        crate::OpenAsks {
            endpoints: crate::open_source::Counted::default(),
            dial_set: crate::DialSet::FirstAnswering,
            zid: config_zid(0xb1),
            owned_address: None,
            clock_moves: None,
            node_clock: None,
            interfaces: wz_session_core::link::InterfaceBounds::BUILD,
            namespace: None,
            compression: None,
            usrpwd: None,
            pubkey: None,
            handshake_offer: None,
            max_links: None,
            scout_answer: None,
            sample_judge: None,
        },
    )
}

/// The build's limits with a group lost once joined joined again `ms` after the loss, and
/// between the joins after (`MULTICAST_REOPEN_INTERVAL_MS`). A test's sessions are given the
/// longest wait unless the test states one, so a group a test cuts stays lost for the test.
pub(crate) fn rejoined_after(ms: usize) -> wz_session_core::limits::SessionLimits {
    let mut limits = wz_session_core::limits::SessionLimits::defaults();
    limits
        .select_multicast_reopen_interval_ms(ms)
        .expect("a test build's domain holds every interval");
    limits
}

fn open(router: &Router) -> EngineHold<Engine> {
    open_with(config(router))
}

fn open_with(config: Stated) -> EngineHold<Engine> {
    let policy = crate::engine::resolve_policy(&config);
    open_with_under(config, policy)
}

/// `policy` with its session's links' fragments rejoined in their faces' reassembly Routers
/// (`reassembly-router` on), which a build carrying the Router admits and upstream leaves off: how
/// a test of the Routers opens its session.
#[cfg(feature = "reassembly-router")]
fn in_routers(
    mut policy: wz_session_core::policy::SessionPolicy,
) -> wz_session_core::policy::SessionPolicy {
    policy
        .select_reassembly_router(wz_session_core::policy::ReassemblyRouter::On)
        .expect("a build carrying reassembly-router admits it on");
    policy
}

/// [`open_with`] under `policy`, the snapshot of the session's policies a test selected.
fn open_with_under(
    config: Stated,
    policy: wz_session_core::policy::SessionPolicy,
) -> EngineHold<Engine> {
    Engine::open_stated_under(
        host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
        host::Clock,
        host::Entropy,
        config,
        policy,
    )
    .expect("the session opens")
}

/// The policies of a session that admits its links (`link-admission` on), which upstream leaves
/// off.
#[cfg(feature = "link-admission")]
fn admitting() -> wz_session_core::policy::SessionPolicy {
    let mut policy = wz_session_core::policy::SessionPolicy::defaults();
    policy
        .select_link_admission(wz_session_core::policy::LinkAdmission::On)
        .expect("a build carrying link-admission admits it on");
    policy
}

/// The policy a session opened on `opening` runs under, with its own put reaching its own
/// subscribers and its own get its own queryables, as far as the build carries each
/// (`local-subscriber` and `local-queryable` on, which upstream leaves off): what a test of that
/// delivery opens under.
#[cfg(any(feature = "local-subscriber", feature = "local-queryable"))]
fn delivering_locally(opening: &CoopConfig) -> wz_session_core::policy::SessionPolicy {
    let mut policy = crate::engine::resolve_policy(opening);
    #[cfg(feature = "local-subscriber")]
    policy
        .select_local_subscriber(wz_session_core::policy::LocalSubscriber::On)
        .expect("a build carrying local-subscriber admits it on");
    #[cfg(feature = "local-queryable")]
    policy
        .select_local_queryable(wz_session_core::policy::LocalQueryable::On)
        .expect("a build carrying local-queryable admits it on");
    policy
}

/// Step `engine` until `done`, with no bound of its own (`wz_host_test_support::stall::until`): a
/// wait that is never over says what it is for, and no host is too slow for one that is.
#[track_caller]
fn until(engine: &Engine, what: &str, mut done: impl FnMut() -> bool) {
    let mut looked = false;
    wz_host_test_support::stall::until(what, || {
        if std::mem::replace(&mut looked, true) {
            let _ = SessionDrive::read(engine, false);
        }
        done()
    });
}

// Told by the stages of the tests whose runs have stopped on a host: a listening peer's dials
// (`tests::dial_set`) and a client's rounds (`tests::routed_ping`).
#[cfg(any(feature = "listen", all(feature = "push", feature = "threads")))]
/// The stages of a long test, told on stderr as each ends and, while one runs, every
/// [`Stages::EVERY`] with how far it got: a run that outlives its bound on a host with no debugger
/// names the stage it stopped in (seen with `--nocapture`). The last stage is told as the value
/// goes, a panic's unwinding among the ways it goes.
pub(crate) struct Stages {
    test: &'static str,
    /// The stage running and when it began.
    now: Arc<Mutex<(&'static str, Instant)>>,
    /// How far the stage running got, in its own count.
    progress: Arc<AtomicUsize>,
    /// Dropped to end the watch.
    stop: Option<std::sync::mpsc::Sender<()>>,
    watch: Option<JoinHandle<()>>,
}

#[cfg(any(feature = "listen", all(feature = "push", feature = "threads")))]
impl Stages {
    /// How often the stage running is told.
    const EVERY: Duration = Duration::from_secs(10);

    /// The stages of `test`, its first `first`.
    pub(crate) fn begin(test: &'static str, first: &'static str) -> Self {
        let now = Arc::new(Mutex::new((first, Instant::now())));
        let progress = Arc::new(AtomicUsize::new(0));
        let (stop, stopped) = channel::<()>();
        let (seen, count) = (Arc::clone(&now), Arc::clone(&progress));
        let watch = std::thread::spawn(move || {
            while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                stopped.recv_timeout(Self::EVERY)
            {
                let (stage, since) = *seen.lock().unwrap_or_else(|held| held.into_inner());
                eprintln!(
                    "{test}: in `{stage}` for {:?}, at {}",
                    since.elapsed(),
                    count.load(Ordering::SeqCst)
                );
            }
        });
        Self {
            test,
            now,
            progress,
            stop: Some(stop),
            watch: Some(watch),
        }
    }

    /// End the stage running and begin `stage`.
    pub(crate) fn enter(&self, stage: &'static str) {
        let mut now = self.now.lock().unwrap_or_else(|held| held.into_inner());
        self.told(*now);
        *now = (stage, Instant::now());
        self.progress.store(0, Ordering::SeqCst);
    }

    /// How far the stage running got. Its one reader is a test of the read task's thread
    /// (`routed_ping`).
    #[cfg(all(feature = "push", feature = "threads"))]
    pub(crate) fn at(&self, progress: usize) {
        self.progress.store(progress, Ordering::SeqCst);
    }

    fn told(&self, (stage, since): (&'static str, Instant)) {
        eprintln!(
            "{}: `{stage}` took {:?}, at {}",
            self.test,
            since.elapsed(),
            self.progress.load(Ordering::SeqCst)
        );
    }
}

#[cfg(any(feature = "listen", all(feature = "push", feature = "threads")))]
impl Drop for Stages {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(watch) = self.watch.take() {
            let _ = watch.join();
        }
        let now = *self.now.lock().unwrap_or_else(|held| held.into_inner());
        self.told(now);
    }
}

/// `plain_put::way_with` over the host's links, the filter opened by the subscriber the stand-in
/// declares once it saw the filter's Interest.
#[cfg(all(
    feature = "push",
    any(target_os = "linux", all(wz_send_lock, feature = "listen"))
))]
fn way_on_host(
    engine: &Engine,
    router: &Router,
    key: &str,
    params: wz_session_core::publish_options::PlainPutParams,
) -> (wz_capi_port::KeyHold, wz_capi_port::FilterId) {
    plain_put::way_with(engine, key, params, |filter| {
        until(engine, "the router to see the Interest", || {
            router.seen(|s| s.interests) > 0
        });
        router.send(Command::DeclareSubscriber(1, "demo/**"));
        until(engine, "the filter to open", || {
            !engine.write_filter_active(filter)
        });
    })
}

/// Sessions open at once past the rows the build states, on the heap storage policy: with the
/// build's `ENGINE_ROWS` rows held, eleven sessions open, each to a router of its own, and each is
/// reached through its handle; once each closes, its handle is not open and reaches nothing, as
/// zenoh-pico's upgrade of a closed session's weak handle answers none. A build on the fixed policy
/// holds its sessions to that count, which `tests/engine_rows.rs` reads, so it opens none here.
/// Turned red by a heap table that refuses an open past the count, or a close that leaves a handle
/// reaching its engine.
#[test]
fn sessions_open_past_the_builds_rows_on_the_heap_policy_and_closed_ones_are_reached_no_more() {
    if wz_session_core::bounded::ENFORCES_CAPACITY {
        return;
    }
    let held: Vec<crate::RowClaim> = (0..wz_session_core::caps::ENGINE_ROWS)
        .map(|_| crate::RowClaim::take().expect("the heap gives a row"))
        .collect();
    // A stand-in answers one session: each open dials a router of its own.
    let (routers, engines): (Vec<Router>, Vec<EngineHold<Engine>>) = (0..11)
        .map(|_| {
            let router = Router::start(CatchAll::None);
            let engine = open(&router);
            (router, engine)
        })
        .unzip();
    let handles: Vec<_> = engines.iter().map(EngineHold::downgrade).collect();
    assert!(
        handles
            .iter()
            .all(|handle| handle.is_open() && handle.upgrade().is_some()),
        "every open session is reached"
    );
    for engine in &engines {
        SessionDrive::close(&**engine);
    }
    assert!(
        handles
            .iter()
            .all(|handle| !handle.is_open() && handle.upgrade().is_none()),
        "a closed session's handle reaches nothing"
    );
    drop((engines, routers));
    drop(held);
}

/// The router stand-in's link lends its session two slots of the stand-in's whole batch where its
/// ring holds more than one record (`RING_RECORDS`). The CONTROL is links of the stand-in's kind as they come,
/// stated no slots, whose ring holds the frames their session needs (`SESSION_TX_SLOTS`), each as
/// long as their receive buffer, and none past them while those are out: a frame is lent as long
/// as it is asked for, so each is asked for the whole buffer. Not the engine's links: where
/// the open lends their tables, one bound outside an open has none and is refused.
#[test]
fn the_router_stand_ins_link_lends_its_session_a_slot_of_its_batch() {
    use wz_session_core::qos::Priority;
    use wz_session_core::tx_ring::RING_RECORDS;
    const FRAMES: usize = if RING_RECORDS < wz_session_core::link::SESSION_TX_SLOTS {
        RING_RECORDS
    } else {
        wz_session_core::link::SESSION_TX_SLOTS
    };
    let batch = params(WhatAmI::Router, ROUTER_ZID).batch_size;
    let sink = router_links(batch)
        .open_acceptor(0)
        .expect("bind the router's end")
        .into_sink();
    let lent = sink
        .tx_lend(usize::from(batch), Priority::DEFAULT)
        .expect("the stand-in's link lends its session a slot");
    let (grant, base, len) = (lent.grant, lent.base, lent.len);
    assert!(!base.is_null(), "the slot is memory");
    assert!(
        len >= grant.headroom + usize::from(batch),
        "a slot of {len} bytes holds a batch of {batch} after its headroom"
    );
    let second = sink.tx_lend(usize::from(batch), Priority::DEFAULT);
    assert_eq!(
        second.is_some(),
        RING_RECORDS > 1,
        "a second slot while the first is out, where a ring holds one"
    );
    sink.tx_slot_abort(grant.slot);
    if let Some(second) = second {
        sink.tx_slot_abort(second.grant.slot);
    }

    assert!(
        matches!(
            host_links(LOOPBACK, host::TcpDial::DEFAULT).open_acceptor(0),
            Err(wz_session_core::transport_refusal::LinkOpenError::Exhausted)
        ),
        "an engine's link bound outside an open has no tables and is refused"
    );
    let plain = RouterLinks::new(LOOPBACK, host::TcpDial::DEFAULT)
        .open_acceptor(0)
        .expect("bind a plain end")
        .into_sink();
    let frame = plain.link_rx_capacity();
    let held = [(); FRAMES].map(|()| {
        plain
            .tx_lend(frame, Priority::DEFAULT)
            .expect("CONTROL: a link given no storage lends its session's frames")
    });
    for lent in &held {
        assert_eq!(
            lent.len, frame,
            "CONTROL: each as long as its receive buffer"
        );
    }
    assert!(
        plain.tx_lend(1, Priority::DEFAULT).is_none(),
        "CONTROL: and none past them while they are out"
    );
    for lent in held {
        plain.tx_slot_abort(lent.grant.slot);
    }
}

/// A session whose config advertises a batch shorter than the router's InitAck opens to the router
/// and publishes what the router receives: its links' buffers hold the handshake's room whatever
/// the batch, and what it sends after the handshake is framed by the batch the two negotiate. The
/// router's InitAck carries the cookie it issues, longer than the batch with the message's head;
/// the CONTROL holds the batch under the room. Turned red by link buffers of the advertised batch
/// alone, which do not read the InitAck whole, so the open fails.
#[test]
#[cfg(feature = "push")]
fn a_session_whose_batch_is_shorter_than_the_handshake_opens_and_publishes() {
    const BATCH: u16 = 32;
    let router = Router::start(CatchAll::Held);
    let engine = open_with(config(&router).with(|config| CoopConfig {
        batch_size: BATCH,
        ..config
    }));
    assert!(
        engine.has_router_peer(),
        "the open read the router's InitAck"
    );
    assert!(
        usize::from(BATCH) < crate::arena::LINK_HANDSHAKE_BYTES,
        "CONTROL: the batch is shorter than the handshake's room"
    );
    engine
        .publish_on_wire_all(
            "demo/b",
            &WireKey::literal(),
            b"world",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a put the link carries");
    until(&engine, "the router to receive the put", || {
        router.seen(|s| {
            s.samples
                .iter()
                .any(|(k, v)| k == "demo/b" && v == b"world")
        })
    });
}

/// A key the program declares once more keeps its id, and its declaration is sent again only
/// under `redeclared-key-announce` `again`, zenoh-pico's own value: the router hears the key once
/// under `once`, upstream's, and twice under `again`, each before the subscriber declared after
/// the second hold. Turned red by a key held once more whose declaration is sent under `once`,
/// or not sent under `again` (`Replays::announce_again`).
#[test]
fn a_key_declared_once_more_is_sent_again_only_where_the_policy_says() {
    use wz_session_core::policy::RedeclaredKeyAnnounce;
    for (value, told) in [
        (RedeclaredKeyAnnounce::Once, &["keyexpr", "subscriber"][..]),
        (
            RedeclaredKeyAnnounce::Again,
            &["keyexpr", "keyexpr", "subscriber"][..],
        ),
    ] {
        let router = Router::start(CatchAll::None);
        let opening = config(&router);
        let mut policy = crate::engine::resolve_policy(&opening);
        policy
            .select_redeclared_key_announce(value)
            .expect("policy-selection keeps every value in the test build's domain");
        let engine = open_with_under(opening, policy);
        let before = router.seen(|s| s.declared_kinds.len());
        let first = engine
            .acquire_keyexpr("demo/again/key")
            .expect("room for a key expression declaration");
        let second = engine
            .acquire_keyexpr("demo/again/key")
            .expect("the key held once more");
        assert_eq!(
            crate::tests::held_mapping(&first),
            crate::tests::held_mapping(&second),
            "{value:?}: one key, one id"
        );
        let subscriber = engine
            .declare_entity_on_wire(
                "demo/again/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                ),
            )
            .expect("the session declares the subscriber")
            .id;
        until(&engine, "the router to hear the subscriber", || {
            router.seen(|s| s.declared_kinds[before..].contains(&"subscriber"))
        });
        assert_eq!(
            router.seen(|s| s.declared_kinds[before..].to_vec()),
            told,
            "{value:?}"
        );
        engine.undeclare_entity(subscriber);
        second.release(&*engine);
        first.release(&*engine);
    }
}

/// A session open to `router` whose `declared-key-announce` and `declared-key-retire` are
/// `announce` and `retire`, and whose `redeclared-key-announce` is upstream's `once`.
fn open_keyed(
    router: &Router,
    announce: wz_session_core::policy::DeclaredKeyAnnounce,
    retire: wz_session_core::policy::DeclaredKeyRetire,
) -> EngineHold<Engine> {
    let opening = config(router);
    let mut policy = crate::engine::resolve_policy(&opening);
    policy
        .select_declared_key_announce(announce)
        .expect("policy-selection keeps every value in the test build's domain");
    policy
        .select_declared_key_retire(retire)
        .expect("policy-selection keeps every value in the test build's domain");
    policy
        .select_redeclared_key_announce(wz_session_core::policy::RedeclaredKeyAnnounce::Once)
        .expect("policy-selection keeps every value in the test build's domain");
    open_with_under(opening, policy)
}

/// Declare a subscriber on the literal `key` and wait for the router to hear it: what was sent
/// before it has reached the router by then.
fn fence(engine: &EngineHold<Engine>, router: &Router, key: &'static str) {
    let before = router.seen(|s| s.subscribers.len());
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("the session declares the subscriber");
    until(engine, "the router to hear the fence", || {
        router.seen(|s| s.subscribers.len() > before)
    });
}

/// Under `declared-key-announce` `at-first-entity` a declared key is not sent until the first
/// entity named by it: a put on it goes with the key whole, and the subscriber declared on it is
/// told after the key it names. Upstream's `at-declare` sends the key as it is declared, and the
/// put names it. Turned red by a declaration sent whatever the policy (`declare_own_key`'s
/// `told`), a put that names a held-back declaration (the told filter of
/// `SessionTables::named_at`, which every link's put reads), or an entity told before its key
/// (`SessionTables::declare`).
#[test]
#[cfg(feature = "push")]
fn a_declared_key_goes_on_the_wire_with_its_first_entity_where_the_policy_says() {
    use wz_session_core::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire};
    for announce in [
        DeclaredKeyAnnounce::AtDeclare,
        DeclaredKeyAnnounce::AtFirstEntity,
        DeclaredKeyAnnounce::AtFirstMatch,
    ] {
        let router = Router::start(CatchAll::None);
        let engine = open_keyed(&router, announce, DeclaredKeyRetire::AtUndeclare);
        let before = router.seen(|s| s.declared_kinds.len());
        let hold = engine
            .acquire_keyexpr("demo/first")
            .expect("room for a key expression declaration");
        let id = crate::tests::held_mapping(&hold);
        let put = |payload: &'static [u8]| {
            let pushes = router.seen(|s| s.pushes);
            engine
                .publish_on_wire_all(
                    "demo/first",
                    &WireKey::aliased(id, None),
                    payload,
                    &PublishOptions::put().with_locality(Locality::Remote),
                )
                .expect("a put the link carries");
            until(&engine, "the router to receive the put", || {
                router.seen(|s| s.pushes > pushes)
            });
            router.seen(|s| s.push_keys.last().cloned().expect("a push"))
        };
        let (named, rest) = put(b"before");
        match announce {
            DeclaredKeyAnnounce::AtDeclare => {
                assert_eq!(named, id, "upstream: the put names the declaration");
                assert_eq!(router.seen(|s| s.keyexprs.clone()), [u64::from(id)]);
            }
            DeclaredKeyAnnounce::AtFirstEntity | DeclaredKeyAnnounce::AtFirstMatch => {
                assert_eq!(
                    (named, rest.as_deref()),
                    (0, Some("demo/first")),
                    "the key whole"
                );
                assert!(
                    router.seen(|s| s.keyexprs.is_empty()),
                    "nothing declared yet"
                );
            }
        }
        let subscriber = engine
            .declare_entity_on_wire(
                "demo/first",
                WireKey::aliased(id, None),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                ),
            )
            .expect("the session declares the subscriber")
            .id;
        until(&engine, "the router to hear the subscriber", || {
            router.seen(|s| s.declared_kinds[before..].contains(&"subscriber"))
        });
        assert_eq!(
            router.seen(|s| s.declared_kinds[before..].to_vec()),
            ["keyexpr", "subscriber"],
            "{announce:?}: the key once, before the entity named by it"
        );
        assert_eq!(
            router.seen(|s| s.keyexprs.clone()),
            [u64::from(id)],
            "{announce:?}"
        );
        let (named, _) = put(b"after");
        assert_eq!(named, id, "{announce:?}: a told declaration names the put");
        engine.undeclare_entity(subscriber);
        hold.release(&*engine);
        until(&engine, "the router to hear the key go", || {
            router.seen(|s| s.undeclared_keyexprs == [u64::from(id)])
        });
    }
}

/// A key no entity was named by under `at-first-entity` goes with nothing on the wire: neither
/// its declaration nor its retraction is sent. Turned red by a retraction sent for a declaration
/// no peer was told (`EngineState::retract_keyexpr`'s `told`).
#[test]
fn a_key_no_entity_was_named_by_leaves_nothing_on_the_wire() {
    use wz_session_core::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire};
    let router = Router::start(CatchAll::None);
    let engine = open_keyed(
        &router,
        DeclaredKeyAnnounce::AtFirstEntity,
        DeclaredKeyRetire::AtUndeclare,
    );
    let hold = engine
        .acquire_keyexpr("demo/unnamed")
        .expect("room for a key expression declaration");
    hold.release(&*engine);
    fence(&engine, &router, "demo/fence");
    assert_eq!(
        router.seen(|s| (s.keyexprs.clone(), s.undeclared_keyexprs.clone())),
        (Vec::new(), Vec::new())
    );
}

/// Under `declared-key-retire` `at-close` a told key's last release sends nothing, and the key
/// declared again holds the same id with nothing sent; upstream's `at-undeclare` retracts it and
/// declares it again under a new declaration. Turned red by a release that retracts a told key
/// under `at-close` (`release_keyexpr` in the tables), or a declaration that makes a new one
/// beside the retired one.
#[test]
fn a_released_key_stays_declared_until_the_close_where_the_policy_says() {
    use wz_session_core::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire};
    for retire in [DeclaredKeyRetire::AtUndeclare, DeclaredKeyRetire::AtClose] {
        let router = Router::start(CatchAll::None);
        let engine = open_keyed(&router, DeclaredKeyAnnounce::AtDeclare, retire);
        let hold = engine
            .acquire_keyexpr("demo/kept")
            .expect("room for a key expression declaration");
        let id = crate::tests::held_mapping(&hold);
        hold.release(&*engine);
        fence(&engine, &router, "demo/fence/1");
        let again = engine
            .acquire_keyexpr("demo/kept")
            .expect("room for a key expression declaration");
        fence(&engine, &router, "demo/fence/2");
        let (declared, undeclared) =
            router.seen(|s| (s.keyexprs.clone(), s.undeclared_keyexprs.clone()));
        match retire {
            DeclaredKeyRetire::AtUndeclare => {
                assert_eq!(undeclared, [u64::from(id)], "upstream retracts it");
                assert_eq!(declared.len(), 2, "and declares it again");
            }
            DeclaredKeyRetire::AtClose => {
                assert_eq!(
                    crate::tests::held_mapping(&again),
                    id,
                    "the same declaration"
                );
                assert_eq!(
                    (declared, undeclared),
                    (std::vec![u64::from(id)], Vec::new())
                );
            }
        }
        again.release(&*engine);
    }
}

/// What a session receives is read alike under every `declared-key-announce` value: a key the
/// router declares, then a push naming it, reaches the session's subscriber. Turned red by a
/// policy that reaches the peers' declarations of the session (read in `DeclareKeyexpr`).
#[test]
#[cfg(feature = "push")]
fn a_peers_declared_key_is_read_alike_under_every_announce_value() {
    use wz_session_core::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire};
    for announce in [
        DeclaredKeyAnnounce::AtDeclare,
        DeclaredKeyAnnounce::AtFirstEntity,
        DeclaredKeyAnnounce::AtFirstMatch,
    ] {
        let router = Router::start(CatchAll::None);
        let engine = open_keyed(&router, announce, DeclaredKeyRetire::AtUndeclare);
        let got = Arc::new(Mutex::new(Vec::<String>::new()));
        let into = got.clone();
        let before = router.seen(|s| s.subscribers.len());
        engine
            .declare_entity_on_wire(
                "demo/peer/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().push(sample.keyexpr.to_string());
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        until(&engine, "the router to hear the subscriber", || {
            router.seen(|s| s.subscribers.len() > before)
        });
        router.send(Command::DeclareKeyexpr(7, "demo/peer/k"));
        router.send(Command::PushAliasThenUndeclare(7, b"by id"));
        until(&engine, "the push naming the router's id", || {
            !got.lock().unwrap().is_empty()
        });
        assert_eq!(
            got.lock().unwrap()[0],
            "demo/peer/k",
            "{announce:?}: the router's id resolves to its key"
        );
    }
}

/// A get on a declared key under `at-first-entity` names the key whole while no entity told
/// it, and upstream's `at-declare` names the declaration. Turned red by a get that names a
/// held-back declaration (`sent_wire` in `Session::issue_order`).
#[cfg(feature = "query")]
#[test]
fn a_get_on_a_held_back_key_names_it_whole() {
    use wz_session_core::policy::{DeclaredKeyAnnounce, DeclaredKeyRetire};
    for announce in [
        DeclaredKeyAnnounce::AtDeclare,
        DeclaredKeyAnnounce::AtFirstEntity,
        DeclaredKeyAnnounce::AtFirstMatch,
    ] {
        let router = Router::start(CatchAll::None);
        let engine = open_keyed(&router, announce, DeclaredKeyRetire::AtUndeclare);
        let hold = engine
            .acquire_keyexpr("demo/asked")
            .expect("room for a key expression declaration");
        let id = crate::tests::held_mapping(&hold);
        let issued = engine.issue_get(
            &wz_capi_port::GetOrder::plain(
                "demo/asked",
                &WireKey::aliased(id, None),
                wz_capi_port::GetOf::Query(get::remote_get().ask()),
            ),
            None,
            wz_capi_port::ReplyCallback::shared(|_: &wz_session_core::reply_sink::ReplyRef<'_>| {}),
        );
        assert!(matches!(issued, Ok(1)), "one leg: the link's peer");
        until(&engine, "the router to receive the query", || {
            router.seen(|s| !s.request_wire.is_empty())
        });
        let (named, rest) = router.seen(|s| s.request_wire[0].clone());
        match announce {
            DeclaredKeyAnnounce::AtDeclare => assert_eq!(named, id),
            DeclaredKeyAnnounce::AtFirstEntity | DeclaredKeyAnnounce::AtFirstMatch => {
                assert_eq!((named, rest.as_deref()), (0, Some("demo/asked")));
            }
        }
        hold.release(&*engine);
    }
}

/// A session open under `config` whose links answer their peers' Interests (the
/// `interest-answer` policy on, which upstream leaves off, and nothing else selected).
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    debug_assertions,
    wz_place_waits
))]
fn open_answering(config: Stated) -> EngineHold<Engine> {
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_interest_answer(wz_session_core::policy::InterestAnswer::On)
        .expect("a build carrying interest-answer admits it on");
    Engine::open_stated_under(
        host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
        host::Clock,
        host::Entropy,
        config,
        policy,
    )
    .expect("the session opens")
}

/// A peer's Interest read while a send of the program's holds the face's send place.
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    debug_assertions,
    wz_place_waits
))]
mod interest_past_a_held_place {
    use super::*;

    /// A linked peer's Interest is answered under its face's send place, which a send of the
    /// program's holds while it writes its burst on the link after the session's lock: a read that
    /// comes to the Interest while another holder has the place takes it and waits for nothing, its
    /// answer kept owed from its start, and writes the answer once the place is let go of. The test's
    /// thread holds the dial role's place as such a send does, and a read on another thread reads on
    /// past the Interest. CONTROL: the `DeclareFinal` reaches the peer once the place is let go of.
    /// Turned red by a read that waits for the place (`DirectSink::answer_under_place` holding it
    /// rather than trying it), which never comes back while the place is held, or by an answer
    /// written under the session's lock alone, whose `DeclareFinal` reaches the peer while the place
    /// is held.
    #[test]
    fn a_peers_interest_met_while_its_faces_send_place_is_held_is_answered_once_let_go_of() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use wz_session_core::driver_loop::RecordKind;

        const INTEREST: u64 = 43;
        let router =
            Router::start_announcing(router_port(), ROUTER_ZID, WhatAmI::Client, CatchAll::None);
        let engine = open_answering(config(&router).with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        }));
        let engine: &Engine = &engine;
        let entries =
            || engine.takes.record_entries[RecordKind::Interest as usize].load(Ordering::SeqCst);
        let answered = || router.seen(|s| s.interest_finals.contains(&INTEREST));
        let entries_before = entries();
        let read_on = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let beside = || {
                router.send(Command::AskSubscribers(INTEREST, "demo/**"));
                let read_on = &read_on;
                scope.spawn(move || {
                    until(engine, "the read to take the Interest", || {
                        entries() > entries_before
                    });
                    // Reads that come back to the answer while the place is still held.
                    for _ in 0..3 {
                        let _ = SessionDrive::read(engine, false);
                    }
                    read_on.store(true, Ordering::SeqCst);
                });
                wz_host_test_support::stall::until(
                    "the read to go on past the place another send holds",
                    || read_on.load(Ordering::SeqCst),
                );
                assert!(
                    !answered(),
                    "no answer reaches the peer while the place is held"
                );
            };
            #[cfg(wz_dial_alone)]
            let held = engine.holding_the_dial_send_place(beside);
            #[cfg(not(wz_dial_alone))]
            let held = engine.holding_the_send_place_of(0, beside);
            held.expect("the dial role's face holds its link");
        });
        until(engine, "CONTROL: the answer to reach the peer", answered);
    }
}

/// A peer's CURRENT Interest for its subscriber declarations on `key`, and nothing later: one a
/// session keeps no row of once it is answered.
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
fn current_only(id: u64, key: &'static str) -> Command {
    Command::Ask(
        id,
        wz_session_core::session_actions::InterestAsk {
            kinds: wz_session_core::interest_build::InterestKinds::SUBSCRIBERS,
            current: true,
            future: false,
            aggregate: false,
        },
        key,
    )
}

/// A subscriber of `engine`'s on `key` and the count of the samples it was handed.
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
fn counted_subscriber(engine: &Engine, key: &'static str) -> Arc<AtomicUsize> {
    let received = Arc::new(AtomicUsize::new(0));
    let count = received.clone();
    engine
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the session declares the subscriber");
    received
}

/// How many subscriber declarations answered Interest `id` and how many Finals ended it.
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
fn answers_to(router: &Router, id: u64) -> (usize, usize) {
    router.seen(|s| {
        let count = |of: &[u64]| of.iter().filter(|asked| **asked == id).count();
        (count(&s.subscriber_answers), count(&s.interest_finals))
    })
}

/// Have the router ask a last Interest after all it sent and wait for its Final: what the session
/// read before it was answered by then, as a face answers what it reads in order once nothing
/// holds its place.
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
fn fenced(engine: &Engine, router: &Router) {
    const FENCE: u64 = 99;
    router.send(current_only(FENCE, "demo/**"));
    until(engine, "the fence's Final", || {
        answers_to(router, FENCE).1 == 1
    });
}

/// A session whose links answer their peers' Interests (`open_answering`), open with `value` as
/// its `repeated-current-interest`, a peer of `router`'s.
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
fn open_answering_under(
    router: &Router,
    value: wz_session_core::policy::RepeatedCurrentInterest,
) -> EngineHold<Engine> {
    let config = config(router).with(|config| CoopConfig {
        whatami: WhatAmI::Peer,
        ..config
    });
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_interest_answer(wz_session_core::policy::InterestAnswer::On)
        .expect("a build carrying interest-answer admits it on");
    // Both values are in the domain of a build whose policies a document selects, as a test's.
    policy
        .select_repeated_current_interest(value)
        .expect("a test build admits either value");
    Engine::open_stated_under(
        host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
        host::Clock,
        host::Entropy,
        config,
        policy,
    )
    .expect("the session opens")
}

/// Two CURRENT Interests of one id on one key that one frame of the peer carries are answered as
/// the session's `repeated-current-interest` says: each with its subscriber and its Final under
/// `answer-each`, as zenoh-pico and zenoh answer, and once under `answer-once`, the second asking
/// what the first, not begun, asks. CONTROL: the fence's Interest of another id in a later frame
/// is answered under either. Turned red by a link that answers the second under `answer-once`
/// (`InterestSide::owes_as` passed over, or `Session::step_link_answer` answering as it reads),
/// or that answers it once under `answer-each`.
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
#[test]
fn two_current_interests_of_one_id_in_a_frame_are_answered_as_the_sessions_policy_says() {
    use wz_session_core::policy::RepeatedCurrentInterest;
    const TWICE: u64 = 53;
    for value in [
        RepeatedCurrentInterest::AnswerEach,
        RepeatedCurrentInterest::AnswerOnce,
    ] {
        let router =
            Router::start_announcing(router_port(), ROUTER_ZID, WhatAmI::Client, CatchAll::None);
        let engine = open_answering_under(&router, value);
        let engine: &Engine = &engine;
        let _asked = counted_subscriber(engine, "demo/a/x");
        router.send(Command::AskInFrame(vec![
            (TWICE, "demo/**"),
            (TWICE, "demo/**"),
        ]));
        fenced(engine, &router);
        let answers = match value {
            RepeatedCurrentInterest::AnswerEach => (2, 2),
            RepeatedCurrentInterest::AnswerOnce => (1, 1),
        };
        assert_eq!(
            answers_to(&router, TWICE),
            answers,
            "{value:?}: the subscribers and the Finals of the answers"
        );
    }
}

/// Two CURRENT Interests of one id on two keys that one frame of the peer carries are each
/// answered under `answer-each`, and under `answer-once` the second alone, which takes the place
/// of the first, not begun: the first's key meets one of the session's two subscribers and the
/// second's both. Turned red by a link that answers as it reads under `answer-once` (the first
/// answered, then the second again, or the first alone where the second is taken as the same),
/// or by an end of the frame that writes nothing put off (`DirectSink::answer_put_off`).
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
#[test]
fn the_last_of_two_current_interests_of_one_id_on_two_keys_in_a_frame_is_answered_once() {
    use wz_session_core::policy::RepeatedCurrentInterest;
    const AGAIN: u64 = 54;
    for value in [
        RepeatedCurrentInterest::AnswerEach,
        RepeatedCurrentInterest::AnswerOnce,
    ] {
        let router =
            Router::start_announcing(router_port(), ROUTER_ZID, WhatAmI::Client, CatchAll::None);
        let engine = open_answering_under(&router, value);
        let engine: &Engine = &engine;
        let _a = counted_subscriber(engine, "demo/a/x");
        let _b = counted_subscriber(engine, "demo/b/y");
        router.send(Command::AskInFrame(vec![
            (AGAIN, "demo/a/**"),
            (AGAIN, "demo/**"),
        ]));
        fenced(engine, &router);
        let answers = match value {
            RepeatedCurrentInterest::AnswerEach => (3, 2),
            RepeatedCurrentInterest::AnswerOnce => (2, 1),
        };
        assert_eq!(
            answers_to(&router, AGAIN),
            answers,
            "{value:?}: the subscribers and the Finals of the answers"
        );
    }
}

/// The engine's halves of the answer to a peer's Interest are compiled where the session core's
/// are (`wz_interest_answer` and `wz_interest_future`, which `build.rs` reads from the core's own
/// statements), whichever crate of the graph turned the core's on: a face's FUTURE Interests are
/// kept wherever the core keeps their rows. A group's member is answered by the engine from its
/// tables whatever the core builds (`tests/group.rs`). A link answers only with this crate's
/// `interest-answer`, which turns the core's on, and the session's policy of that name on; where
/// the core answers without either the link drops the Interest unread, which the two tests of a
/// link's answer beside this one hold. Turned red by
/// `build.rs` relaying this crate's own features instead of the core's metadata: a group's build,
/// Layer C1's workspace graph (where `wz-tls-mbedtls` lists this crate with `listen` and other
/// members take the core with its defaults) would answer a link in the core and not drop it.
#[test]
fn the_engines_answer_is_compiled_where_the_session_core_answers() {
    assert_eq!(
        cfg!(wz_interest_answer),
        wz_session_core::pubsub::ANSWERS_INTERESTS,
        "the engine's half of the answer is compiled exactly where its session core's is"
    );
    // Every test build has the core's `declare-subscriber` and `peer-row-pools` (the crate's
    // dependency and dev-dependency lines), so the constant is the core's `interest-future` alone.
    assert_eq!(
        cfg!(wz_interest_future),
        wz_session_core::peer_tables::KEEPS_INTEREST_ROWS,
        "the engine keeps a FUTURE Interest exactly where its session core keeps its row"
    );
}

/// The open builds the session's node clock from its config's ask, over the session's zid as the
/// session's ABI reads it, and a config that asks for none leaves the engine a clock that stamps
/// nothing. Turned red by a clock built over a zid other than the session's (`engine_of`), or one
/// built for a config that asked for none.
#[cfg(feature = "node-clock")]
#[test]
fn the_open_builds_the_node_clock_its_config_asks_for_over_the_sessions_zid() {
    let router = Router::start(CatchAll::None);
    let asked = open_with(config(&router).asking(|asks| crate::OpenAsks {
        node_clock: Some(crate::NodeClockAsk {
            enabled: wz_node_time::node_clock::TimestampingEnabled::all(true),
            limits: wz_node_time::node_clock::NodeClockLimits::BUILD,
            max_delta_ms: None,
            drop_future_timestamp: false,
        }),
        ..asks
    }));
    let zid = wz_capi_port::SessionApi::zid(&*asked);
    let clock = asked.node_clock().view();
    assert!(clock.is_stamping(), "every role stamps under the ask");
    assert_eq!(clock.stamp_zid(), Some(&zid[..]), "over the session's zid");
    let first = clock.stamp().expect("a clock under `always` stamps").time;
    let second = clock.stamp().expect("and stamps again").time;
    assert!(first < second, "one clock: {first} then {second}");

    let other = Router::start(CatchAll::None);
    let unasked = open(&other);
    let none = unasked.node_clock().view();
    assert!(!none.is_stamping(), "CONTROL: a config that asks for none");
    assert_eq!(none.stamp_zid(), None);
    assert!(none.stamp().is_none());
}

/// The open builds the session's node clock with the drop its config's ask states: a received Put
/// whose timestamp is past the clock's bound is dropped under it, and handed on, stamped again,
/// under upstream's default (the CONTROL). Turned red by `write_node_clock` leaving the ask's drop
/// out of the clock it builds.
#[cfg(all(feature = "timestamping", feature = "stamp-received"))]
#[test]
fn the_open_builds_the_node_clock_with_the_future_timestamp_drop_its_config_asks_for() {
    let received = |drop_future_timestamp| {
        let router = Router::start(CatchAll::None);
        let engine = open_with(config(&router).asking(|asks| crate::OpenAsks {
            node_clock: Some(crate::NodeClockAsk {
                enabled: wz_node_time::node_clock::TimestampingEnabled::all(true),
                limits: wz_node_time::node_clock::NodeClockLimits::BUILD,
                max_delta_ms: None,
                drop_future_timestamp,
            }),
            ..asks
        }));
        let future = wz_node_time::timestamp_source::wall_clock_ntp64() + (10u64 << 32);
        let far = wz_session_core::sample::TimestampHint::new(future, &[0x0B]).expect("a short id");
        engine.node_clock().view().treat_received(true, Some(far))
    };
    assert!(
        received(false).is_some(),
        "CONTROL: a Put past the bound is handed on"
    );
    assert!(received(true).is_none(), "and dropped under the drop");
}

/// An open whose node clock's configured bound the build does not allow opens nothing and says
/// why, as the tokio engine refuses its open; the build's own bound opens the session with the
/// clock held to it. Turned red by an open that goes on without the clock it was asked for.
#[cfg(feature = "node-clock")]
#[test]
fn an_open_whose_clock_bound_is_refused_opens_nothing() {
    use crate::OpenError;
    use wz_node_time::node_clock::{MaxDeltaRefused, NodeClockLimits, TimestampingEnabled};
    use wz_session_core::limits::RuntimeLimits;
    const LIMITS: RuntimeLimits = RuntimeLimits::BUILD;
    let ask = |max_delta_ms| {
        Some(crate::NodeClockAsk {
            enabled: TimestampingEnabled::all(true),
            limits: NodeClockLimits::of(&LIMITS),
            max_delta_ms: Some(max_delta_ms),
            drop_future_timestamp: false,
        })
    };
    let build_ms = LIMITS.clock_max_forward_step_ms();
    let router = Router::start(CatchAll::None);
    let held = open_with(config(&router).asking(|asks| crate::OpenAsks {
        node_clock: ask(build_ms),
        ..asks
    }));
    let clock = held.node_clock().view();
    assert!(clock.is_stamping(), "CONTROL: the build's own bound");
    let bound = clock.max_delta_word().expect("the clock is built");
    let build_bound =
        wz_session_core::ntp64::Ntp64::from_duration(Duration::from_millis(build_ms as u64));
    assert_eq!(bound, build_bound.as_word(), "the clock is held to it");

    // A build of the default alone refuses the next value; every build refuses a word past the
    // domain's 32-bit ceiling, which a target of 32-bit words has none to state.
    let refusable = [build_ms + 1, usize::MAX].into_iter().find_map(|ms| {
        let mut probe = LIMITS;
        probe
            .select_clock_max_forward_step_ms(ms)
            .err()
            .map(|why| (ms, why))
    });
    let Some((refused_ms, outside)) = refusable else {
        assert_eq!(usize::BITS, 32, "a value the build's domain refuses");
        return;
    };
    let other = Router::start(CatchAll::None);
    let refused = Engine::open_stated(
        host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
        host::Clock,
        host::Entropy,
        config(&other).asking(|asks| crate::OpenAsks {
            node_clock: ask(refused_ms),
            ..asks
        }),
    )
    .err();
    assert_eq!(
        refused,
        Some(OpenError::ClockRefused(MaxDeltaRefused::Configured(
            outside
        )))
    );
}

/// Each operation lets the session go as it ends, its lock let go in the drop of its hold: the same
/// operation on another thread right after takes the session at once. Turned red by a hold whose
/// drop leaves the lock held, where the other thread waits for good and the test says what for.
///
/// The other thread is joined before the session is let go of: a thread that outlived the test's
/// own hold would close the session itself, beside whichever test runs by then.
#[test]
fn an_operation_lets_the_session_go_for_the_next_one_on_another_thread() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let _ = engine.declarations_synced();
    let other = engine.clone();
    let asker = std::thread::spawn(move || {
        let _ = other.declarations_synced();
    });
    // Waited for before the join, which would say nothing of a lock left held.
    wz_host_test_support::stall::until("the hold before to let the session go", || {
        asker.is_finished()
    });
    asker.join().expect("the other thread ends");
    let _ = engine.declarations_synced();
}

/// The session's step ends a best-effort chain of its one reassembly Router once the chain is
/// past its deadline (a reliable one has none: `ReassemblyConfig::untimed_reliable`), though no
/// link's receive sweeps it, and not before: a step at once leaves a chain staged now on the
/// Router's epoch open, as one measured on another epoch would not be. The CONTROL is the chain,
/// open when it is begun. Where chains grow (`grow-with-peers`) no chain has a deadline
/// (`a_growing_sessions_step_leaves_a_best_effort_chain_open`).
#[cfg(all(feature = "reassembly-router", not(feature = "grow-with-peers")))]
#[test]
fn the_sessions_step_ends_a_chain_past_its_deadline() {
    use wz_session_core::extfragment::FragmentMarkers;
    use wz_session_core::qos::Priority;
    use wz_session_core::reassembly_dispatch::{Fragment, IngestOutcome};

    let router = Router::start(CatchAll::None);
    let config = config(&router);
    let policy = in_routers(crate::engine::resolve_policy(&config));
    let engine = open_with_under(config, policy);
    let begun = engine.with_chain_router(|reassembly, now_ms| {
        reassembly.ingest(
            Fragment {
                peer_key: &[0x5a; 16],
                reliable: false,
                sn: 1,
                more: 1,
                payload: b"part",
                priority: Priority::DEFAULT,
                markers: FragmentMarkers::NONE,
            },
            wz_session_core::sn::mask_from_res(0x02),
            now_ms,
            |_| {},
        )
    });
    assert_eq!(begun, IngestOutcome::Begun);
    let open_chains = || engine.with_chain_router(|reassembly, _| reassembly.active_chains());
    assert_eq!(open_chains(), 1, "CONTROL: the chain is open");
    let _ = SessionDrive::read(&*engine, false);
    assert_eq!(
        open_chains(),
        1,
        "a step before the deadline leaves the chain open"
    );
    until(&engine, "the step to end the chain", || open_chains() == 0);
}

/// Where chains grow to the session's bound (`grow-with-peers`) the session's Router gives a
/// best-effort chain no deadline, as upstream's defragmentation buffer keeps a chain until its
/// next fragment, a gap in its sequence or the link's end ends it
/// (`io/zenoh-transport/src/common/defragmentation.rs` @ `if sn != self.sn.get() {`): the Router
/// is never due and the session's step leaves the chain open. The CONTROL is the chain, open when
/// it is begun. Turned red by a growing session's Router that times its chains out, which would
/// end a message of mebibytes for the time its fragments take to cross.
#[cfg(all(feature = "reassembly-router", feature = "grow-with-peers"))]
#[test]
fn a_growing_sessions_step_leaves_a_best_effort_chain_open() {
    use wz_session_core::extfragment::FragmentMarkers;
    use wz_session_core::qos::Priority;
    use wz_session_core::reassembly_dispatch::{Fragment, IngestOutcome};

    let router = Router::start(CatchAll::None);
    let config = config(&router);
    let policy = in_routers(crate::engine::resolve_policy(&config));
    let engine = open_with_under(config, policy);
    let begun = engine.with_chain_router(|reassembly, now_ms| {
        reassembly.ingest(
            Fragment {
                peer_key: &[0x5a; 16],
                reliable: false,
                sn: 1,
                more: 1,
                payload: b"part",
                priority: Priority::DEFAULT,
                markers: FragmentMarkers::NONE,
            },
            wz_session_core::sn::mask_from_res(0x02),
            now_ms,
            |_| {},
        )
    });
    assert_eq!(begun, IngestOutcome::Begun);
    let open_chains = || engine.with_chain_router(|reassembly, _| reassembly.active_chains());
    assert_eq!(open_chains(), 1, "CONTROL: the chain is open");
    assert_eq!(
        engine.with_chain_router(|reassembly, _| reassembly.due_ms()),
        u64::MAX,
        "the best-effort chain has no deadline"
    );
    let _ = SessionDrive::read(&*engine, false);
    assert_eq!(open_chains(), 1, "the step leaves the chain open");
}

/// The word of a write filter let go of is cleared by the let-go of the hold that let it go, the
/// session's last filter with it, and a let-go that finds no filter and no word keeps what the
/// verdicts stand at as one that writes them does. Turned red by a let-go that leaves the
/// verdicts because no filter stands while a gone one's word is still published
/// (`Declarations::write_verdicts_at`), or that leaves what they stand at as it was.
#[test]
#[cfg(feature = "push")]
fn the_last_write_filters_word_goes_with_it() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let declare = || {
        engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                "demo/o",
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id
    };
    let filter = declare();
    let _ = engine.write_filter_holds_back(filter);
    let (word, stands) = engine.verdict_published(filter);
    assert!(
        word.is_some(),
        "CONTROL: a filter asked for its word has it"
    );
    assert!(stands, "the verdicts stand at the session's inputs");
    engine.undeclare_write_filter(filter);
    assert_eq!(
        engine.verdict_published(filter),
        (None, true),
        "the word goes with the last filter"
    );
    engine
        .declare_entity_on_wire(
            "demo/o",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("declared");
    assert_eq!(
        engine.verdict_published(filter),
        (None, true),
        "a let-go with no filter keeps what the verdicts stand at"
    );
    let again = declare();
    let _ = engine.write_filter_holds_back(again);
    assert!(
        engine.verdict_published(again).0.is_some(),
        "a filter declared after has its word"
    );
}

/// A Push and, after it in the same batch, the retraction of the router's subscriber that opened a
/// write filter. The read hands each record out where it lies, a read task's among them, and
/// applies the retraction after the Push's callback returned, so the callback sees the filter
/// still open, as zenoh-pico calls each callback while it reads the batch
/// (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `_z_handle_network_message`). Turned red
/// by a read that applies a record before the callbacks of the one before it returned.
#[test]
#[cfg(feature = "push")]
fn a_retraction_after_a_push_in_one_batch_is_applied_after_the_pushs_callback() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let ask = Some(InterestAsk {
        mapping_id: 0,
        suffix: Some("demo/o"),
        aggregate: false,
    });
    let filter = engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            "demo/o",
            &WireKey::literal(),
            ask,
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    until(&engine, "the router to see the Interest", || {
        router.seen(|s| s.interests) >= 1
    });
    router.send(Command::DeclareSubscriber(1, "demo/**"));
    until(&engine, "the filter to open", || {
        !engine.write_filter_active(filter)
    });
    let seen: Arc<Mutex<Vec<bool>>> = Arc::default();
    let session = EngineHold::downgrade(&engine);
    let declares_before = router.seen(|s| s.declares);
    engine
        .declare_entity_on_wire(
            "demo/o",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                let seen = seen.clone();
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    if let Some(engine) = session.upgrade() {
                        seen.lock()
                            .unwrap()
                            .push(engine.write_filter_active(filter));
                    }
                })
            }),
        )
        .expect("declared");
    until(&engine, "the router to see the subscriber", || {
        router.seen(|s| s.declares) > declares_before
    });
    router.send(Command::PushThenUndeclareSubscriber(1, "demo/o", b"v"));
    until(&engine, "the push and the retraction after it", || {
        !seen.lock().unwrap().is_empty() && engine.write_filter_active(filter)
    });
    assert_eq!(
        *seen.lock().unwrap(),
        [false],
        "the callback saw the filter still open"
    );
}

/// The samples of one batch are handed in the read that hands the first of them, in a build of one
/// thread as in one of threads: the read hands each record out as it reads it, and steps on while
/// the link still holds the rest of the batch it read. Turned red by a read that ends after the
/// first record while the link holds the rest.
#[test]
#[cfg(feature = "push")]
fn the_samples_of_one_batch_are_handed_in_the_read_that_hands_the_first() {
    const SAMPLES: u8 = 3;
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let got = Arc::new(Mutex::new(Vec::new()));
    let into = got.clone();
    let declares_before = router.seen(|s| s.declares);
    engine
        .declare_entity_on_wire(
            "demo/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().push(sample.payload.to_vec());
                }),
            ),
        )
        .expect("the session declares the subscriber");
    until(&engine, "the router to see the subscriber", || {
        router.seen(|s| s.declares) > declares_before
    });
    router.send(Command::PushBatch("demo/batch", SAMPLES));
    until(&engine, "the batch", || !got.lock().unwrap().is_empty());
    let sent: Vec<Vec<u8>> = (0..SAMPLES).map(|index| vec![index]).collect();
    assert_eq!(
        *got.lock().unwrap(),
        sent,
        "the whole batch, in order, by the read that handed its first sample"
    );
}

/// A peer's sample that reaches three subscribers is handed to each of them once, in the same order
/// for every sample, each sample after the one before it, with the session's lock let go: one
/// callback steps the session and publishes from inside itself, and the router receives what it
/// published. Turned red by a delivery made under the session's lock (the step and the put from
/// inside the call would wait on it for good), a row handed a sample twice or not at all, or the
/// rows of one sample handed in another order than those of the next.
#[test]
#[cfg(feature = "push")]
fn a_sample_for_three_subscribers_is_handed_to_each_in_order_with_the_session_free() {
    let router = Router::start(CatchAll::Held);
    let engine = open(&router);
    // What each subscriber was handed: its tag and the payload.
    type Handed = Arc<Mutex<Vec<(u8, Vec<u8>)>>>;
    let handed: Handed = Arc::default();
    let published: Arc<Mutex<Vec<bool>>> = Arc::default();
    let session = EngineHold::downgrade(&engine);
    let declares_before = router.seen(|s| s.declares);
    for tag in 1..=3u8 {
        let handed = handed.clone();
        let published = published.clone();
        engine
            .declare_entity_on_wire(
                "demo/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        handed.lock().unwrap().push((tag, sample.payload.to_vec()));
                        if tag != 2 {
                            return;
                        }
                        // From inside the call: a step and a put, each of which takes the session's
                        // lock.
                        if let Some(engine) = session.upgrade() {
                            let _ = SessionDrive::read(&*engine, false);
                            let put = engine.publish_on_wire_all(
                                "echo/two",
                                &WireKey::literal(),
                                sample.payload,
                                &PublishOptions::put().with_locality(Locality::Remote),
                            );
                            published.lock().unwrap().push(put.is_ok());
                        }
                    }),
                ),
            )
            .expect("the session declares the subscriber");
    }
    until(&engine, "the router to see the subscribers", || {
        router.seen(|s| s.declares) > declares_before
    });
    router.send(Command::Push("demo/a", b"one"));
    router.send(Command::Push("demo/a", b"two"));
    until(&engine, "both samples, to every subscriber", || {
        handed.lock().unwrap().len() >= 6
    });
    let handed = handed.lock().unwrap().clone();
    assert_eq!(
        handed.len(),
        6,
        "each sample handed to each subscriber once"
    );
    let (one, two) = handed.split_at(3);
    assert!(
        one.iter().all(|(_, payload)| payload == b"one")
            && two.iter().all(|(_, payload)| payload == b"two"),
        "each sample handed to every subscriber before the next: {handed:?}"
    );
    let order = |of: &[(u8, Vec<u8>)]| of.iter().map(|(tag, _)| *tag).collect::<Vec<u8>>();
    let mut tags = order(one);
    assert_eq!(order(two), tags, "the same order for each sample");
    tags.sort_unstable();
    assert_eq!(tags, [1, 2, 3], "each subscriber once a sample");
    assert_eq!(
        *published.lock().unwrap(),
        [true, true],
        "the put from inside the call was taken"
    );
    until(
        &engine,
        "the router to receive the puts made in the calls",
        || {
            router.seen(|s| {
                s.samples
                    .iter()
                    .filter(|(key, _)| key == "echo/two")
                    .count()
                    == 2
            })
        },
    );
}

/// Under the pico profile a droppable publish that finds the session held by a read step waits for
/// the step, blocked, and is sent once the step lets go: the holder holds no send, so the publish
/// is no congestion drop, and it does not spin on the session while it waits. Its one wait before a
/// drop is longer than the step: one that is not is dropped at its end
/// (`place_turn::searches`). The CONTROL is the time it took: no less than the step held the session.
// Two threads on one session at once, which a build of one thread does not have.
#[cfg(all(feature = "push", feature = "threads"))]
#[test]
fn a_droppable_publish_behind_a_read_step_waits_without_spinning_and_is_sent() {
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::session_init_params::HeldDrop;
    let router = Router::start(CatchAll::Held);
    assert_eq!(
        config(&router).tx_queue.held_drop,
        HeldDrop::DropAtOnce,
        "the pico profile"
    );
    let mut stated = config(&router);
    stated.tx_queue.wait_before_drop_us = 10_000_000;
    let engine = open_with(stated);
    let spins = engine.takes.spins.load(Ordering::SeqCst);
    let (holds, held) = channel();
    let step = {
        let engine = engine.clone();
        std::thread::spawn(move || {
            engine.holding_as_a_step(|| {
                holds.send(()).expect("the test waits for the hold");
                std::thread::sleep(Duration::from_millis(200));
            });
        })
    };
    held.recv().expect("the step holds the session");
    let started = Instant::now();
    let sent = engine.publish_on_wire_all(
        "demo/behind",
        &WireKey::literal(),
        b"behind",
        &PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(CongestionControl::Drop),
    );
    let took = started.elapsed();
    step.join().expect("the step");
    assert!(sent.is_ok(), "the publish was sent: {sent:?}");
    assert_eq!(
        engine.takes.spins.load(Ordering::SeqCst),
        spins,
        "no turn spun on the held session"
    );
    assert!(
        took >= Duration::from_millis(150),
        "CONTROL: it waited for the step, {took:?}"
    );
    until(&engine, "the router to receive the put", || {
        router.seen(|s| s.samples.iter().any(|(k, _)| k == "demo/behind"))
    });
}

/// Under the pico profile a droppable publish that finds the session held by a read working out
/// its wait tries the session again, spinning, rather than blocking on its lock, and is sent once
/// the read lets go: the read holds no send and lets go within its take. The CONTROL is the read
/// step's hold above, which the same publish waits for blocked, with no spin.
// Two threads on one session at once, which a build of one thread does not have. A publish under
// the session's send lock tries that lock alone, which no read holds, and takes the session as any
// send does; one that waits for its turn on the session spins on none of its holders.
#[cfg(all(
    feature = "push",
    feature = "threads",
    not(any(wz_send_lock, wz_session_turns))
))]
#[test]
fn a_droppable_publish_behind_a_read_working_out_its_wait_spins_and_is_sent() {
    use wz_session_core::qos::CongestionControl;
    let router = Router::start(CatchAll::Held);
    let engine = open(&router);
    let spins = engine.takes.spins.load(Ordering::SeqCst);
    let (holds, held) = channel();
    let wait = {
        let engine = engine.clone();
        std::thread::spawn(move || {
            engine.holding_as_a_read_wait(|| {
                holds.send(()).expect("the test waits for the hold");
                std::thread::sleep(Duration::from_millis(100));
            });
        })
    };
    held.recv().expect("the read holds the session");
    let sent = engine.publish_on_wire_all(
        "demo/behind-wait",
        &WireKey::literal(),
        b"behind",
        &PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(CongestionControl::Drop),
    );
    wait.join().expect("the read");
    assert!(sent.is_ok(), "the publish was sent: {sent:?}");
    assert!(
        engine.takes.spins.load(Ordering::SeqCst) > spins,
        "it tried the held session again rather than wait on its lock"
    );
    until(&engine, "the router to receive the put", || {
        router.seen(|s| s.samples.iter().any(|(k, _)| k == "demo/behind-wait"))
    });
}

/// A write filter asks the router who subscribes, and once the router ended its answer suppresses
/// until a subscriber is declared, then lets a put through; a session that is closed answers every
/// step as closed. The router holds no subscriber of its own until the test declares one, so what
/// opens the filter is that declaration alone.
#[test]
#[cfg(feature = "push")]
fn a_write_filter_suppresses_until_a_subscriber_is_declared() {
    let sim = sim::Sim::new(0x5eed_0f17);
    let router = sim.stream_stand_in();
    let engine = sim.open_ip(sim.stream_config());
    let filter = engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            "demo/x",
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some("demo/x"),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    // The router ended its answer: it holds no subscriber.
    sim.rest(&engine);
    let params = PublishOptions::put()
        .plain_put_params()
        .expect("a plain put");
    assert_eq!(
        engine.put_plain_filtered(filter, b"v", &params),
        FilteredPut::Suppressed,
        "no subscriber yet: the put is held back"
    );
    for _ in 0..20 {
        let _ = SessionDrive::read(&*engine, false);
    }
    assert_eq!(
        router.seen(|s| s.pushes),
        0,
        "CONTROL: a held-back put never reaches the wire"
    );

    router.send(Command::DeclareSubscriber(1, "demo/**"));
    sim.reads_until(&engine, "the filter to open", || {
        !engine.write_filter_active(filter)
    });
    assert_eq!(
        engine.put_plain_filtered(filter, b"v", &params),
        FilteredPut::Sent(Ok(0)),
    );
    sim.reads_until(&engine, "the router to receive the put", || {
        router.seen(|s| s.pushes) == 1
    });

    SessionDrive::close(&*engine);
    assert!(SessionDrive::is_closed(&*engine));
    assert!(SessionDrive::read(&*engine, false).is_err());
}

/// The one entry a declared entity's write goes through (`publish_filtered`) holds a write back
/// while its filter says nothing matches, and once a subscriber opens the filter sends one with
/// options the general way and one with none the plain way its row keeps. One with none where the
/// row keeps no plain way is answered `NotPlain` with nothing sent, and its door sends it with
/// options. Turned red by a bare write the engine sends another way than its row's.
#[test]
#[cfg(feature = "push")]
fn a_filtered_publish_is_held_back_then_sent() {
    let sim = sim::Sim::new(0x5eed_0f17);
    let router = sim.stream_stand_in();
    let engine = sim.open_ip(sim.stream_config());
    let filter = engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            "demo/x",
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some("demo/x"),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    // The router ended its answer: it holds no subscriber.
    sim.rest(&engine);
    let opts = PublishOptions::put();
    assert_eq!(
        engine.publish_filtered(filter, b"v", wz_capi_port::FilteredWrite::Options(&opts)),
        FilteredPut::Suppressed,
        "no subscriber yet: the put is held back"
    );
    assert_eq!(
        engine.put_bare(filter, b"v"),
        FilteredPut::Suppressed,
        "a bare put is held back the same"
    );
    for _ in 0..20 {
        let _ = SessionDrive::read(&*engine, false);
    }
    assert_eq!(
        router.seen(|s| s.pushes),
        0,
        "CONTROL: a held-back put never reaches the wire"
    );

    router.send(Command::DeclareSubscriber(1, "demo/**"));
    sim.reads_until(&engine, "the filter to open", || {
        !engine.write_filter_active(filter)
    });
    assert!(matches!(
        engine.publish_filtered(filter, b"v", wz_capi_port::FilteredWrite::Options(&opts)),
        FilteredPut::Sent(Ok(_))
    ));
    sim.reads_until(&engine, "the router to receive the put", || {
        router.seen(|s| s.pushes) == 1
    });
    assert_eq!(
        engine.put_bare(filter, b"v"),
        FilteredPut::NotPlain,
        "a row that keeps no plain way"
    );
    assert!(
        matches!(
            put_by_door(&*engine, filter, b"v", &opts),
            (FilteredPut::Sent(Ok(_)), true)
        ),
        "its door sends it with options, once"
    );
    sim.reads_until(&engine, "the router to receive the general put", || {
        router.seen(|s| s.pushes) == 2
    });
    let params = opts.plain_put_params().expect("a plain put");
    engine.keep_write_filter_plain(
        filter,
        Some((
            wz_session_core::publish_options::QosLevels::of_plain(&params),
            wz_session_core::session_tables::KeyexprRef::by_id(0),
        )),
    );
    assert!(matches!(
        engine.put_bare(filter, b"v"),
        FilteredPut::Sent(Ok(_))
    ));
    sim.reads_until(&engine, "the router to receive the plain put", || {
        router.seen(|s| s.pushes) == 3
    });
    SessionDrive::close(&*engine);
}

/// A matching listener records each verdict it is told.
fn heard() -> (wz_capi_port::MatchingSink, Arc<Mutex<Vec<bool>>>) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let into = log.clone();
    (
        wz_capi_port::MatchingSink::shared(move |matching| into.lock().unwrap().push(matching)),
        log,
    )
}

/// A matching listener declared from a write filter counts what the filter was declared to count,
/// on its key: it matches once a peer declares a subscriber on that key and not on another, and one
/// from an id that names no filter is refused as of a closed session, its sink let go. The CONTROL
/// is the filter itself, which opens on the same declaration.
#[test]
fn a_listener_from_a_filter_counts_what_the_filter_counts() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let filter = engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            "demo/f",
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some("demo/f"),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    let (sink, told) = heard();
    engine
        .declare_filter_matching_listener(filter, sink)
        .expect("the filter is declared");
    until(&engine, "the router to see the Interest", || {
        router.seen(|s| s.interests) >= 1
    });
    router.send(Command::DeclareSubscriber(1, "demo/other"));
    router.send(Command::DeclareSubscriber(2, "demo/f"));
    until(&engine, "the listener to match", || {
        *told.lock().unwrap() == [true]
    });
    assert!(
        !engine.write_filter_active(filter),
        "CONTROL: the filter opened on the same subscriber"
    );
    let (sink, refused) = heard();
    assert_eq!(
        engine.declare_filter_matching_listener(0, sink),
        Err(wz_capi_port::Refusal::Closed)
    );
    assert_eq!(
        Arc::strong_count(&refused),
        1,
        "the refused sink is not kept: the log is held by nothing else"
    );
}

/// A listener declared on a filter that matches already is told so as it is declared, with
/// nothing else happening after it, as zenoh-pico calls a callback added to a filter whose state
/// matches (`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_ctx_add_callback`): no
/// filter's status changes at that declaration, so the verdict it is owed is its row's alone, and the
/// declaration makes the call before it returns. The CONTROL is the first listener, told once as the
/// filter opened. Turned red by a declaration that hands out only what a change of a filter's status
/// left owed, or that leaves the call to a read.
#[test]
fn a_listener_declared_on_a_matching_filter_is_told_as_it_is_declared() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let filter = engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            "demo/f",
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some("demo/f"),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    let (sink, first) = heard();
    engine
        .declare_filter_matching_listener(filter, sink)
        .expect("the filter is declared");
    until(&engine, "the router to see the Interest", || {
        router.seen(|s| s.interests) >= 1
    });
    router.send(Command::DeclareSubscriber(1, "demo/f"));
    until(&engine, "CONTROL: the first listener to match", || {
        *first.lock().unwrap() == [true]
    });
    let (sink, second) = heard();
    engine
        .declare_filter_matching_listener(filter, sink)
        .expect("the filter is declared");
    assert_eq!(
        *second.lock().unwrap(),
        [true],
        "told once that it matches, by the declaration itself"
    );
    assert_eq!(
        *first.lock().unwrap(),
        [true],
        "the first is not told again"
    );
}

/// A listener's verdict is called by the read whose bookkeeping read the peer's declaration that
/// moved it, once that read let the session's lock go: the verdict finds the session free. The
/// CONTROL is the verdict itself, `true`. Turned red by a verdict called under the session's lock,
/// or left to a hand-out after the read, which no form has: it is never called.
#[test]
fn a_matching_verdict_is_called_by_its_reader_with_no_lock() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let filter = engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            "demo/v",
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some("demo/v"),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    // What each call saw from inside it: the verdict, and whether the session was free.
    let seen: Arc<Mutex<Vec<(bool, bool)>>> = Arc::default();
    let sink = {
        let seen = seen.clone();
        let session = EngineHold::downgrade(&engine);
        wz_capi_port::MatchingSink::shared(move |matching| {
            if let Some(engine) = session.upgrade() {
                seen.lock()
                    .unwrap()
                    .push((matching, engine.session_is_free()));
            }
        })
    };
    engine
        .declare_filter_matching_listener(filter, sink)
        .expect("the filter is declared");
    until(&engine, "the router to see the Interest", || {
        router.seen(|s| s.interests) >= 1
    });
    router.send(Command::DeclareSubscriber(1, "demo/v"));
    until(&engine, "the listener to be told", || {
        !seen.lock().unwrap().is_empty()
    });
    // One declared where the filter matches already is called by its declaration, as free.
    let first = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let first = first.clone();
        let session = EngineHold::downgrade(&engine);
        wz_capi_port::MatchingSink::shared(move |matching| {
            if let Some(engine) = session.upgrade() {
                first
                    .lock()
                    .unwrap()
                    .push((matching, engine.session_is_free()));
            }
        })
    };
    engine
        .declare_filter_matching_listener(filter, sink)
        .expect("the filter is declared");
    assert_eq!(*first.lock().unwrap(), [(true, true)]);
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1, "one call: {seen:?}");
    let (matching, free) = seen[0];
    assert!(matching, "CONTROL: told it matches");
    assert!(
        free,
        "the verdict is called with the session's lock let go of"
    );
}

/// A build without a querier or a queryable holds no table of the queryables a peer declares, so a
/// matching listener and a write filter on that plane are refused (a listener with
/// `Refusal::NotBuilt`, a filter with none) and the listener's sink goes with the refusal. The CONTROL is a listener on the
/// subscribers' plane, which every build that keeps listeners on a key holds.
#[cfg(all(
    not(any(feature = "query", feature = "queryable")),
    feature = "key-matching-listener"
))]
#[test]
fn a_build_without_the_queryables_plane_refuses_their_listener_and_filter() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let plane = FilterPlane::Queryables {
        complete_required: false,
    };
    let (sink, told) = heard();
    assert_eq!(
        engine.declare_matching_listener(plane, "demo/q", sink, false),
        Err(wz_capi_port::Refusal::NotBuilt)
    );
    assert_eq!(
        Arc::strong_count(&told),
        1,
        "the refused sink is not kept: the log is held by nothing else"
    );
    assert_eq!(
        engine.declare_write_filter(
            plane,
            "demo/q",
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some("demo/q"),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        ),
        Err(wz_capi_port::Refusal::NotBuilt)
    );
    let (sink, subscribers) = heard();
    assert!(
        engine
            .declare_matching_listener(FilterPlane::Subscribers, "demo/q", sink, false)
            .is_ok(),
        "CONTROL: the subscribers' plane is held"
    );
    until(&engine, "the router to see the Interest", || {
        router.seen(|s| s.interests) >= 1
    });
    // A peer's queryable is read past and kept nowhere: the declaration after it is heard.
    router.send(Command::DeclareQueryable(2, "demo/**", false));
    router.send(Command::UndeclareQueryable(2));
    router.send(Command::DeclareSubscriber(1, "demo/**"));
    until(&engine, "the subscriber listener to match", || {
        *subscribers.lock().unwrap() == [true]
    });
    assert!(told.lock().unwrap().is_empty());
}

/// A matching listener on the queryables counts what a querier's write filter on the same plane
/// counts: any queryable on the key, or only a complete one when the plane requires it, as
/// zenoh-pico's listener is that filter's callback. The CONTROL is a subscriber on the key, which
/// the router declares first and which opens a subscriber filter while neither listener hears it.
#[cfg(all(
    any(feature = "query", feature = "queryable"),
    feature = "key-matching-listener"
))]
#[test]
fn a_queryable_matching_listener_counts_what_its_filter_counts() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let ask = || {
        Some(InterestAsk {
            mapping_id: 0,
            suffix: Some("demo/q"),
            aggregate: false,
        })
    };
    let any_plane = FilterPlane::Queryables {
        complete_required: false,
    };
    let complete_plane = FilterPlane::Queryables {
        complete_required: true,
    };
    let (sink, any) = heard();
    let any_id = engine
        .declare_matching_listener(any_plane, "demo/q", sink, false)
        .expect("a session with rows left declares");
    let (sink, complete) = heard();
    engine
        .declare_matching_listener(complete_plane, "demo/q", sink, false)
        .expect("a session with rows left declares");
    let complete_filter = engine
        .declare_write_filter(
            complete_plane,
            "demo/q",
            &WireKey::literal(),
            ask(),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    let subscriber_filter = engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            "demo/q",
            &WireKey::literal(),
            ask(),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    until(&engine, "the router to see the Interests", || {
        router.seen(|s| s.interests) >= 2
    });

    router.send(Command::DeclareSubscriber(1, "demo/**"));
    until(&engine, "the subscriber filter to open", || {
        !engine.write_filter_active(subscriber_filter)
    });
    assert!(
        any.lock().unwrap().is_empty() && complete.lock().unwrap().is_empty(),
        "CONTROL: a subscriber is no queryable"
    );

    router.send(Command::DeclareQueryable(2, "demo/**", false));
    until(&engine, "the listener on any queryable to match", || {
        *any.lock().unwrap() == [true]
    });
    assert!(
        complete.lock().unwrap().is_empty(),
        "a queryable that is not complete matches no complete listener"
    );
    assert!(
        engine.write_filter_active(complete_filter),
        "nor the filter the listener counts with"
    );

    router.send(Command::DeclareQueryable(3, "demo/q", true));
    until(&engine, "the complete listener to match", || {
        *complete.lock().unwrap() == [true]
    });
    assert!(!engine.write_filter_active(complete_filter));

    router.send(Command::UndeclareQueryable(3));
    until(&engine, "the complete listener to match no more", || {
        *complete.lock().unwrap() == [true, false]
    });
    assert!(engine.write_filter_active(complete_filter));
    assert_eq!(
        *any.lock().unwrap(),
        [true],
        "the queryable that is not complete still matches"
    );

    // A retracted listener hears nothing more, while the other is told.
    engine.undeclare_matching_listener(any_id);
    router.send(Command::DeclareQueryable(4, "demo/q", true));
    until(&engine, "the complete listener to match again", || {
        *complete.lock().unwrap() == [true, false, true]
    });
    router.send(Command::UndeclareQueryable(2));
    router.send(Command::UndeclareQueryable(4));
    until(&engine, "the complete listener to match no more", || {
        complete.lock().unwrap().len() == 4
    });
    assert_eq!(*any.lock().unwrap(), [true]);

    // The filter a peer still matches says nothing does once its session closed.
    assert!(!engine.write_filter_active(subscriber_filter), "CONTROL");
    engine.close();
    assert!(engine.write_filter_active(subscriber_filter));
}

/// A matching listener declared once a peer's subscriber already matches is told so once, as it
/// is declared, as zenoh-pico tells a listener added to a filter that is open. The watch reports
/// the match as it registers; a second report of it would take the first back, and the listener
/// would never hear that it matches. The CONTROL is the write filter, open before the listener.
#[cfg(feature = "key-matching-listener")]
#[test]
fn a_listener_declared_on_a_match_is_told_once() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let filter = engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            "demo/x",
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some("demo/x"),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    until(&engine, "the router to see the Interest", || {
        router.seen(|s| s.interests) >= 1
    });
    router.send(Command::DeclareSubscriber(1, "demo/**"));
    until(&engine, "the filter to open", || {
        !engine.write_filter_active(filter)
    });

    let (sink, told) = heard();
    assert!(engine
        .declare_matching_listener(FilterPlane::Subscribers, "demo/x", sink, false)
        .is_ok());
    assert_eq!(
        *told.lock().unwrap(),
        [true],
        "the listener is told it matches as it is declared"
    );
    for _ in 0..20 {
        let _ = SessionDrive::read(&*engine, false);
    }
    assert_eq!(*told.lock().unwrap(), [true], "and told it once");
}

/// A session whose router goes away outlives the link: what that router declared goes with it,
/// the session dials again, declares over the new link what it holds, and its subscriber receives
/// as before. The CONTROL is the write filter, which the first router's subscriber opened and
/// which is shut again once that router is gone.
#[test]
#[cfg(feature = "push")]
fn a_lost_link_is_dialled_again_and_the_session_declares_again() {
    let router = Router::start(CatchAll::None);
    let port = router.port;
    // A short handshake deadline, so an attempt made while no router is there gives way soon.
    let engine = open_with(config(&router).with(|config| CoopConfig {
        redial_ms: core::num::NonZeroU64::new(50),
        open_timeout_ms: 300,
        ..config
    }));
    let received = Arc::new(AtomicUsize::new(0));
    let count = received.clone();
    engine
        .declare_entity_on_wire(
            "demo/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                let count = count.clone();
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                })
            }),
        )
        .expect("the session declares the subscriber");
    let filter = engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            "demo/x",
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some("demo/x"),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    until(
        &engine,
        "the router to see the subscriber and the Interest",
        || router.seen(|s| s.declares >= 1 && s.interests >= 1),
    );
    router.send(Command::DeclareSubscriber(1, "demo/**"));
    until(&engine, "the filter to open", || {
        !engine.write_filter_active(filter)
    });

    router.send(Command::Close);
    drop(router);
    until(&engine, "the link to be lost", || {
        engine.peer_identities().is_empty()
    });
    assert!(
        !SessionDrive::is_closed(&*engine),
        "the session outlives its link"
    );
    assert!(
        engine.write_filter_active(filter),
        "CONTROL: the lost router's subscriber went with its link"
    );

    let router = Router::start_on(port, CatchAll::None);
    until(&engine, "the session to declare again", || {
        router.seen(|s| s.declares >= 1 && s.interests >= 1)
    });
    assert_eq!(engine.peer_identities(), vec![(vec![0xc3; 4], 0)]);
    router.send(Command::Push("demo/a", b"again"));
    until(&engine, "the push over the new link", || {
        received.load(Ordering::SeqCst) == 1
    });
}

/// A session holds a transport while its link is up, and none once its router went away and no
/// dial of it has succeeded since, as zenoh-pico's session holds none until it reconnects: the
/// batch doors answer then that it has no transport. Once it dials the router again it holds one.
#[test]
fn a_session_whose_link_is_lost_holds_no_transport_until_it_dials_again() {
    let router = Router::start(CatchAll::None);
    let port = router.port;
    let engine = open_with(config(&router).with(|config| CoopConfig {
        redial_ms: core::num::NonZeroU64::new(50),
        open_timeout_ms: 300,
        ..config
    }));
    assert!(
        engine.has_transport(),
        "CONTROL: the link to the router is up"
    );

    router.send(Command::Close);
    drop(router);
    until(&engine, "the link to be lost", || {
        engine.peer_identities().is_empty()
    });
    assert!(
        !SessionDrive::is_closed(&*engine),
        "the session outlives its link"
    );
    assert!(
        !engine.has_transport(),
        "no link is up and the session listens on no port"
    );

    let _router = Router::start_on(port, CatchAll::None);
    until(&engine, "the session to dial the router again", || {
        !engine.peer_identities().is_empty()
    });
    assert!(engine.has_transport());
}

/// How many reads a session makes in `span` with nothing arriving.
fn reads_in(engine: &Engine, span: Duration) -> u32 {
    let end = Instant::now() + span;
    let mut reads = 0;
    while Instant::now() < end {
        let _ = SessionDrive::read(engine, false);
        reads += 1;
    }
    reads
}

/// A datagram socket of the host whose waits are the host's, each counted in [`WATCHED`] by what
/// ended it ([`WatchedWaits`]): the socket a test opens a session over to tell a wait its link's
/// input ended from one its bound ended. One test opens a session over these, so the counts are
/// that session's alone; the router stand-in's links are the host's own.
#[cfg(all(feature = "push", feature = "threads"))]
struct WatchedUdp(host::UdpSocket);

#[cfg(all(feature = "push", feature = "threads"))]
impl DatagramSocket for WatchedUdp {
    type Error = host::NetError;
    type Carried = wz_runtime_coop::erased_socket::Present;

    type Net = ();

    fn bind(_net: &(), at: std::net::SocketAddr) -> Result<Self, host::NetError> {
        host::UdpSocket::bind(at).map(Self)
    }

    fn local(&self) -> std::net::SocketAddr {
        <host::UdpSocket as DatagramSocket>::local(&self.0)
    }

    fn send_to(&self, to: std::net::SocketAddr, bytes: &[u8]) -> Result<(), host::NetError> {
        <host::UdpSocket as DatagramSocket>::send_to(&self.0, to, bytes)
    }

    fn wait_readable(&self, timeout_ms: core::ffi::c_int) {
        <host::UdpSocket as DatagramSocket>::wait_readable(&self.0, timeout_ms)
    }

    fn times_out(&self) -> bool {
        <host::UdpSocket as DatagramSocket>::times_out(&self.0)
    }

    const CAN_SET_RECEIVE_TIMEOUT: bool =
        <host::UdpSocket as DatagramSocket>::CAN_SET_RECEIVE_TIMEOUT;

    fn set_receive_timeout(&self, ms: core::ffi::c_int) -> bool {
        <host::UdpSocket as DatagramSocket>::set_receive_timeout(&self.0, ms)
    }

    fn recv_waiting_by(
        &self,
        right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, host::NetError> {
        <host::UdpSocket as DatagramSocket>::recv_waiting_by(&self.0, right, buf)
    }

    fn try_recv_by(
        &self,
        right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, host::NetError> {
        <host::UdpSocket as DatagramSocket>::try_recv_by(&self.0, right, buf)
    }

    fn lost_datagram(
        error: &host::NetError,
    ) -> Option<wz_runtime_coop::datagram_loss::DatagramLoss> {
        <host::UdpSocket as DatagramSocket>::lost_datagram(error)
    }

    fn refuses_address(error: &host::NetError) -> bool {
        <host::UdpSocket as DatagramSocket>::refuses_address(error)
    }

    fn address_in_use(error: &host::NetError) -> bool {
        <host::UdpSocket as DatagramSocket>::address_in_use(error)
    }

    wz_runtime_coop::with_heap_link_seams! {
        type Waits = WatchedWaits;

        fn input_wait(&self) -> Option<WaitOn> {
            <host::UdpSocket as DatagramSocket>::input_wait(&self.0)
        }
    }

    fn lost_cause_of(error: &host::NetError) -> Option<wz_session_core::link::LostCause> {
        <host::UdpSocket as DatagramSocket>::lost_cause_of(error)
    }

    fn local_toward(&self, peer: core::net::SocketAddr) -> core::net::SocketAddr {
        <host::UdpSocket as DatagramSocket>::local_toward(&self.0, peer)
    }

    fn interfaces_of(&self, address: core::net::IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        <host::UdpSocket as DatagramSocket>::interfaces_of(&self.0, address, each)
    }
}

/// The host's waits ([`host::Waits`]), each counted in [`WATCHED`] by what ended it. The host's
/// own are held, not made at each call: a Windows host's are the session's completion port.
#[cfg(all(feature = "push", feature = "threads"))]
#[derive(Clone, Default)]
struct WatchedWaits(host::Waits);

/// The most entries a plain wait of [`WatchedWaits`] is counted for: a client's one link and its
/// session's wake fit with room to spare.
#[cfg(all(feature = "push", feature = "threads"))]
const WATCHED_ROOM: usize = 8;

#[cfg(all(feature = "push", feature = "threads"))]
impl LinkWaits for WatchedWaits {
    type Wake = <host::Waits as LinkWaits>::Wake;

    // The host's plain wait tells nothing of what it found, so the same entries are waited on
    // through the form that does, which makes the same poll.
    fn wait(&self, on: &[LinkWait], timeout_us: u64) {
        let mut entries = [LinkWait::input(WaitOn::Socket(0)); WATCHED_ROOM];
        match entries.get_mut(..on.len()) {
            Some(entries) => {
                entries.copy_from_slice(on);
                self.wait_ready(entries, timeout_us);
            }
            None => self.0.wait(on, timeout_us),
        }
    }

    fn wait_ready(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
        if on.is_empty() {
            return 0;
        }
        WATCHED.begin(on, timeout_us);
        let ready = self.0.wait_ready(on, timeout_us);
        WATCHED.end(&on[..ready.min(on.len())]);
        ready
    }

    fn wait_room(&self, on: WaitOn, timeout_us: u64) -> bool {
        self.0.wait_room(on, timeout_us)
    }

    fn wake(&self) -> Result<Option<Self::Wake>, wz_runtime_coop::session_drive::WakeRefused> {
        self.0.wake()
    }

    fn bell(&self) -> Result<Option<Self::Wake>, wz_runtime_coop::session_drive::WakeRefused> {
        self.0.bell()
    }

    fn attach(&self, on: WaitOn) {
        if matches!(on, WaitOn::Socket(_)) {
            WATCHED.attached.fetch_add(1, Ordering::Relaxed);
        }
        self.0.attach(on);
    }

    fn hold_links(&self, links: usize) -> Result<(), wz_runtime_coop::session_drive::LinksRefused> {
        self.0.hold_links(links)
    }
}

/// What the waits of [`WatchedWaits`] counted, each wait once as it began and once as it came
/// back, by what it found ready.
#[cfg(all(feature = "push", feature = "threads"))]
struct WaitCounts {
    begun: AtomicUsize,
    ended: AtomicUsize,
    /// The waits that came back with a socket found ready: a link's input ended them.
    by_input: AtomicUsize,
    /// The waits that came back with nothing found ready: their bound ended them.
    by_bound: AtomicUsize,
    /// The bound of the last wait begun, in microseconds.
    bound_us: std::sync::atomic::AtomicU64,
    /// Whether the last wait begun named a socket.
    on_socket: std::sync::atomic::AtomicBool,
    /// The sockets registered with the waits as their links were placed.
    attached: AtomicUsize,
}

#[cfg(all(feature = "push", feature = "threads"))]
impl WaitCounts {
    const fn new() -> Self {
        Self {
            begun: AtomicUsize::new(0),
            ended: AtomicUsize::new(0),
            by_input: AtomicUsize::new(0),
            by_bound: AtomicUsize::new(0),
            bound_us: std::sync::atomic::AtomicU64::new(0),
            on_socket: std::sync::atomic::AtomicBool::new(false),
            attached: AtomicUsize::new(0),
        }
    }

    /// Note a wait on `on` for at most `timeout_us` about to be made.
    fn begin(&self, on: &[LinkWait], timeout_us: u64) {
        self.bound_us.store(timeout_us, Ordering::Relaxed);
        self.on_socket.store(
            on.iter().any(|wait| matches!(wait.on, WaitOn::Socket(_))),
            Ordering::Relaxed,
        );
        // Released after the notes, so a reader that acquires the count reads them.
        self.begun.fetch_add(1, Ordering::Release);
    }

    /// Note a wait come back with `found` ready. One that found only the session's wake is
    /// neither the input's nor the bound's.
    fn end(&self, found: &[LinkWait]) {
        if found
            .iter()
            .any(|wait| matches!(wait.on, WaitOn::Socket(_)))
        {
            self.by_input.fetch_add(1, Ordering::Relaxed);
        } else if found.is_empty() {
            self.by_bound.fetch_add(1, Ordering::Relaxed);
        }
        // Released after the count of its end, so a reader that acquires it reads that count.
        self.ended.fetch_add(1, Ordering::Release);
    }

    /// Whether a wait is under way now.
    fn waiting(&self) -> bool {
        // The begun ones read first: a wait counted in them and not yet in the ended ones read
        // after was still under way when those were read.
        let begun = self.begun.load(Ordering::Acquire);
        begun > self.ended.load(Ordering::Acquire)
    }

    /// The waits come back so far that the link's input ended, and those their bound ended.
    fn ends(&self) -> (usize, usize) {
        (
            self.by_input.load(Ordering::Acquire),
            self.by_bound.load(Ordering::Acquire),
        )
    }
}

/// The counts of every wait of [`WatchedWaits`].
#[cfg(all(feature = "push", feature = "threads"))]
static WATCHED: WaitCounts = WaitCounts::new();

/// A clock that stands still: no deadline of a session on it ever comes, so each wait the session
/// asks is the same, and ends at its input or at that one bound of the wall's.
#[cfg(all(feature = "push", feature = "threads"))]
#[derive(Clone)]
struct StoppedClock;

#[cfg(all(feature = "push", feature = "threads"))]
impl ClockSource for StoppedClock {
    fn now_us(&self) -> u64 {
        1_000_000_000_000
    }
}

/// A quiet session's read task waits on its link, and a push wakes it, judged by what ended each
/// wait and never by the wall clock. The session is on a clock that stands still and its own wait
/// bound is none (`idle_wait_ms` at its most), so each wait is asked the one bound its session's
/// deadlines give it, which no reading of that clock reaches, and every wait is counted by its end
/// (`WatchedWaits`): at the link's input, or at its bound. CONTROL: the read task is found in a
/// wait that names its link's socket and was asked more than a look. The push is then sent, and
/// when its sample reaches the subscriber a wait has come back at the link's input and none at its
/// bound since the read task was found waiting. Turned red by a read task that waits in the link's
/// own loop or sleeps (no wait on the link's socket is found), one that polls (a wait asked a look
/// of a millisecond or none), and a wait that leaves the link out or that its input does not end
/// (the push waits for the wait's bound), and a placing that registers no link with its stack's
/// waits (`LinkWaits::attach` not called where the link is placed).
// The read task's wait, which a build of one thread does not start.
#[cfg(all(feature = "push", feature = "threads"))]
#[test]
fn a_quiet_session_waits_on_its_link_and_wakes_for_a_push() {
    /// How long a wait for an event of the read task may take before the run is named stalled: a
    /// guard against a hang, never a verdict.
    const STALL: Duration = Duration::from_secs(20);

    fn until_seen(what: &str, done: impl Fn() -> bool) {
        let stalled = Instant::now() + STALL;
        while !done() {
            assert!(Instant::now() < stalled, "STALL: waiting for {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The host's links over the watched datagram socket, as the engine reads them.
    type WatchedLinks = <<IpLinks<
        WatchedUdp,
        host::TcpDial,
        wz_runtime_coop::stream_link::NoDial,
        wz_runtime_coop::group_transport::NoGroups,
        crate::LinkCount,
    > as crate::ComposedLinks>::Closed as crate::ComposedLinks>::Drawing<host::Entropy>;

    let router = Router::start(CatchAll::None);
    let engine = Session::<WatchedLinks, _>::open_stated(
        IpLinks::<WatchedUdp, host::TcpDial>::new(LOOPBACK, host::TcpDial::DEFAULT)
            .counted_by::<crate::LinkCount>()
            .waited_by_owner()
            .closed()
            .drawing(),
        StoppedClock,
        host::Entropy,
        config(&router).with(|config| CoopConfig {
            idle_wait_ms: u32::MAX,
            lease_ms: 60_000,
            keep_alive: KeepAliveConf::ZENOH,
            ..config
        }),
    )
    .expect("the session opens");
    // What the waits had counted when the push reached the subscriber: on the read task's thread,
    // after the wait the push ended came back.
    let delivered = Arc::new(Mutex::new(None::<(usize, usize)>));
    let noted = delivered.clone();
    engine
        .declare_entity_on_wire(
            "demo/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    noted.lock().unwrap().get_or_insert(WATCHED.ends());
                }),
            ),
        )
        .expect("the session declares the subscriber");
    SessionDrive::start_read_task(&*engine).expect("a read task");
    until_seen("CONTROL: the read task waiting", || WATCHED.waiting());
    assert!(
        WATCHED.on_socket.load(Ordering::Relaxed),
        "CONTROL: the read task's wait names its link's socket"
    );
    assert!(
        WATCHED.attached.load(Ordering::Relaxed) >= 1,
        "the link's socket was registered with the stack's waits as it was placed"
    );
    let bound_us = WATCHED.bound_us.load(Ordering::Relaxed);
    assert!(
        bound_us > wz_runtime_coop::session_drive::LOOK_US,
        "CONTROL: the read task's wait was asked {bound_us} us, a look"
    );
    let (by_input, by_bound) = WATCHED.ends();

    router.send(Command::Push("demo/a", b"now"));
    until_seen("the push", || delivered.lock().unwrap().is_some());
    let (input_then, bound_then) =
        (*delivered.lock().unwrap()).expect("the subscriber noted the counts");
    assert_eq!(
        bound_then, by_bound,
        "a wait of the read task ran to its bound before the push was delivered"
    );
    assert!(
        input_then > by_input,
        "the push was delivered with no wait come back at the link's input"
    );
    // The router's close is input as well: it ends the wait the read task is in, and with it the
    // session, which redials none, so the close below does not wait out that wait's bound.
    router.send(Command::Close);
    SessionDrive::close(&*engine);
}

/// A record the read task hands out reaches its callback with the session's lock let go of, and,
/// under the face's locks, nothing held but the face's read slot: a put another thread makes
/// while the callback runs, and that the callback waits for, is sent and returns, and the callback
/// returns after it. Turned red by a read that holds the session's lock or the face's send place
/// across a record's callbacks (the put would wait for the callback, which waits for the put).
#[cfg(all(feature = "push", all(feature = "threads", not(feature = "group"))))]
#[test]
fn a_put_another_thread_makes_inside_a_read_tasks_callback_is_sent_and_both_return() {
    let router = Router::start(CatchAll::Held);
    let engine = open(&router);
    let (_, turned) = engine.direct_faces();
    assert!(turned >= 1, "the read steps the faces itself");
    let (entered, inside) = channel::<()>();
    let (put_done, put_seen) = channel::<bool>();
    let put_seen = Mutex::new(put_seen);
    let returned = Arc::new(AtomicUsize::new(0));
    let after = returned.clone();
    engine
        .declare_entity_on_wire(
            "demo/in/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    let _ = entered.send(());
                    let sent = put_seen
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(5));
                    if sent == Ok(true) {
                        after.fetch_add(1, Ordering::SeqCst);
                    }
                }),
            ),
        )
        .expect("the session declares the subscriber");
    SessionDrive::start_read_task(&*engine).expect("a read task");
    router.send(Command::Push("demo/in/a", b"in"));
    inside
        .recv_timeout(Duration::from_secs(5))
        .expect("the read task calls the callback");
    let sent = engine.publish_on_wire_all(
        "demo/out",
        &WireKey::literal(),
        b"out",
        &PublishOptions::put().with_locality(Locality::Remote),
    );
    put_done
        .send(sent.is_ok())
        .expect("the callback waits for the put");
    until(&engine, "the callback to return after the put", || {
        returned.load(Ordering::SeqCst) == 1
    });
    until(&engine, "the router to receive the put", || {
        router.seen(|s| s.samples.iter().any(|(k, _)| k == "demo/out"))
    });
    SessionDrive::close(&*engine);
}

/// A system that gives no thread for the read task is answered, not panicked on: the start answers
/// `NoThread`, the task is not running, the session is still open, and a start once the system
/// gives a thread starts it. zenoh-pico answers its task creation's error the same way.
#[cfg(feature = "threads")]
#[test]
fn a_start_given_no_thread_is_refused_and_a_later_start_runs_the_task() {
    use wz_capi_port::ReadTaskStartRefused;

    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    assert_eq!(
        engine.start_reader(false, |_| Err(ReadTaskStartRefused::NoThread)),
        Err(ReadTaskStartRefused::NoThread)
    );
    assert!(!SessionDrive::read_task_is_running(&*engine));
    assert!(
        !SessionDrive::is_closed(&*engine),
        "a refused start leaves the session open"
    );

    SessionDrive::start_read_task(&*engine).expect("a read task once a thread is given");
    assert!(SessionDrive::read_task_is_running(&*engine));
    SessionDrive::close(&*engine);
}

/// With `read-team` a start the system gives fewer threads than the team's is refused `NoThread`
/// and leaves no thread of the team running: the thread made already is stopped and joined, the
/// session stays open, and a start once the system gives every thread runs the team. CONTROL: the
/// start asked a second thread. Turned red by a team kept short, or a refusal that leaves the
/// thread made already stepping the session. Where the faces go to the pool's owners the task is
/// its seat alone, and the pool's own refusal is the owners' tests' (`owners`).
#[cfg(all(feature = "read-team", wz_leaders, not(wz_owners)))]
#[test]
fn a_team_the_system_gives_too_few_threads_is_stopped_whole_and_refused() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use wz_capi_port::ReadTaskStartRefused;

    let router = Router::start(CatchAll::None);
    let stated = config(&router);
    let mut policy = crate::engine::resolve_policy(&stated);
    policy
        .select_concurrent_reads(wz_session_core::policy::ConcurrentReads::On)
        .expect("a build with a team admits it on");
    let engine = open_with_under(stated, policy);
    let ended = Arc::new(AtomicBool::new(false));
    let mut asked = 0;
    let refused = engine.start_reader(false, |body| {
        asked += 1;
        if asked > 1 {
            return Err(ReadTaskStartRefused::NoThread);
        }
        let ended = ended.clone();
        wz_platform::os::spawn(move || {
            body.run();
            ended.store(true, Ordering::SeqCst);
        })
        .map_err(|_| ReadTaskStartRefused::NoThread)
    });
    assert_eq!(refused, Err(ReadTaskStartRefused::NoThread));
    assert_eq!(asked, 2, "CONTROL: the start asked a second thread");
    assert!(
        ended.load(Ordering::SeqCst),
        "the thread made already was stopped and joined"
    );
    assert!(!SessionDrive::read_task_is_running(&*engine));
    assert!(!SessionDrive::is_closed(&*engine), "the session stays open");
    SessionDrive::start_read_task(&*engine).expect("a team once the system gives its threads");
    assert!(SessionDrive::read_task_is_running(&*engine));
    SessionDrive::close(&*engine);
}

/// The read task's threads are started with what the program stated of them, from the next start:
/// the CPU stated is the only one the thread runs on, and a value the host does not take is
/// refused when it is stated, the attributes stated before kept. CONTROL: the test's thread may
/// run on more than one CPU, so a thread left at its maker's runs on more. Turned red by
/// attributes never handed to the spawn (`Session::start_read_task`), a refusal that changes
/// what is kept (`Session::set_read_task_attributes`), or one let through.
#[cfg(all(feature = "task-attributes", target_os = "linux", target_env = "gnu"))]
#[test]
fn a_read_task_starts_with_the_attributes_stated_of_it() {
    use crate::ThreadPriority;
    use crate::{AttributeRefused, SchedulingPolicy, TaskAttributesRefused, ThreadAttributes};

    /// The first 64 CPUs `thread` may run on.
    fn cpus_of(thread: libc::pthread_t) -> u64 {
        // SAFETY: a zeroed set is a valid one, which the call writes.
        let mut set: libc::cpu_set_t = unsafe { core::mem::zeroed() };
        // SAFETY: a live thread's handle and a set of the size passed.
        let read = unsafe {
            libc::pthread_getaffinity_np(thread, core::mem::size_of::<libc::cpu_set_t>(), &mut set)
        };
        assert_eq!(read, 0, "the thread's CPUs are read");
        // SAFETY: a set the call wrote.
        (0..64usize)
            .filter(|&cpu| unsafe { libc::CPU_ISSET(cpu, &set) })
            .fold(0, |mask, cpu| mask | (1 << cpu))
    }

    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    // SAFETY: the calling thread's own handle.
    let here = cpus_of(unsafe { libc::pthread_self() });
    assert!(
        here.count_ones() > 1,
        "CONTROL: the test may run on more than one CPU"
    );
    let one = 1u64 << here.trailing_zeros();
    let stated = ThreadAttributes {
        affinity: one,
        ..ThreadAttributes::HOST
    };
    engine
        .set_read_task_attributes(stated)
        .expect("a CPU the test runs on");
    let refused = ThreadAttributes {
        priority: Some(ThreadPriority {
            policy: SchedulingPolicy::System,
            level: 40,
        }),
        ..ThreadAttributes::HOST
    };
    assert_eq!(
        engine.set_read_task_attributes(refused),
        Err(TaskAttributesRefused::Refused(AttributeRefused::OutOfRange))
    );
    SessionDrive::start_read_task(&*engine).expect("the host takes the CPU stated");
    let thread = engine
        .read_task_thread()
        .expect("the library's read task runs");
    assert_eq!(
        cpus_of(thread as libc::pthread_t),
        one,
        "the read task runs on the CPU stated"
    );
    SessionDrive::stop_read_task(&*engine).expect("stopped from the test's thread");
    engine
        .set_read_task_attributes(ThreadAttributes::HOST)
        .expect("nothing stated is always taken");
    SessionDrive::start_read_task(&*engine).expect("a read task at the host's defaults");
    let thread = engine
        .read_task_thread()
        .expect("the library's read task runs");
    assert_eq!(
        cpus_of(thread as libc::pthread_t),
        here,
        "a later start reads what is stated then"
    );
    SessionDrive::close(&*engine);
}

/// A session whose read task is held by a subscriber's callback: the callback tells `entered` it
/// runs and waits for the word its sender gives. The thread it runs on sets the flag only as it
/// exits, a little after its body returned, and a join waits for that, so a stop or a close that
/// returned without joining the task's thread finds it unset. A stop given a deadline of 50 ms is
/// stated.
#[cfg(all(
    feature = "task-deadlines",
    feature = "push",
    feature = "threads",
    not(feature = "group")
))]
fn held_by_a_callback(
    router: &Router,
) -> (
    EngineHold<Engine>,
    Receiver<()>,
    std::sync::mpsc::Sender<()>,
    Arc<std::sync::atomic::AtomicBool>,
) {
    use crate::ReadTaskTiming;

    use std::cell::RefCell;

    /// Sets its flag as the thread holding it exits.
    struct EndMark(Arc<std::sync::atomic::AtomicBool>);
    impl Drop for EndMark {
        fn drop(&mut self) {
            std::thread::sleep(Duration::from_millis(100));
            self.0.store(true, Ordering::SeqCst);
        }
    }
    std::thread_local! {
        static END_MARK: RefCell<Option<EndMark>> = const { RefCell::new(None) };
    }

    let engine = open(router);
    let (entered, inside) = channel::<()>();
    let (release, held) = channel::<()>();
    let held = Mutex::new(held);
    let ended = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let marks = Arc::clone(&ended);
    engine
        .declare_entity_on_wire(
            "demo/in/**",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    END_MARK.with(|mark| {
                        mark.borrow_mut()
                            .get_or_insert_with(|| EndMark(Arc::clone(&marks)));
                    });
                    let _ = entered.send(());
                    let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(10));
                }),
            ),
        )
        .expect("the session declares the subscriber");
    engine
        .set_read_task_timing(ReadTaskTiming {
            start_ms: 0,
            stop_ms: 50,
        })
        .expect("a host keeps deadlines");
    (engine, inside, release, ended)
}

/// A stop of the read task given a deadline gives up at it while a callback holds a thread of the
/// task, a start is refused until a later stop sees the rest of the task end, and that stop
/// returns only once the thread the first left has ended. CONTROL: once the stop ended the task, a
/// start given a deadline starts it, and its run hears a push. Turned red by a stop that waits
/// past its deadline (`Session::stop_reader`), a start let through while the stop is left
/// (`Session::stop_under_way`), or a thread the first stop left that no later stop joins (the
/// task put back in `Session::reader`).
#[cfg(all(
    feature = "task-deadlines",
    feature = "push",
    feature = "threads",
    not(feature = "group")
))]
#[test]
fn a_stop_given_up_at_its_deadline_leaves_the_task_to_a_later_stop() {
    use crate::ReadTaskTiming;
    use wz_capi_port::{ReadTaskStartRefused, ReadTaskStopRefused};

    let router = Router::start(CatchAll::Held);
    let (engine, inside, release, ended) = held_by_a_callback(&router);
    SessionDrive::start_read_task(&*engine).expect("a read task");
    router.send(Command::Push("demo/in/a", b"in"));
    inside
        .recv_timeout(Duration::from_secs(5))
        .expect("the read task calls the callback");
    let asked = Instant::now();
    assert_eq!(
        SessionDrive::stop_read_task(&*engine),
        Err(ReadTaskStopRefused::TimedOut),
        "a callback holds a thread of the task past the stop's deadline"
    );
    let waited = asked.elapsed();
    assert!(
        waited >= Duration::from_millis(50) && waited < Duration::from_secs(5),
        "the stop gave up at its deadline, after {waited:?}"
    );
    assert_eq!(
        SessionDrive::start_read_task(&*engine),
        Err(ReadTaskStartRefused::Stopping),
        "a start while the stop is left"
    );
    assert!(
        SessionDrive::read_task_is_running(&*engine),
        "the thread the stop left still runs"
    );
    release.send(()).expect("the callback waits for its word");
    engine
        .set_read_task_timing(ReadTaskTiming {
            start_ms: 3_000,
            stop_ms: 3_000,
        })
        .expect("a host keeps deadlines");
    SessionDrive::stop_read_task(&*engine).expect("the callback returns, so the task ends");
    assert!(
        ended.load(Ordering::SeqCst),
        "the later stop returned before the thread the first one left ended"
    );
    assert!(
        !SessionDrive::read_task_is_running(&*engine),
        "the stop ended the task"
    );
    SessionDrive::start_read_task(&*engine).expect("CONTROL: a start once the stop ended the task");
    router.send(Command::Push("demo/in/b", b"in"));
    inside
        .recv_timeout(Duration::from_secs(5))
        .expect("CONTROL: the new run hears the push");
    release.send(()).expect("the callback waits for its word");
    SessionDrive::close(&*engine);
}

/// The close of a session whose stop of the read task gave up at its deadline joins the thread
/// that stop left, with no deadline of its own. Turned red by a close that finds no task to join
/// (the task the stop left not put back in `Session::reader`).
#[cfg(all(
    feature = "task-deadlines",
    feature = "push",
    feature = "threads",
    not(feature = "group")
))]
#[test]
fn a_stop_given_up_at_its_deadline_leaves_the_task_to_the_close() {
    use wz_capi_port::ReadTaskStopRefused;

    let router = Router::start(CatchAll::Held);
    let (engine, inside, release, ended) = held_by_a_callback(&router);
    SessionDrive::start_read_task(&*engine).expect("a read task");
    router.send(Command::Push("demo/in/a", b"in"));
    inside
        .recv_timeout(Duration::from_secs(5))
        .expect("the read task calls the callback");
    assert_eq!(
        SessionDrive::stop_read_task(&*engine),
        Err(ReadTaskStopRefused::TimedOut),
        "a callback holds a thread of the task past the stop's deadline"
    );
    release.send(()).expect("the callback waits for its word");
    SessionDrive::close(&*engine);
    assert!(
        ended.load(Ordering::SeqCst),
        "the close returned before the thread the stop left ended"
    );
}

/// Starting the read task makes nothing of the heap of its own: what the thread runs is a value
/// handed to the system's spawn, and the stop moves the engine's run of tasks, so no box and no
/// word is made for either. A system that gives no thread is the start's every step but the
/// thread. Turned red by a body boxed for the spawn or a stop word shared with the task.
#[cfg(feature = "threads")]
#[test]
fn starting_the_read_task_makes_nothing_of_the_heap_of_its_own() {
    use wz_capi_port::ReadTaskStartRefused;

    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let mut refused = None;
    let allocations = redial_heap::counted(|| {
        refused = Some(engine.start_reader(false, |_| Err(ReadTaskStartRefused::NoThread)));
    });
    assert_eq!(refused, Some(Err(ReadTaskStartRefused::NoThread)));
    assert_eq!(
        allocations, 0,
        "the start boxes nothing and makes no stop word"
    );
    assert!(
        !SessionDrive::read_task_is_running(&*engine),
        "a start the system gave no thread runs no task"
    );
    SessionDrive::start_read_task(&*engine).expect("a read task once a thread is given");
    SessionDrive::stop_read_task(&*engine).expect("stopped from the test's thread");
    assert!(
        !SessionDrive::read_task_is_running(&*engine),
        "CONTROL: the stop ends the task the start ran"
    );
    SessionDrive::close(&*engine);
}

/// The session's peers are read one at a time, by key: the dial role's face is the one peer, a
/// read past its key finds none, and the walk a C ABI makes hands each identity on with the
/// session free, so what it is handed to may read the session again (a C callback may call into
/// its session).
#[test]
fn the_peers_are_read_one_at_a_time_and_handed_on_with_the_session_free() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let (key, peer) = engine.next_peer(0).expect("the router is a peer");
    assert_eq!(peer.zid.to_vec(), vec![ROUTER_ZID; 4]);
    assert_eq!(peer.whatami, 0, "a router, in its wire form");
    assert_eq!(engine.next_peer(key + 1), None, "no peer past the one");
    let mut handed = Vec::new();
    wz_capi_port::each_peer(&*engine, |peer| {
        assert!(
            engine.next_peer(0).is_some(),
            "the session is free while an identity is handed on"
        );
        handed.push(peer);
    });
    assert_eq!(handed, [peer]);
    assert!(
        engine.group_member_zids().is_empty(),
        "a session that joined no group has no member"
    );
}

/// The places of an ABI over the engine in these tests: one place of the session's, and a table of
/// a place for each publisher the session keeps, lent at the open.
struct TwoPlaces {
    session: core::ptr::NonNull<[u8]>,
    lent: wz_session_core::byte_cells::LentByteCells<core::sync::atomic::AtomicBool>,
    counts: [usize; 2],
}

// SAFETY: the session's place is an address in its arena, which these tests read and never write.
unsafe impl Send for TwoPlaces {}
// SAFETY: as `Send`.
unsafe impl Sync for TwoPlaces {}

/// The rows of [`TwoPlaces`].
const TWO_PLACES: [wz_capi_port::PlaceRow; 2] = [
    wz_capi_port::PlaceRow::session(core::alloc::Layout::new::<[u64; 5]>()),
    wz_capi_port::PlaceRow::row_of(
        wz_session_core::session_tables::EntityKind::Publisher,
        core::alloc::Layout::new::<[u64; 3]>(),
    ),
];

impl wz_capi_port::AbiPlaces for TwoPlaces {
    const ROWS: &'static [wz_capi_port::PlaceRow] = &TWO_PLACES;

    type Own = core::ptr::NonNull<[u8]>;

    fn own(
        laid: &wz_session_core::bounded::Laid,
        mut at: wz_session_core::bounded::At,
    ) -> Self::Own {
        TWO_PLACES[0].place(laid, &mut at, &wz_capi_port::KindRows::NONE)
    }

    fn laid(
        own: Self::Own,
        laid: &wz_session_core::bounded::Laid,
        mut at: wz_capi_port::PlacesAt,
        rows: &wz_capi_port::KindRows,
        _: wz_capi_port::PlacesLate,
    ) -> Self {
        Self {
            session: own,
            lent: TWO_PLACES[1].lend(laid, &mut at, rows),
            counts: TWO_PLACES.map(|row| row.count(rows)),
        }
    }
}

/// The port's callbacks, with [`TwoPlaces`] for the ABI's places.
enum PlacedCallbacks {}

impl wz_session_core::callbacks::AbiCallbacks for PlacedCallbacks {
    type Sample = <wz_capi_port::PortCallbacks as wz_session_core::callbacks::AbiCallbacks>::Sample;
    type Liveliness =
        <wz_capi_port::PortCallbacks as wz_session_core::callbacks::AbiCallbacks>::Liveliness;
    type Matching =
        <wz_capi_port::PortCallbacks as wz_session_core::callbacks::AbiCallbacks>::Matching;
    type Queryable =
        <wz_capi_port::PortCallbacks as wz_session_core::callbacks::AbiCallbacks>::Queryable;
    type Reply = <wz_capi_port::PortCallbacks as wz_session_core::callbacks::AbiCallbacks>::Reply;
    type DeclWatch =
        <wz_capi_port::PortCallbacks as wz_session_core::callbacks::AbiCallbacks>::DeclWatch;
}

impl wz_capi_port::EngineCallbacks for PlacedCallbacks {
    type Places = TwoPlaces;
    type FaceListeners = ();
}

/// A session of the engine over the callbacks `Abi`, opened to `router` by its config's rows.
fn open_over<Abi: wz_capi_port::EngineCallbacks>(
    router: &Router,
) -> EngineHold<Session<HostLinks, host::Clock, Abi>> {
    Session::<HostLinks, host::Clock, Abi>::open_made_in(
        host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
        host::Clock,
        host::Entropy,
        config(router),
        wz_session_core::policy::SessionPolicy::defaults(),
        crate::OpenKeyIds::none(),
        crate::arena::OpenStorage {
            memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
            plan: crate::arena::PlanFrom::config(),
        },
    )
    .expect("the session opens")
}

/// An open over an ABI whose places state rows lays them out in the session's own arena, apart
/// from every other row: one place for the session, with no record, and a table of a place for each
/// publisher the session's limit admits, the arena of an open over the port's callbacks, which
/// keep none, larger by those exactly; and the ABI reaches them through the session alone, the
/// session's place and one claimed of the table each lying in the arena, apart. Turned red by the
/// ABI's rows left out of the plan the open reserves by, a row counted by another kind or limit,
/// places lent from anywhere else, or a lend whose places the ABI never receives.
#[test]
fn an_open_lends_the_abis_places_from_its_arena_and_reaches_them_under_its_lock() {
    use wz_session_core::session_tables::EntityKind;

    let (router, other_router) = (Router::start(CatchAll::None), Router::start(CatchAll::None));
    let placed = open_over::<PlacedCallbacks>(&router);
    let without = open_over::<wz_capi_port::PortCallbacks>(&other_router);
    let publishers = crate::arena::entity_rows(&config(&router).limits)
        .expect("under the build's")
        .of_kind(EntityKind::Publisher);
    assert!(publishers > 0, "the session keeps rows of publishers");
    let place_bytes = {
        use wz_session_core::bounded::Arena;
        // The session's place in the body; the table's links and places there, and its record in a
        // slot of the head's.
        Arena::span(40)
            .zip(Arena::cells_body_bytes(24, publishers).and_then(Arena::span))
            .map(|(session, rows)| crate::arena::RECORD_SLOT + session + rows)
    };
    assert_eq!(
        Some(placed.arena_bytes()),
        place_bytes.map(|bytes| without.arena_bytes() + bytes),
        "the ABI's places are rows of the arena"
    );

    let counts_and_lent =
        placed.with_places((), |places, ()| (places.counts, places.lent.capacity()));
    let (counts, lent) = counts_and_lent.expect("no call of the links' is out");
    assert_eq!(counts, [1, publishers]);
    assert_eq!(lent, publishers);

    let at = placed.with_places((), |places, ()| {
        let place = places.lent.claim().expect("a publisher's place");
        (places.session, place.raw().0.cast_const())
    });
    let (own, at) = at.expect("no call of the links' is out");
    assert_eq!(own.len(), 40);
    assert!(placed.arena_holds(own.cast::<u8>().as_ptr().cast_const()));
    assert!(placed.arena_holds(at), "the place lies in the arena");
    assert!(
        !(own.addr().get()..own.addr().get() + 40).contains(&at.addr()),
        "a publisher's place lies on the session's"
    );
}

/// The ABI's places are reached under the session's lock: a reach made on the thread that holds it
/// already, past what the signature of the reach keeps out (a hold the engine's own code made),
/// would wait on itself, and a debug build fails there at once. Turned red by a reach of the places
/// that takes no hold of the lock, or one the thread does not mark.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "taken again on the thread that holds it")]
fn the_abis_places_reached_under_their_sessions_lock_fail_instead_of_waiting() {
    let router = Router::start(CatchAll::None);
    let engine = open_over::<PlacedCallbacks>(&router);
    engine.under_the_lock(|| {
        engine
            .with_places((), |places, ()| places.counts)
            .expect("no call of the links' is out")
    });
}

/// What the drops of [`OrderedPlaces`] and of the watcher of the faces in
/// `the_abis_places_drop_after_every_watcher_of_the_sessions_faces` wrote, in order.
#[cfg(feature = "connectivity")]
static PLACE_DROPS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// A value that writes its name to [`PLACE_DROPS`] as it goes.
#[cfg(feature = "connectivity")]
struct WritesItsDrop(&'static str);

#[cfg(feature = "connectivity")]
impl Drop for WritesItsDrop {
    fn drop(&mut self) {
        PLACE_DROPS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(self.0);
    }
}

/// The places of an ABI with no row, which write their drop to [`PLACE_DROPS`].
#[cfg(feature = "connectivity")]
struct OrderedPlaces;

#[cfg(feature = "connectivity")]
impl Drop for OrderedPlaces {
    fn drop(&mut self) {
        PLACE_DROPS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push("places");
    }
}

#[cfg(feature = "connectivity")]
impl wz_capi_port::AbiPlaces for OrderedPlaces {
    const ROWS: &'static [wz_capi_port::PlaceRow] = &[];

    type Own = ();

    fn own(_: &wz_session_core::bounded::Laid, _: wz_session_core::bounded::At) {}

    fn laid(
        (): (),
        _: &wz_session_core::bounded::Laid,
        _: wz_capi_port::PlacesAt,
        _: &wz_capi_port::KindRows,
        _: wz_capi_port::PlacesLate,
    ) -> Self {
        Self
    }
}

/// The port's callbacks, with [`OrderedPlaces`] for the ABI's places.
#[cfg(feature = "connectivity")]
enum OrderedCallbacks {}

#[cfg(feature = "connectivity")]
impl wz_session_core::callbacks::AbiCallbacks for OrderedCallbacks {
    type Sample = <wz_capi_port::PortCallbacks as wz_session_core::callbacks::AbiCallbacks>::Sample;
    type Liveliness =
        <wz_capi_port::PortCallbacks as wz_session_core::callbacks::AbiCallbacks>::Liveliness;
    type Matching =
        <wz_capi_port::PortCallbacks as wz_session_core::callbacks::AbiCallbacks>::Matching;
    type Queryable =
        <wz_capi_port::PortCallbacks as wz_session_core::callbacks::AbiCallbacks>::Queryable;
    type Reply = <wz_capi_port::PortCallbacks as wz_session_core::callbacks::AbiCallbacks>::Reply;
    type DeclWatch =
        <wz_capi_port::PortCallbacks as wz_session_core::callbacks::AbiCallbacks>::DeclWatch;
}

#[cfg(feature = "connectivity")]
impl wz_capi_port::EngineCallbacks for OrderedCallbacks {
    type Places = OrderedPlaces;
    type FaceListeners = ();
}

/// The ABI's places go after every watcher of the session's faces, each copy of its sink let go
/// of: a watcher may borrow what the places hold (an ABI's hub of its listeners), with nothing
/// counted, so the places must outlive it. Turned red by the places dropped before the watchers,
/// or twice.
#[cfg(feature = "connectivity")]
#[test]
fn the_abis_places_drop_after_every_watcher_of_the_sessions_faces() {
    use wz_session_core::face::{FaceEventKind, FaceRowSink, NumberedRow};

    let router = Router::start(CatchAll::None);
    let engine = open_over::<OrderedCallbacks>(&router);
    let watcher = WritesItsDrop("watcher");
    let watched = wz_capi_port::SessionApi::watch_face_rows(
        &*engine,
        FaceRowSink::of_arc(Arc::new(move |_: FaceEventKind, _: &NumberedRow| {
            let _ = &watcher;
        })),
    );
    assert!(watched.is_ok(), "the session watches its faces");
    let drops = || {
        PLACE_DROPS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    };
    assert!(drops().is_empty(), "nothing goes while the session stands");

    drop(engine);
    let deadline = Instant::now() + Duration::from_secs(10);
    while drops().len() < 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(drops(), ["watcher", "places"]);
}

/// What the drops of [`HoldPlaces`] and of the time base ([`time_base_dropped`]) wrote, in order: a log of its own,
/// so the test beside the places' runs on its own log.
#[cfg(all(feature = "connectivity", feature = "time-base"))]
static HOLD_DROPS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// Write `what` to [`HOLD_DROPS`].
#[cfg(all(feature = "connectivity", feature = "time-base"))]
fn hold_dropped(what: &'static str) {
    HOLD_DROPS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(what);
}

/// A program's time that stands at zero.
#[cfg(all(feature = "connectivity", feature = "time-base"))]
unsafe extern "C" fn time_stands(_context: *mut core::ffi::c_void) -> u64 {
    0
}

/// The program's drop of its time base, which runs as the last hold of it goes: it writes
/// "word" to [`HOLD_DROPS`].
#[cfg(all(feature = "connectivity", feature = "time-base"))]
unsafe extern "C" fn time_base_dropped(_context: *mut core::ffi::c_void) {
    hold_dropped("word");
}

/// The places of an ABI with no row, the last part of the session's state, which write their drop
/// to [`HOLD_DROPS`].
#[cfg(all(feature = "connectivity", feature = "time-base"))]
struct HoldPlaces;

#[cfg(all(feature = "connectivity", feature = "time-base"))]
impl Drop for HoldPlaces {
    fn drop(&mut self) {
        hold_dropped("places");
    }
}

#[cfg(all(feature = "connectivity", feature = "time-base"))]
impl wz_capi_port::AbiPlaces for HoldPlaces {
    const ROWS: &'static [wz_capi_port::PlaceRow] = &[];

    type Own = ();

    fn own(_: &wz_session_core::bounded::Laid, _: wz_session_core::bounded::At) {}

    fn laid(
        (): (),
        _: &wz_session_core::bounded::Laid,
        _: wz_capi_port::PlacesAt,
        _: &wz_capi_port::KindRows,
        _: wz_capi_port::PlacesLate,
    ) -> Self {
        Self
    }
}

/// The port's callbacks, with [`HoldPlaces`] for the ABI's places.
#[cfg(all(feature = "connectivity", feature = "time-base"))]
enum HoldCallbacks {}

#[cfg(all(feature = "connectivity", feature = "time-base"))]
impl wz_session_core::callbacks::AbiCallbacks for HoldCallbacks {
    type Sample = <wz_capi_port::PortCallbacks as wz_session_core::callbacks::AbiCallbacks>::Sample;
    type Liveliness =
        <wz_capi_port::PortCallbacks as wz_session_core::callbacks::AbiCallbacks>::Liveliness;
    type Matching =
        <wz_capi_port::PortCallbacks as wz_session_core::callbacks::AbiCallbacks>::Matching;
    type Queryable =
        <wz_capi_port::PortCallbacks as wz_session_core::callbacks::AbiCallbacks>::Queryable;
    type Reply = <wz_capi_port::PortCallbacks as wz_session_core::callbacks::AbiCallbacks>::Reply;
    type DeclWatch =
        <wz_capi_port::PortCallbacks as wz_session_core::callbacks::AbiCallbacks>::DeclWatch;
}

#[cfg(all(feature = "connectivity", feature = "time-base"))]
impl wz_capi_port::EngineCallbacks for HoldCallbacks {
    type Places = HoldPlaces;
    type FaceListeners = ();
}

/// A session lets go of its hold of the time base its clock reads, the watch it makes of the hold
/// of its config (`OpenAsks::clock_moves`), after every other part of its state, the ABI's
/// places, its last, among them: a part may hold a copy of the clock, which reads the program's
/// time only while a hold of it stands. The config's hold is the only one the test leaves, so the
/// program's drop runs as the session's watch goes. Turned red by a drop of the state that lets
/// the watch go with the config, in the engine's half, dropped first, by an open that leaves the
/// hold in the config beside the watch, or by a watch kept past the parts
/// (`open::let_go_state`).
#[cfg(all(feature = "connectivity", feature = "time-base"))]
#[test]
fn a_sessions_hold_of_its_time_base_goes_after_every_part_of_its_state() {
    let router = Router::start(CatchAll::None);
    // SAFETY: the time base reads no context, and its storage is never taken back.
    let time_base = unsafe {
        wz_node_time::time_base::over_calls(
            Box::leak(Box::new(wz_node_time::time_base::TimeBaseStorage::new())),
            core::ptr::null_mut(),
            time_stands,
            Some(time_base_dropped),
        )
    }
    .expect("a storage of its own");
    let engine = Session::<HostLinks, host::Clock, HoldCallbacks>::open_made_in(
        host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
        host::Clock,
        host::Entropy,
        config(&router).asking(|asks| crate::OpenAsks {
            clock_moves: Some(time_base),
            ..asks
        }),
        wz_session_core::policy::SessionPolicy::defaults(),
        crate::OpenKeyIds::none(),
        crate::arena::OpenStorage {
            memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
            plan: crate::arena::PlanFrom::config(),
        },
    )
    .expect("the session opens");
    // What the session's close wrote.
    let drops = || {
        HOLD_DROPS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    };
    assert!(drops().is_empty(), "nothing goes while the session stands");

    drop(engine);
    let deadline = Instant::now() + Duration::from_secs(10);
    while drops().len() < 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(drops(), ["places", "word"]);
}

/// The C handle's drive is the engine's own allocation, held by value: the engine it hands out is
/// the one it holds, and letting go of it closes the session while the engine itself lives on in
/// the other holders, as an entity declared on a session that is dropped finds it closed.
#[test]
fn a_drive_is_the_engines_own_allocation_and_its_drop_closes_the_session() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let drive: crate::CoopDrive<HostLinks, host::Clock> = Engine::into_drive(engine.clone());
    assert!(
        core::ptr::addr_eq(
            EngineHold::as_ptr(&drive.engine()),
            EngineHold::as_ptr(&engine)
        ),
        "the drive hands out the engine it holds, no copy of it"
    );
    assert!(!drive.is_closed());
    drop(drive);
    assert!(
        SessionDrive::is_closed(&*engine),
        "the handle's drop closes the session"
    );
}

/// A peer that was told an id names it. A zenoh router sends a subscriber the samples it routes
/// to it by the key expression the subscriber declared to it (the receiver's id space, `M=0`),
/// not by the literal, and a session that cannot resolve the id drops the sample: the engine
/// heard nothing through a router for want of this, while a peer that names its own aliases (the
/// sender's space) was heard all along. The id is one the session declared, and the key it
/// resolves to is what that declaration says.
///
/// The CONTROL is the literal key, which the same subscriber hears: a drop is then the id's, and
/// not the subscription's.
#[test]
#[cfg(feature = "push")]
fn a_sample_naming_an_id_the_session_declared_is_resolved_and_delivered() {
    let router = Router::start(CatchAll::Held);
    let engine = open(&router);

    let id = crate::tests::held_mapping(
        &engine
            .acquire_keyexpr("demo/named")
            .expect("a key expression the link takes"),
    );
    let seen = Arc::new(Mutex::new(Vec::<(String, Vec<u8>)>::new()));
    let record = seen.clone();
    let declares_before = router.seen(|s| s.declares);
    engine
        .declare_entity_on_wire(
            "demo/named",
            WireKey::aliased(id, None),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                let record = record.clone();
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    record
                        .lock()
                        .unwrap()
                        .push((sample.keyexpr.to_string(), sample.payload.to_vec()));
                })
            }),
        )
        .expect("the session declares the subscriber");
    until(&engine, "the router to see the declarations", || {
        router.seen(|s| s.declares) > declares_before
    });

    router.send(Command::Push("demo/named", b"by the literal"));
    until(&engine, "the literal push", || {
        seen.lock().unwrap().len() == 1
    });

    router.send(Command::PushReceiverAlias(id, b"by the id"));
    until(&engine, "the push naming the declared id", || {
        seen.lock().unwrap().len() == 2
    });
    assert_eq!(
        *seen.lock().unwrap(),
        vec![
            ("demo/named".to_owned(), b"by the literal".to_vec()),
            ("demo/named".to_owned(), b"by the id".to_vec()),
        ],
        "the id resolves to the key the session declared for it"
    );
    SessionDrive::close(&*engine);
}

/// A session waiting to dial again sleeps until the dial is due, at most the idle wait at a
/// time, instead of stepping a session that has no link.
#[test]
fn a_session_waiting_to_dial_again_sleeps() {
    let router = Router::start(CatchAll::None);
    let engine = open_with(config(&router).with(|config| CoopConfig {
        redial_ms: core::num::NonZeroU64::new(10_000),
        open_timeout_ms: 100,
        ..config
    }));
    router.send(Command::Close);
    drop(router);
    until(&engine, "the link to be lost", || {
        engine.peer_identities().is_empty()
    });
    // The dial made at the loss fails within its handshake deadline; the next is ten seconds
    // away.
    let _ = reads_in(&engine, Duration::from_millis(300));
    let reads = reads_in(&engine, Duration::from_millis(600));
    assert!(
        reads <= 8,
        "a session waiting to dial sleeps up to 100 ms at a time; 600 ms took {reads} reads"
    );
    assert!(!SessionDrive::is_closed(&*engine));
}

/// A session that redials none ends with its link, and reads as closed from then on.
#[test]
fn a_session_that_redials_none_ends_with_its_link() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    router.send(Command::Close);
    drop(router);
    until(&engine, "the session to end", || {
        SessionDrive::is_closed(&*engine)
    });
    assert!(SessionDrive::read(&*engine, false).is_err());
}

/// The redeclare door: an open session tells the peer of its one link everything it holds again
/// and answers the count of links, and a closed one answers that it is closed.
#[test]
fn a_session_redeclares_over_each_link_that_is_up_and_a_closed_one_refuses() {
    use wz_capi_port::RedeclareRefusal;
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    assert_eq!(
        wz_capi_port::SessionApi::redeclare(&*engine),
        Ok(1),
        "the dial link"
    );
    router.send(Command::Close);
    drop(router);
    until(&engine, "the session to end", || {
        SessionDrive::is_closed(&*engine)
    });
    assert_eq!(
        wz_capi_port::SessionApi::redeclare(&*engine),
        Err(RedeclareRefusal::Closed)
    );
}

/// The redeclare of one entity: an open session tells the peer of its one link the subscriber's
/// declaration again, under the id it was declared with, and answers the count of links; an
/// undeclared subscriber is refused by name and a closed session as closed. CONTROL: the first
/// declaration the router reads. Turned red by a redeclare that tells nothing
/// (`Replays::reannounce`), one under another id, or one that tells a retracted row.
#[test]
fn a_subscriber_redeclared_alone_is_told_again_under_its_id() {
    use wz_capi_port::RedeclareRefusal;
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let before = router.seen(|s| s.subscribers.len());
    let declared = engine
        .declare_entity_on_wire(
            "demo/again",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("the session declares the subscriber");
    until(&engine, "CONTROL: the declaration", || {
        router.seen(|s| s.subscribers.len() == before + 1)
    });
    assert_eq!(
        wz_capi_port::SessionApi::redeclare_entity(&*engine, declared.id),
        Ok(1),
        "the dial link"
    );
    until(&engine, "the declaration told again", || {
        router.seen(|s| s.subscribers.len() == before + 2)
    });
    let ids = router.seen(|s| s.subscribers[before..].to_vec());
    assert_eq!(
        ids[0], ids[1],
        "told again under the id it was declared with"
    );
    engine.undeclare_entity(declared.id);
    assert_eq!(
        wz_capi_port::SessionApi::redeclare_entity(&*engine, declared.id),
        Err(RedeclareRefusal::Undeclared)
    );
    router.send(Command::Close);
    drop(router);
    until(&engine, "the session to end", || {
        SessionDrive::is_closed(&*engine)
    });
    assert_eq!(
        wz_capi_port::SessionApi::redeclare_entity(&*engine, declared.id),
        Err(RedeclareRefusal::Closed)
    );
}

/// `zid-derivation = address-ports`: the zid is the first listen endpoint's own address, the
/// lowest tcp and udp ports and the eight bytes the source gives, in the wire form; a session
/// whose listeners name no address of the node is refused with the reason, and a source that
/// fails is the entropy refusal a random zid gets.
#[test]
fn a_derived_zid_is_the_listeners_address_and_ports_then_the_sources_bytes() {
    use crate::engine::derived_zid;
    use crate::OpenError;
    use wz_session_core::entropy::{EntropySource, EntropyUnavailable};
    use wz_session_core::zid_derivation::ZidDerivationError;

    struct Seeded(u8);
    impl EntropySource for Seeded {
        fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            for byte in buf.iter_mut() {
                *byte = self.0;
                self.0 = self.0.wrapping_add(1);
            }
            Ok(())
        }
    }
    struct Failing;
    impl EntropySource for Failing {
        fn try_fill_bytes(&mut self, _buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            Err(EntropyUnavailable)
        }
    }

    let listen = std::vec![
        "udp/10.77.0.5:28001".to_string(),
        "tcp/10.77.0.5:28000".to_string(),
    ];
    let listens = |each: &mut dyn FnMut(&str)| listen.iter().for_each(|text| each(text));
    let zid = derived_zid(listens, None, &mut Seeded(0x31)).expect("a listener names the node");
    let expected: [u8; 16] = [
        10, 77, 0, 5, 0x60, 0x6D, 0x61, 0x6D, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38,
    ];
    assert_eq!(zid.to_vec(), expected.to_vec());
    assert_eq!(
        derived_zid(|each| each("tcp/0.0.0.0:28000"), None, &mut Seeded(1)),
        Err(OpenError::ZidDerivation(ZidDerivationError::NoAddress))
    );
    assert_eq!(
        derived_zid(listens, None, &mut Failing),
        Err(OpenError::EntropyUnavailable)
    );

    // A node that only dials has no listener: the address its config states heads the zid, both
    // port fields are 0, as the address-ports rule writes them for a node with no listener of
    // either protocol, and the source's bytes follow.
    let zid = derived_zid(|_| (), Some([127, 0, 0, 1]), &mut Seeded(0x31))
        .expect("the stated address names the node");
    let expected: [u8; 16] = [
        127, 0, 0, 1, 0, 0, 0, 0, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38,
    ];
    assert_eq!(zid.to_vec(), expected.to_vec());
    // The stated address heads the zid over a listener's, whose ports follow it.
    let zid = derived_zid(listens, Some([192, 0, 2, 7]), &mut Seeded(0x31))
        .expect("the stated address names the node");
    let expected: [u8; 16] = [
        192, 0, 2, 7, 0x60, 0x6D, 0x61, 0x6D, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38,
    ];
    assert_eq!(zid.to_vec(), expected.to_vec());
    assert_eq!(
        derived_zid(|_| (), None, &mut Seeded(1)),
        Err(OpenError::ZidDerivation(ZidDerivationError::NoAddress)),
        "a node that only dials and states no address"
    );
}

/// A session that only dials, under `zid-derivation = address-ports`, opens on the zid its
/// config's own address heads, its port fields 0; the same config without the address is refused
/// with the reason before anything is dialled.
#[test]
fn a_session_that_only_dials_opens_on_the_zid_its_stated_address_heads() {
    use crate::arena::{AllocatorMemory, AnyMemory};
    use crate::{OpenError, OpenKeyIds};
    use wz_session_core::policy::{SessionPolicy, ZidDerivation};
    use wz_session_core::zid_derivation::ZidDerivationError;

    let mut policy = SessionPolicy::defaults();
    if policy
        .select_zid_derivation(ZidDerivation::AddressPorts)
        .is_err()
    {
        // A build whose domain of the policy leaves the value out derives no zid at all.
        return;
    }
    let open = |config: Stated| {
        Engine::open_made_in(
            host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
            host::Clock,
            host::Entropy,
            config,
            policy,
            OpenKeyIds::none(),
            crate::arena::OpenStorage {
                memory: AnyMemory::of(&AllocatorMemory),
                plan: crate::arena::PlanFrom::config(),
            },
        )
    };
    let router = Router::start(CatchAll::None);
    let engine = open(config(&router).asking(|asks| crate::OpenAsks {
        zid: None,
        owned_address: Some([127, 0, 0, 1]),
        ..asks
    }))
    .expect("the session opens");
    assert_eq!(
        &wz_capi_port::SessionApi::zid(&*engine)[..8],
        &[127, 0, 0, 1, 0, 0, 0, 0],
        "the stated address, then no listener's ports"
    );
    SessionDrive::close(&*engine);
    let refused = open(config(&router).asking(|asks| crate::OpenAsks { zid: None, ..asks })).err();
    assert_eq!(
        refused,
        Some(OpenError::ZidDerivation(ZidDerivationError::NoAddress))
    );
}

/// A session whose source gives nothing opens no link: its config states its zid, so the first
/// draw is the cookie key of the dial's handshake, and the open is refused with the entropy
/// refusal. Turned red by a start of a link that dials on without a key, or that names the
/// refusal otherwise. The key is the stateless acceptor's (`accept-cookie`), whose twin without
/// it is `an_open_whose_source_gives_nothing_opens_where_no_cookie_key_is_drawn`.
#[cfg(feature = "accept-cookie")]
#[test]
fn an_open_whose_source_gives_no_cookie_key_is_refused_with_the_entropy_refusal() {
    use crate::OpenError;
    use wz_session_core::entropy::{EntropySource, EntropyUnavailable};

    struct Dry;
    impl EntropySource for Dry {
        fn try_fill_bytes(&mut self, _buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            Err(EntropyUnavailable)
        }
    }

    impl wz_session_core::entropy::EntropyHolding for Dry {}

    let router = Router::start(CatchAll::None);
    let refused = Session::<_, host::Clock>::open_stated(
        host_links(LOOPBACK, host::TcpDial::DEFAULT)
            .waited_by_owner()
            .drawing::<Dry>(),
        host::Clock,
        Dry,
        config(&router),
    )
    .err();
    assert_eq!(refused, Some(OpenError::EntropyUnavailable));
}

/// A build without the stateless acceptor (`accept-cookie`, off in the zenoh-pico preset) holds
/// each accept itself and mints no cookie, so it draws no cookie key for a dial: a session whose
/// config states its zid and whose source gives nothing opens to the router, as zenoh-pico's
/// acceptor draws nothing for its empty cookie. A build whose open draws the keys of a table a
/// remote's keys index (a router's, a growing group's member index) asks the source at its open
/// and is refused there with the entropy refusal, before anything is dialled. Twin of
/// `an_open_whose_source_gives_no_cookie_key_is_refused_with_the_entropy_refusal`. Turned red by
/// a key drawn for each attempt in a build that signs nothing with it (`CookieKey::draw`), or
/// by an open that draws a table's keys where no table hashes under them.
#[cfg(not(feature = "accept-cookie"))]
#[test]
fn an_open_whose_source_gives_nothing_opens_where_no_cookie_key_is_drawn() {
    use wz_session_core::entropy::{EntropySource, EntropyUnavailable};

    struct Dry;
    impl EntropySource for Dry {
        fn try_fill_bytes(&mut self, _buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            Err(EntropyUnavailable)
        }
    }

    impl wz_session_core::entropy::EntropyHolding for Dry {}

    let router = Router::start(CatchAll::None);
    let opened = Session::<_, host::Clock>::open_stated(
        host_links(LOOPBACK, host::TcpDial::DEFAULT)
            .waited_by_owner()
            .drawing::<Dry>(),
        host::Clock,
        Dry,
        config(&router),
    );
    if cfg!(any(
        feature = "router",
        all(feature = "group", feature = "grow-with-peers")
    )) {
        assert_eq!(
            opened.err(),
            Some(crate::OpenError::EntropyUnavailable),
            "an open that draws its tables' keys is refused by a source that gives none"
        );
    } else {
        assert!(
            opened.is_ok(),
            "a dial that draws no cookie key opens: {:?}",
            opened.err()
        );
    }
}

/// The cookie key a build with Mbed TLS draws builds its MACs on that library's SHA-256, and they
/// are the MACs a key of the same bytes built on `sha2`'s makes: the cookie a session mints and
/// checks is HMAC-SHA256 whichever compression the build links. Turned red by a channel hash that
/// is not SHA-256 over its two parts joined.
#[cfg(feature = "tls-mbedtls")]
#[test]
fn a_cookie_key_on_the_channels_sha256_macs_as_one_on_sha2s() {
    use wz_session_core::entropy::{EntropySource, EntropyUnavailable};
    use wz_session_core::signing_key::{cookie_payload_tag, cookie_payload_tag_verify};

    struct Fills(u8);
    impl EntropySource for Fills {
        fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            buf.fill(self.0);
            Ok(())
        }
    }

    let channel = SigningKey::from_entropy_hashed_by(&mut Fills(0x0b), crate::tls::sha256_two)
        .expect("a filled draw");
    let soft = SigningKey::from_entropy(&mut Fills(0x0b)).expect("a filled draw");
    for payload in [&b""[..], &b"probe"[..], &[0xa5; 200][..]] {
        let tag = cookie_payload_tag(&channel, payload);
        assert_eq!(tag, cookie_payload_tag(&soft, payload));
        assert!(cookie_payload_tag_verify(&channel, payload, &tag));
    }
}

/// The open's refusals of memory are the arena's, each the value its step answered: `asked` bytes
/// past none left and the heap's refusal of `bytes`; and the `?` that returns one makes it the
/// open's refusal of its arena, whatever the arena's refusal is. Turned red by a maker that builds
/// a refusal of another class or size than the step's, or by a conversion that answers the arena's
/// refusal as another of the open's or changes it on the way.
#[test]
fn the_opens_refusals_of_memory_are_the_values_its_steps_answered() {
    use crate::arena::ArenaRefused;
    use crate::engine::heap_refused;
    use crate::OpenError;
    use wz_session_core::bounded::LendRefused;

    assert_eq!(heap_refused(40), ArenaRefused::NoMemory { bytes: 40 });
    let over = ArenaRefused::Lend(LendRefused::OverCeiling {
        rows: 3,
        ceiling: 2,
    });
    for refused in [over, heap_refused(40), ArenaRefused::TooLarge] {
        assert_eq!(OpenError::from(refused), OpenError::Arena(refused));
    }
}

/// A drawn zid is the source's sixteen bytes up to the last non-zero one, and sixteen zero bytes
/// are the refusal of a source that gave none. Turned red by a draw of zero bytes refused as
/// anything but the entropy refusal.
#[test]
fn a_drawn_zid_is_trimmed_and_a_draw_of_zero_bytes_is_the_entropy_refusal() {
    use crate::engine::fresh_zid;
    use crate::OpenError;
    use wz_session_core::entropy::{EntropySource, EntropyUnavailable};

    struct Gives([u8; 16]);
    impl EntropySource for Gives {
        fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            for (byte, given) in buf.iter_mut().zip(self.0) {
                *byte = given;
            }
            Ok(())
        }
    }

    let mut inner_zero = [0u8; 16];
    inner_zero[0] = 0x11;
    inner_zero[2] = 0x22;
    assert_eq!(
        fresh_zid(&mut Gives(inner_zero)).map(|zid| zid.to_vec()),
        Ok(std::vec![0x11, 0, 0x22])
    );
    assert_eq!(
        fresh_zid(&mut Gives([0x33; 16])).map(|zid| zid.to_vec()),
        Ok(std::vec![0x33; 16])
    );
    assert_eq!(
        fresh_zid(&mut Gives([0; 16])),
        Err(OpenError::EntropyUnavailable)
    );
}

/// A build without the key-wire forms names a key as upstream does and no other way: a session
/// opened under any other key-wire form is refused before it dials, and `declared` opens on as
/// before (and fails here for the endpoint the config does not name).
#[cfg(not(feature = "key-wire-forms"))]
#[test]
fn a_key_wire_form_but_declared_is_refused_in_a_build_without_the_forms() {
    use crate::{KeyWireFormRefused, OpenError};
    use wz_session_core::policy::{KeyWireForm, SessionPolicy};

    let open = |form: KeyWireForm| {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_key_wire_form(form)
            .expect("a host build allows every value of the key-wire form");
        Engine::open_stated_under(
            host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
            host::Clock,
            host::Entropy,
            client_config(),
            policy,
        )
        .err()
    };
    for form in [
        KeyWireForm::Shared,
        KeyWireForm::Literal,
        KeyWireForm::OnUse,
    ] {
        assert_eq!(
            open(form),
            Some(OpenError::KeyWireForm(KeyWireFormRefused::NotInBuild))
        );
    }
    assert_eq!(open(KeyWireForm::Declared), Some(OpenError::NoEndpoint));
}

/// A build without the shared key ids opens a session that leaves the key expressions out of its
/// liveliness interests as it opens one that asks for them: each goes on (and fails here for the
/// endpoint the config does not name). Turned red by an open that refuses `omit` where no link
/// names keys by a dictionary.
#[cfg(not(feature = "shared-key-ids"))]
#[test]
fn omitting_the_key_expressions_opens_in_a_build_without_shared_key_ids() {
    use crate::OpenError;
    use wz_session_core::policy::{LivelinessInterestKeyexprs, SessionPolicy};

    let open = |keyexprs: LivelinessInterestKeyexprs| {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_liveliness_interest_keyexprs(keyexprs)
            .expect("a host build allows every value");
        Engine::open_stated_under(
            host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
            host::Clock,
            host::Entropy,
            client_config(),
            policy,
        )
        .err()
    };
    assert_eq!(
        open(LivelinessInterestKeyexprs::Omit),
        Some(OpenError::NoEndpoint)
    );
    assert_eq!(
        open(LivelinessInterestKeyexprs::Ask),
        Some(OpenError::NoEndpoint),
        "CONTROL: ask"
    );
}

/// A build of the key-wire forms without `keyexpr-declare-on-use` refuses `on-use` by name, for
/// the session and for an endpoint, before it dials; `literal` opens on (and fails here for the
/// endpoint the config does not name). Turned red by an engine that opens under a form whose
/// declarations it would tell every link at once.
#[cfg(all(feature = "key-wire-forms", not(feature = "keyexpr-declare-on-use")))]
#[test]
fn on_use_is_refused_in_a_build_of_the_forms_without_it() {
    use crate::{KeyWireFormRefused, OpenError, OpenKeyIds};
    use wz_session_core::policy::{KeyWireForm, SessionPolicy};
    use wz_session_core::shared_key_ids::KeyIdsAtOpen;

    let open = |form: KeyWireForm, endpoint: Option<KeyWireForm>| {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_key_wire_form(form)
            .expect("a host build allows every value of the key-wire form");
        let mut at_open = KeyIdsAtOpen::default();
        if let Some(stated) = endpoint {
            at_open
                .set_link("tcp/127.0.0.1:7447", stated)
                .expect("the heap has room");
        }
        Engine::open_made_in(
            host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
            host::Clock,
            host::Entropy,
            client_config(),
            policy,
            OpenKeyIds::new(at_open),
            crate::arena::OpenStorage {
                memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
                plan: crate::arena::PlanFrom::config(),
            },
        )
        .err()
    };
    let refused = Some(OpenError::KeyWireForm(KeyWireFormRefused::NotInBuild));
    assert_eq!(
        open(KeyWireForm::OnUse, None),
        refused,
        "the session's form"
    );
    assert_eq!(
        open(KeyWireForm::Declared, Some(KeyWireForm::OnUse)),
        refused,
        "an endpoint's form"
    );
    assert_eq!(
        open(KeyWireForm::Literal, Some(KeyWireForm::Literal)),
        Some(OpenError::NoEndpoint),
        "CONTROL: a form the build carries"
    );
}

/// A width of sequence numbers the build's `sn-resolution` domain leaves out is refused at the
/// open, before anything is reserved or dialled, and a width it holds goes on to the endpoints.
#[test]
fn a_width_outside_the_sn_resolution_domain_is_refused_at_the_open() {
    use crate::OpenError;
    use wz_session_core::policy::SnResolution;
    use wz_session_core::policy_binding::{OutsideDomain, PolicyValue};

    for width in SnResolution::WIDTHS {
        let mut config = client_config();
        config.sn_resolution = width;
        let refused = Engine::open_stated(
            host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
            host::Clock,
            host::Entropy,
            config,
        )
        .err();
        let want = if <SnResolution as PolicyValue>::DOMAIN.contains(width) {
            OpenError::NoEndpoint
        } else {
            OpenError::SnResolution(OutsideDomain { value: width })
        };
        assert_eq!(refused, Some(want), "{}", width.id());
    }
}

/// Keepalives too few to keep the lease under the session's pace are refused at the open, before
/// anything is reserved or dialled: two in a lease under `tick`, whose line may be silent for two
/// intervals. Three go on to the endpoints, and under `after-last-send` so does one, as zenoh's
/// configuration admits. Turned red by an open that judges no count (`admit_keep_alives`), or
/// judges it whatever the pace.
#[test]
fn keepalives_a_tick_spends_the_lease_with_are_refused_at_the_open() {
    use crate::OpenError;
    use wz_session_core::policy::{KeepAlivePace, SessionPolicy};

    let open = |pace, per_lease| {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_keep_alive_pace(pace)
            .expect("a pace this build holds");
        let mut config = client_config();
        config.keep_alive = KeepAliveConf::new(per_lease);
        Engine::open_stated_under(
            host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
            host::Clock,
            host::Entropy,
            config,
            policy,
        )
        .err()
    };
    for per_lease in [0, 1, 2] {
        assert_eq!(
            open(KeepAlivePace::Tick, per_lease),
            Some(OpenError::LeaseSpentSilent { per_lease })
        );
    }
    assert_eq!(open(KeepAlivePace::Tick, 3), Some(OpenError::NoEndpoint));
    if cfg!(feature = "keep-alive-after-send") {
        assert_eq!(
            open(KeepAlivePace::AfterLastSend, 1),
            Some(OpenError::NoEndpoint)
        );
    }
}

/// A group that keeps itself alive by zenoh-pico's rule is judged by the session's
/// `PICO_KEEPALIVES_PER_LEASE`, which its links are not: two under `tick` are refused at the open,
/// before the group is looked at, whether or not the build has groups. The CONTROLs are three, and
/// two of a group of zenoh's rule, which sends no keepalive of its own. Turned red by a group left
/// unjudged, or judged whatever its rule.
#[test]
fn a_group_whose_keepalives_a_tick_spends_the_lease_with_is_refused_at_the_open() {
    use crate::OpenError;
    use wz_capi_port::group::{GroupDeclarations, GroupJoin, GroupProfile};
    use wz_session_core::multicast_params::GroupJoinRule;
    use wz_session_core::policy::{KeepAlivePace, SessionPolicy, SnResolution};
    use wz_session_core::policy_binding::PolicyValue;

    for (rule, per_lease, refused) in [
        (GroupJoinRule::Pico, 2, true),
        (GroupJoinRule::Pico, 3, false),
        (GroupJoinRule::Zenoh, 2, false),
    ] {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_keep_alive_pace(KeepAlivePace::Tick)
            .expect("every build holds the tick");
        let mut config = client_config().joining(vec![GroupJoin {
            endpoint: A_GROUP.to_owned(),
            profile: GroupProfile {
                lease_ms: 10_000,
                join_interval_ms: 2_500,
                max_sessions: None,
                seq_num_res: SnResolution::DEFAULT,
                req_id_res: 0x02,
                batch_size: 2_048,
                is_qos: false,
                compression: false,
            },
            is_shm: false,
            declarations: GroupDeclarations::Entities,
            slot: wz_session_core::link_restriction::LinkSlot::group(0),
            loopback: None,
        }]);
        config.keep_alive = KeepAliveConf::new(4);
        // A build that holds one rule, or its own count alone, has no such session to open.
        if policy.select_group_join_rule(rule).is_err()
            || config
                .limits
                .select_pico_keepalives_per_lease(per_lease)
                .is_err()
        {
            continue;
        }
        let answer = Engine::open_stated_under(
            host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
            host::Clock,
            host::Entropy,
            config,
            policy,
        )
        .err();
        assert_eq!(
            matches!(answer, Some(OpenError::LeaseSpentSilent { per_lease: 2 })),
            refused,
            "{per_lease} of {rule:?}: {answer:?}"
        );
    }
}

/// A group whose width of sequence numbers the build's `sn-resolution` domain leaves out is
/// refused at the open with that width, before the group is looked at, whether or not the build
/// has groups; a width the domain holds is not refused for its width.
#[test]
fn a_group_of_a_width_outside_the_sn_resolution_domain_is_refused_at_the_open() {
    use crate::OpenError;
    use wz_capi_port::group::{GroupDeclarations, GroupJoin, GroupProfile};
    use wz_session_core::policy::SnResolution;
    use wz_session_core::policy_binding::{OutsideDomain, PolicyValue};

    for width in SnResolution::WIDTHS {
        let refused = Engine::open_stated(
            host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
            host::Clock,
            host::Entropy,
            client_config()
                .with(|config| CoopConfig { ..config })
                .joining(vec![GroupJoin {
                    endpoint: A_GROUP.to_owned(),
                    profile: GroupProfile {
                        lease_ms: 10_000,
                        join_interval_ms: 2_500,
                        max_sessions: None,
                        seq_num_res: width,
                        req_id_res: 0x02,
                        batch_size: 2_048,
                        is_qos: false,
                        compression: false,
                    },
                    is_shm: false,
                    declarations: GroupDeclarations::Entities,
                    slot: wz_session_core::link_restriction::LinkSlot::group(0),
                    loopback: None,
                }]),
        )
        .err();
        if <SnResolution as PolicyValue>::DOMAIN.contains(width) {
            assert!(
                !matches!(refused, Some(OpenError::SnResolution(_))),
                "{}: a held width is not refused for its width",
                width.id()
            );
        } else {
            assert_eq!(
                refused,
                Some(OpenError::SnResolution(OutsideDomain { value: width })),
                "{}",
                width.id()
            );
        }
    }
}

/// A build without groups refuses a session that names one by name, before it dials anything,
/// and opens no group instead of it: the session would be missing the group it was told to join.
/// The refusal names the group by its row of the config, and reads as its text through the config.
#[cfg(not(feature = "group"))]
#[test]
fn a_build_without_groups_refuses_a_session_that_joins_one() {
    use crate::{EndpointAt, EndpointRefusal, OpenError, Refusal};
    use wz_capi_port::group::{GroupDeclarations, GroupJoin, GroupProfile};

    let joining = || {
        client_config()
            .with(|config| CoopConfig { ..config })
            .joining(vec![GroupJoin {
                endpoint: A_GROUP.to_owned(),
                profile: GroupProfile {
                    lease_ms: 10_000,
                    join_interval_ms: 2_500,
                    max_sessions: None,
                    seq_num_res: wz_session_core::policy::SnResolution::Bits32,
                    req_id_res: 0x02,
                    batch_size: 2_048,
                    is_qos: false,
                    compression: false,
                },
                is_shm: false,
                declarations: GroupDeclarations::Entities,
                slot: wz_session_core::link_restriction::LinkSlot::group(0),
                loopback: None,
            }])
    };
    let refused = Engine::open_stated(
        host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
        host::Clock,
        host::Entropy,
        joining(),
    )
    .err();
    assert_eq!(
        refused,
        Some(OpenError::Group(EndpointRefusal::new(
            EndpointAt::Group(0),
            Refusal::GroupsNotBuilt,
        )))
    );
    assert_eq!(
        read_through(&joining(), refused.as_ref()),
        "udp/239.7.7.7:7447#iface=lan7: joining a group is not built"
    );
}

/// A refusal is a value, and reads as the endpoint and the reason only when a program prints it:
/// read with its endpoint's text, as the text and then the reason, one that names no endpoint as
/// the reason alone, and the reasons that carry another's refusal as it; printed alone, it names
/// the endpoint by its row of the config. Turned red by a reading that changes a byte of the text
/// a refusal read as when it held the text, or cuts the text inside a character.
#[test]
fn an_endpoint_refusal_reads_as_its_endpoint_and_its_reason() {
    use crate::{EndpointAt, EndpointRefusal, Refusal};
    use wz_session_core::transport_refusal::DialRefused;
    use wz_session_core::transport_refusal::LinkOpenError;

    let refusal = |endpoint: &str, why| {
        EndpointRefusal::new(EndpointAt::Dial(0), why)
            .reads_as(endpoint)
            .to_string()
    };
    assert_eq!(
        refusal("udp/239.7.7.7:7447", Refusal::GroupsNotBuilt),
        "udp/239.7.7.7:7447: joining a group is not built"
    );
    assert_eq!(
        refusal("tcp/127.0.0.1:7447", Refusal::ListeningNotBuilt),
        "tcp/127.0.0.1:7447: listening is not built"
    );
    assert_eq!(
        refusal("tcp/127.0.0.1:7447", Refusal::NoAnswerInTime),
        "tcp/127.0.0.1:7447: no answer in time"
    );
    assert_eq!(
        refusal("tcp/127.0.0.1:7447", Refusal::Link(LinkOpenError::Refused)),
        "tcp/127.0.0.1:7447: Refused"
    );
    assert_eq!(
        refusal("foo/bar", Refusal::Locator(DialRefused::Unsupported)),
        "foo/bar: Unsupported"
    );
    assert_eq!(
        refusal(
            "tcp/127.0.0.1:7447",
            Refusal::HandshakeClosed(CloseReason::Generic)
        ),
        "tcp/127.0.0.1:7447: the handshake ended: Generic"
    );
    assert_eq!(refusal("", Refusal::LinkLost), "the link was lost");
    assert_eq!(
        refusal("tcp/127.0.0.1:7447", Refusal::TextTooLong),
        format!("tcp/127.0.0.1:7447: {}", text_too_long())
    );
    // A text longer than a row reads as the whole characters that fit in one, and no more.
    let long = format!(
        "tcp/{}",
        "\u{e9}".repeat(wz_session_core::caps::MAX_LOCATOR_LEN)
    );
    let read = refusal(&long, Refusal::TextTooLong);
    let kept = read
        .strip_suffix(text_too_long().as_str())
        .and_then(|read| read.strip_suffix(": "))
        .expect("the text, then why");
    assert!(long.starts_with(kept), "a cut at a character's end");
    assert!(kept.len() <= wz_session_core::caps::MAX_LOCATOR_LEN);
    assert!(
        kept.len() + 2 > wz_session_core::caps::MAX_LOCATOR_LEN,
        "every whole character that fits is kept"
    );
    assert_eq!(
        EndpointRefusal::new(EndpointAt::Listen(1), Refusal::ListeningNotBuilt).to_string(),
        "endpoint 1 to listen on: listening is not built"
    );
}

/// A dial refused before any link is made names its endpoint and its cause: a text that names no
/// address the build reads, and no host either, is refused by the locator, a protocol the links do
/// not carry by the links. Under the `dial-address-reader` policy off, the default, an address is
/// the host's resolver's to read, so the text refused is one that names no port, which no resolver
/// is asked about. The
/// endpoint is named by its row, and reads through the config as its text did. Turned red by a
/// refusal that names the other cause, another row, or reads as another text.
#[test]
fn a_dial_refused_at_once_names_its_endpoint_and_its_cause() {
    use crate::{EndpointAt, EndpointRefusal, OpenError, Refusal};
    use wz_session_core::transport_refusal::DialRefused;
    use wz_session_core::transport_refusal::LinkOpenError;

    let unread = "tcp/127.0.0.1:0";
    for (endpoint, why, read) in [
        (
            unread,
            Refusal::Locator(DialRefused::BadAddress),
            format!("{unread}: BadAddress"),
        ),
        (
            "tls/127.0.0.1:7447",
            Refusal::Link(LinkOpenError::Unsupported),
            "tls/127.0.0.1:7447: Unsupported".to_owned(),
        ),
    ] {
        let dialling = || client_config().dial([endpoint]);
        let refused = open_with_result(dialling());
        assert_eq!(
            refused,
            Some(OpenError::Unreachable(EndpointRefusal::new(
                EndpointAt::Dial(0),
                why
            ))),
            "{endpoint}"
        );
        assert_eq!(read_through(&dialling(), refused.as_ref()), read);
    }
}

/// A build that listens without the udp listener (`listen` without `udp-listen`, as the zenoh-pico
/// preset builds a peer) refuses a `udp/` endpoint to listen on by name, as a scheme its links do
/// not carry: zenoh-pico's POSIX link has no such listener either. The CONTROL is a `tcp/` endpoint
/// in the same build, which opens. Turned red by a udp port bound in such a build, or by a refusal
/// that loses the endpoint or its cause.
#[cfg(all(feature = "listen", not(feature = "udp-listen")))]
#[test]
fn a_build_without_the_udp_listener_refuses_a_udp_endpoint_to_listen_on() {
    use crate::{EndpointAt, EndpointRefusal, OpenError, Refusal};
    use wz_session_core::transport_refusal::LinkOpenError;

    let listening_on = |endpoint: &str| {
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .listen(vec![endpoint.to_owned()])
    };
    let udp = "udp/127.0.0.1:0";
    let refused = open_with_result(listening_on(udp));
    assert_eq!(
        refused,
        Some(OpenError::Listen(EndpointRefusal::new(
            EndpointAt::Listen(0),
            Refusal::Link(LinkOpenError::Unsupported)
        )))
    );
    assert_eq!(
        read_through(&listening_on(udp), refused.as_ref()),
        "udp/127.0.0.1:0: Unsupported"
    );
    assert_eq!(
        open_with_result(listening_on("tcp/127.0.0.1:0")),
        None,
        "CONTROL: a tcp/ endpoint opens"
    );
}

/// The open writes each endpoint's text into a row of the session's arena: one longer than a row
/// is refused by name, an endpoint to dial as unreachable and one to listen on as a port not
/// listened on, and more endpoints than the build's rows refuse the arena. A face attached after
/// the open keeps its endpoint's text in a row's length too, and one longer is refused before any
/// dial, named as one the program named apart. Each refusal reads, through the config or the text
/// the program named, as the text cut to a row and its reason. The CONTROL is the open of the same
/// config with a text that fits.
#[test]
fn an_endpoint_text_longer_than_a_row_is_refused_by_name() {
    use crate::arena::ArenaRefused;
    use crate::{EndpointAt, EndpointRefusal, OpenError, Refusal};
    use wz_session_core::caps::{MAX_LOCATOR_LEN, MAX_STATIC_CONNECT};

    let router = Router::start(CatchAll::None);
    let long = format!("tcp/127.0.0.1:{}", "7".repeat(MAX_LOCATOR_LEN));
    let read = format!("{}: {}", &long[..MAX_LOCATOR_LEN], text_too_long());
    let dialling = || config(&router).dial(vec![long.clone()]);
    let refused = open_with_result(dialling());
    assert_eq!(
        refused,
        Some(OpenError::Unreachable(EndpointRefusal::new(
            EndpointAt::Dial(0),
            Refusal::TextTooLong
        )))
    );
    assert_eq!(read_through(&dialling(), refused.as_ref()), read);
    let listening = || {
        config(&router)
            .with(|config| CoopConfig {
                max_faces: 0,
                accept_pending: 1,
                ..config
            })
            .listen(vec![long.clone()])
    };
    let refused = open_with_result(listening());
    assert_eq!(
        refused,
        Some(OpenError::Listen(EndpointRefusal::new(
            EndpointAt::Listen(0),
            Refusal::TextTooLong
        )))
    );
    assert_eq!(read_through(&listening(), refused.as_ref()), read);
    let refused =
        open_with_result(config(&router).dial(vec![router.endpoint(); MAX_STATIC_CONNECT + 1]));
    assert!(
        matches!(
            refused,
            Some(OpenError::Arena(ArenaRefused::Limit {
                limit: crate::arena::ArenaLimit::MaxStaticConnect,
                ..
            }))
        ),
        "{refused:?}"
    );
    // A face is attached beside the dial role's only in a build that adds faces (`listen`).
    #[cfg(feature = "listen")]
    {
        let engine = open(&router);
        let refused = engine.attach_face(&long).err();
        assert_eq!(
            refused,
            Some(OpenError::Unreachable(EndpointRefusal::new(
                EndpointAt::Named,
                Refusal::TextTooLong
            )))
        );
        let Some(OpenError::Unreachable(why)) = refused else {
            panic!("refused as unreachable");
        };
        assert_eq!(why.reads_as(&long).to_string(), read);
    }
}

/// Why an endpoint longer than the build's bound is refused, as the program reads it: the bound and
/// the limit that raises it.
fn text_too_long() -> String {
    format!(
        "the endpoint is longer than MAX_LOCATOR_LEN ({} bytes): raise the build's \
         MAX_LOCATOR_LEN limit",
        wz_session_core::caps::MAX_LOCATOR_LEN
    )
}

/// What the refusal of an open of `config` reads as when a program prints it: its endpoint's text
/// read from `config`, at the row the refusal names, then why, as the open's caller reads it where
/// it reports it. A refusal that names no endpoint reads as its value; none as an empty text.
fn read_through(config: &Stated, refused: Option<&crate::OpenError>) -> String {
    use crate::OpenError;
    match refused {
        Some(OpenError::Listen(why) | OpenError::Group(why) | OpenError::Unreachable(why)) => {
            why.reads_as(config.endpoint_text(why.endpoint)).to_string()
        }
        Some(other) => format!("{other:?}"),
        None => String::new(),
    }
}

/// What the open of `config` was refused with, `None` when it opened.
fn open_with_result(config: Stated) -> Option<crate::OpenError> {
    Engine::open_stated(
        host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
        host::Clock,
        host::Entropy,
        config,
    )
    .err()
}

/// A dial of a host name reaches an address the host's resolver answers for it: a client that
/// dials `localhost` at the port a TCP listener holds on the loopback address connects to that
/// listener, where a dial that read the name as no address would be refused before any
/// connection. No zenoh node answers on the port, so the open itself ends without a session.
/// Turned red by a name refused at once or dialled at an address its resolver did not answer.
#[test]
fn a_dial_of_a_host_name_connects_to_the_address_it_resolves_to() {
    let listener = std::net::TcpListener::bind(std::net::SocketAddr::from((LOOPBACK, 0)))
        .expect("a free loopback port");
    let port = listener.local_addr().expect("the port it holds").port();
    listener
        .set_nonblocking(true)
        .expect("a listener asked without waiting");
    let refused = open_with_result(
        client_config()
            .with(|config| CoopConfig {
                open_timeout_ms: 500,
                ..config
            })
            .dial(vec![format!("tcp/localhost:{port}")]),
    );
    assert!(refused.is_some(), "no node answers the handshake");
    assert!(
        listener.accept().is_ok(),
        "the dial of the name connected to the listener: {refused:?}"
    );
}

/// An open that fails once its engine is built ends what it began: the port it bound before its
/// dial was refused is let go of, so a listener can bind it again at once. The open is told to
/// fail on an endpoint it does not reach: a listening peer told nothing opens without it, as
/// zenoh-pico's peer does (`a_listening_peer_whose_endpoints_all_refuse_opens_unless_told_to_fail`).
/// Turned red by an open that keeps its listener after the refusal.
#[cfg(feature = "listen")]
#[test]
fn an_open_whose_dial_is_refused_lets_go_of_the_port_it_bound() {
    let free_port = || {
        std::net::TcpListener::bind(std::net::SocketAddr::from((LOOPBACK, 0)))
            .and_then(|taken| taken.local_addr())
            .expect("a free loopback port")
            .port()
    };
    let (bound, dead) = (free_port(), free_port());
    let refused = open_with_result(
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                persistence: crate::OpenPersistence {
                    connect_required: true,
                    ..crate::OpenPersistence::default()
                },
                ..config
            })
            .dial(vec![format!("tcp/127.0.0.1:{dead}")])
            .listen(vec![format!("tcp/127.0.0.1:{bound}")]),
    );
    assert!(
        matches!(refused, Some(crate::OpenError::PartialConnectivity(_))),
        "no node listens on the endpoint it dials, and it redials none: {refused:?}"
    );
    std::net::TcpListener::bind(std::net::SocketAddr::from((LOOPBACK, bound)))
        .expect("the failed open let go of its port");
}

#[cfg(feature = "link-admission")]
mod admission_heap;
// A session's routing namespace on its links, in the simulated world.
#[cfg(all(
    feature = "advanced",
    feature = "ticker",
    feature = "query",
    feature = "liveliness"
))]
mod advanced;
// The doors of a client over the program's transport, called from inside its own send.
#[cfg(all(feature = "app-transport", feature = "push", feature = "declare"))]
mod app_dial;
#[cfg(all(feature = "app-transport", feature = "listen"))]
mod app_listen;
// What a step's report says of the input the program handed in and no step read yet.
#[cfg(all(feature = "app-transport", feature = "listen", feature = "push"))]
mod app_step;
mod arena;
#[cfg(feature = "routing-namespace")]
mod namespace;
// A session's declaration aggregation on its links, in the simulated world.
#[cfg(feature = "open-plan")]
mod aggregation;
// What an open over the host's links on the host's clock reserves.
mod arena_host;
// What a peer of zenoh's configuration document reserves and makes resident on a host.
#[cfg(all(feature = "open-plan", feature = "listen", target_os = "linux"))]
mod peer_open_memory;
// What the links the engine opens on a host do with the buffers their session's arena lends them.
#[cfg(feature = "push")]
mod arena_links;
// What the batches of a link's queue and its receive pool take of the heap where they are its
// pipeline's.
#[cfg(all(feature = "push", wz_link_pipeline))]
mod arena_supply;
// The CPU an open's walk of its config takes, on the host's clock.
mod closure_drops;
#[cfg(feature = "push")]
mod congestion;
#[cfg(feature = "push")]
mod datagram_congested;
mod decl_watch;
// A session whose links declare a key expression only on its first use (`on-use`).
#[cfg(feature = "keyexpr-declare-on-use")]
mod declare_on_use;
// A session whose links to a node it stands north of are told a key expression as the node asks.
#[cfg(all(
    feature = "keyexpr-declare-on-interest",
    feature = "listen",
    feature = "interest-answer"
))]
mod declare_on_interest;
mod dial_in_flight;
// A step that dials waits for no connection, and the open sleeps for the one it waits for.
mod redial_step;
// When the answers an open waits for come.
#[cfg(all(feature = "push", feature = "listen"))]
mod open_answer;
// What an open over datagrams makes of a handshake message that is lost or comes twice.
#[cfg(all(feature = "push", feature = "udp-listen", feature = "connectivity"))]
mod handshake_faults;
// What the program lets go of on a session a step ended, before its close.
mod ended_session;
// A session whose open returned before its links, which its steps open.
mod returning_open;
// What a session's open writes beside its state, and how the words of its life move.
mod session_holders;
// Two closes that wait for their session's threads, asked at once on two threads of the model
// checker's run.
#[cfg(all(feature = "held-close", feature = "threads", feature = "model"))]
mod held_close;
// What a node was sent before its link ended is handed to the program before the end is told.
#[cfg(all(
    feature = "push",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "connectivity"
))]
mod heard_to_end;
// A peer that restarted at the address its old link stands on.
#[cfg(all(
    feature = "push",
    feature = "udp-listen",
    feature = "query",
    feature = "queryable",
    feature = "connectivity"
))]
mod restarted_peer;
// The callbacks of what one read holds let no link's lease run out.
#[cfg(all(
    wz_keeps_between,
    feature = "push",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "connectivity"
))]
mod keeps_between;
// The keep-alives of a session sent beside its read.
#[cfg(all(feature = "push", feature = "paced-window"))]
mod lease_turn;
// The timers of a transport row as the wire shows them, for every preset's rule.
#[cfg(feature = "push")]
mod row_timers;
// A group's JOINs and KeepAlives while the callbacks of a read hold its step.
#[cfg(all(
    wz_group_beside,
    any(
        wz_keeps_between,
        all(feature = "lease-beside-read", feature = "model")
    ),
    feature = "push",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "query-replies-with-final",
    feature = "multicast-beside-unicast"
))]
mod group_beside;
// The keep-alives of every link sent by the session's own lease task.
#[cfg(all(
    feature = "push",
    feature = "listen",
    feature = "lease-beside-read",
    feature = "model"
))]
mod own_lease;
// The keep-alives of a path's links sent by its lease task.
#[cfg(feature = "link-tasks")]
mod path_lease;
// How a session holds the endpoints it dials: each a peer of its own is a build that listens.
#[cfg(feature = "listen")]
mod dial_set;
// Why an endpoint of a session is no link, and how often it was tried.
mod direct_receive;
#[cfg(all(
    feature = "push",
    feature = "threads",
    feature = "std",
    feature = "declare"
))]
mod direct_receive_host;
#[cfg(all(feature = "call-cause", feature = "listen-host-names"))]
mod endpoint_facts;
#[cfg(feature = "runtime-plan")]
mod open_walk_time;
// The runtime of a build whose read steps every face and every group itself, which runs no task.
mod direct_runtime;
mod entity_tables;
// The clock a session's scouting starts on, read where the scouting reads it.
#[cfg(all(feature = "scout-autoconnect", feature = "open-plan"))]
mod scouting_clock;
// A standing entity's origin and completeness changed in place, as the router is told them.
#[cfg(feature = "entity-change")]
mod entity_change;
// What a session that keeps nothing of what its peers were told tells them.
#[cfg(all(feature = "push", wz_told_at_once))]
mod told_at_once;
// The mark the session's lock makes against a wait on a face is kept only in a debug build on
// `std`'s thread-locals, which the module's tests read.
#[cfg(all(feature = "push", all(feature = "std", debug_assertions)))]
mod face_order;
// Each face's Router, where the read steps each face's pump itself and takes faces beside the dial
// role's, and a link's fragments rejoin in it.
#[cfg(all(
    feature = "push",
    all(feature = "listen", feature = "reassembly-router")
))]
mod face_routers;
// Each link's fragments rejoined in buffers of its own, where no Router rejoins them: a build
// without the Router, and a session whose reassembly-router policy is off in a build with it.
#[cfg(all(feature = "push", feature = "listen"))]
mod face_rejoin;
#[cfg(all(
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "local-queryable"
))]
mod face_table;
#[cfg(feature = "connectivity")]
mod faces;
// The close's hand-over of the rows to a reader that stands up between its mark and its release.
#[cfg(all(feature = "connectivity", feature = "listen", feature = "threads"))]
mod close_mark;
#[cfg(feature = "listen")]
mod node_dial;
#[cfg(all(feature = "lookup-walk", feature = "scout-datagram"))]
mod walk_lookup;
// What a listening peer allocates while the faces of the nodes that dial it come and go.
#[cfg(all(feature = "push", feature = "listen"))]
mod listener_heap;
// The turns a listener's faces take at a pool of fewer receive buffers than it has faces.
#[cfg(all(feature = "listen", feature = "query", feature = "queryable"))]
mod buffer_turns;
// What a listening peer allocates as it becomes a node after its open.
#[cfg(all(feature = "router", feature = "host-pages"))]
mod node_heap;
// What a put sent under promises of its faces' room allocates.
#[cfg(wz_promises)]
mod promised_put_heap;
// What a session allocates when it listens on a port again after its open.
#[cfg(all(feature = "listen", feature = "listen-in-background"))]
mod relisten_heap;
// What the log says of a port the session goes on without.
#[cfg(all(feature = "push", feature = "listen-in-background"))]
mod listener_refused;
// What the log says, at either end, of a link a full listener has no face for.
#[cfg(all(
    feature = "listen",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
mod link_unplaced;
// The transport a session's links offer, and the modes a build refuses.
#[cfg(feature = "push")]
mod transport_mode;
// The levels a session's links announce in place of its own, and the axes each face settled.
#[cfg(all(
    feature = "push",
    all(feature = "handshake-offer", feature = "negotiated-axes")
))]
mod handshake_axes;
// The bound a node's links announce for each peer from how the node keeps its south apart.
#[cfg(all(feature = "router", feature = "gossip", feature = "connectivity"))]
mod south_bound;
// The compression a session's links offer, and the build that refuses it.
#[cfg(feature = "transport-compression")]
mod compression;
// The user-password authentication a session's links run, and the peers it refuses. Not
// `usrpwd`: a store reason cites `wz-auth`'s method by that file name alone.
#[cfg(all(feature = "push", feature = "auth-usrpwd"))]
mod user_password;
// The public-key authentication a session's links run, and the peers it refuses.
#[cfg(all(feature = "push", feature = "auth-pubkey"))]
mod rsa_identity;
// The multilink extension a session's links run when it holds more than one link to a peer.
#[cfg(all(feature = "push", feature = "transport-multilink"))]
mod multilink_offer;
// A second link to a peer a face is up to, joining that face or refused.
#[cfg(all(feature = "push", wz_face_joins))]
mod multilink_join;
// The access control of the session's faces, judging what each face's peer sends and what each
// link sends.
#[cfg(all(feature = "push", feature = "interceptors"))]
mod access_rules;
// The same rules narrowed by the NICs the host's stack names, over loopback.
#[cfg(all(
    feature = "push",
    all(feature = "interceptors", feature = "listen", feature = "threads")
))]
mod access_rules_host;
// The rate and size limits and the QoS overwrite of the session's traffic policy, on each face
// and each link.
#[cfg(any(
    feature = "access-downsampling",
    feature = "access-quota",
    feature = "access-qos-overwrite"
))]
#[cfg(feature = "push")]
mod traffic_rules;
// The shared memory a session's links negotiate, and the stamp it leaves on each face's tables.
#[cfg(all(feature = "push", feature = "transport-shm"))]
mod shared_memory;
// Two ends over a stream of the simulated world, each handed to it.
#[cfg(all(feature = "link-facts", feature = "listen"))]
mod link_facts;
// What each end of a link does when the network fails the link under it, in the simulated world.
#[cfg(all(feature = "push", feature = "listen"))]
mod link_faults;
// What a session counted since its open, over the links of clients that come and go, in the
// simulated world.
#[cfg(all(feature = "session-counts", feature = "listen"))]
mod session_counts;
// What a link's row names of its face's record, read back while the link stands.
#[cfg(feature = "link-accessors")]
mod link_accessors;
// The same over loopback, the NICs the host's stack names, each session stepped by its read task.
#[cfg(all(feature = "link-accessors", feature = "listen", feature = "threads"))]
mod link_accessors_host;
// Two ends over loopback, each stepped by its read task.
#[cfg(all(feature = "link-facts", feature = "listen", feature = "threads"))]
mod link_facts_host;
// The second face is dialled beside the dial role's (`attach_face`).
#[cfg(all(feature = "push", feature = "listen", feature = "declare"))]
mod filter_scope;
#[cfg(feature = "query")]
mod get;
#[cfg(feature = "link-report")]
pub(crate) use get::Reported;
// What a peer's open waits for of the nodes it reached: their declarations and their gossip.
#[cfg(all(feature = "open-plan", feature = "gossip", feature = "liveliness"))]
mod start_conditions;
// A peer's gossip: two peers that each dial a third come to hold a face to each other.
#[cfg(all(feature = "push", feature = "gossip"))]
mod gossip;
// The router role over each link of the host a node listens on, each session stepped by its task.
#[cfg(feature = "router")]
mod router_links;
// The router role: the engine's router over two faces routes a put one reads to the other.
#[cfg(feature = "router")]
mod router_role;
// A node's group as a face of its router, over the program's transport, each session stepped by
// its read task.
#[cfg(all(
    feature = "router",
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
mod router_group;
// A peer found by the engine's own scout over the host's loopback multicast.
#[cfg(feature = "scout-answer")]
mod scout_answer;
// Which peer a query that states no target is asked of, in the simulated world of the listener's
// tests.
#[cfg(all(
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
mod best_matching;
// A get addressed to one node, in the simulated world of the listener's tests.
#[cfg(all(
    feature = "get-to-peer",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
mod get_target;
// Each message names its link's peer, in the simulated world of the listener's tests.
#[cfg(all(
    feature = "link-peer",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
#[cfg(feature = "push")]
mod link_peer;
// The session lifecycle queries, in the simulated world of the listener's tests.
#[cfg(all(
    feature = "session-close-ingress",
    feature = "listen",
    feature = "query"
))]
mod session_lifecycle;
// A session's judge of the samples it receives, in the simulated world of the listener's tests.
#[cfg(all(
    feature = "sample-verdict",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
#[cfg(feature = "push")]
mod sample_verdict;
// Each member is stepped by its read task or by the world's turns.
#[cfg(all(feature = "group", feature = "app-transport", feature = "threads"))]
mod group;
// How long a group paced after its last send is silent, in both arms of the engine.
#[cfg(all(
    feature = "group",
    feature = "app-transport",
    feature = "keep-alive-after-send",
    any(feature = "listen", feature = "threads")
))]
mod group_pace;
// The rows of a group's member table and the node past them.
#[cfg(all(
    feature = "group",
    feature = "app-transport",
    feature = "threads",
    feature = "push"
))]
mod group_members;
// A full group's stage, in both forms of the engine's calls.
#[cfg(feature = "group")]
mod group_congested;

/// Whether `datagram`, which a session sent its group, begins with a JOIN that left for its own sake or a
/// value's: one ahead of an ask for what stands is counted as the ask, which takes one along each time
/// (`GroupTx::behind_a_join`).
#[cfg(feature = "group")]
// Its readers are modules of their own feature sets, none of which a build of groups alone holds.
#[cfg_attr(not(feature = "app-transport"), allow(dead_code))]
fn is_beacon(datagram: &[u8]) -> bool {
    use wz_session_core::inbound::{parse_inbound_consuming, InboundFrame};
    use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};

    let Some((_, len)) = wz_session_core::join_decode::read_join(datagram) else {
        return false;
    };
    let Ok((InboundFrame::Frame { payload, .. }, _)) = parse_inbound_consuming(&datagram[len..])
    else {
        return true;
    };
    let messages = parse_frame_payload(&payload).expect("a frame the session wrote");
    let asks = |said: &NetworkMessage| matches!(said, NetworkMessage::Interest(asked) if asked.c());
    !messages.iter().any(asks)
}

#[cfg(all(feature = "group", feature = "app-transport"))]
mod group_stack;
// What the tests beside it hand a group's member and read it say: those a read task steps, and
// those of an answer the full socket refuses, in either form of the engine's calls.
#[cfg(all(
    feature = "group",
    feature = "app-transport",
    any(
        feature = "threads",
        all(
            feature = "multicast-send-hold",
            any(feature = "listen", feature = "multicast-beside-unicast")
        )
    )
))]
mod group_said;
// The keys of a group named by the list its members share, in both forms of the engine's calls.
#[cfg(all(
    feature = "group-key-form",
    feature = "app-transport",
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "liveliness"
))]
mod group_key_form;
// Members that open together, in both forms of the engine's calls.
#[cfg(all(
    feature = "group",
    feature = "app-transport",
    feature = "liveliness",
    feature = "multicast-beside-unicast"
))]
mod group_start;
// Answers longer than a datagram, in both forms of the engine's calls.
#[cfg(all(
    feature = "group",
    feature = "app-transport",
    feature = "interest-answer",
    feature = "liveliness",
    feature = "multicast-beside-unicast"
))]
mod group_long_answers;
#[cfg(all(
    feature = "group",
    feature = "app-transport",
    feature = "liveliness",
    feature = "multicast-beside-unicast"
))]
mod group_word;
// The one ask a session makes about the first token of a node.
#[cfg(all(
    feature = "group",
    feature = "app-transport",
    feature = "liveliness",
    feature = "multicast-beside-unicast"
))]
mod group_first_token;
// A node that starts again as the lease of its address of before ends.
#[cfg(all(
    feature = "group",
    feature = "app-transport",
    feature = "liveliness",
    feature = "multicast-beside-unicast",
    feature = "query",
    feature = "queryable"
))]
mod group_restarted;
// What a member that joins late is told of what a session declared before.
#[cfg(all(
    feature = "group",
    feature = "app-transport",
    feature = "interest-answer",
    feature = "liveliness",
    feature = "multicast-beside-unicast",
    feature = "queryable"
))]
mod group_late;
// What a test plays a group's member by on the wire.
#[cfg(all(
    feature = "group",
    feature = "app-transport",
    any(
        feature = "threads",
        all(
            feature = "multicast-send-hold",
            any(
                feature = "listen",
                feature = "multicast-beside-unicast",
                all(feature = "push", feature = "queryable", wz_face_places)
            )
        ),
        all(feature = "liveliness", feature = "multicast-beside-unicast")
    )
))]
mod group_wire;
// The one Close a session begins in its group with, in both forms of the engine's calls.
#[cfg(all(
    feature = "group",
    feature = "app-transport",
    feature = "liveliness",
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "session-counts"
))]
mod group_first_close;
// What a put no join of the group carries is counted as, in both forms of the engine's calls.
#[cfg(all(
    feature = "group",
    feature = "app-transport",
    feature = "push",
    feature = "session-counts"
))]
mod group_unjoined;
// A build that holds one group refuses a second, in both forms of the engine's calls.
#[cfg(all(
    feature = "group",
    feature = "app-transport",
    not(feature = "multicast-beside-unicast")
))]
mod one_group;
// One session in two groups, each member stepped by the test's turns: a build that holds its
// groups beside one another.
#[cfg(all(
    feature = "group",
    feature = "app-transport",
    feature = "multicast-beside-unicast"
))]
mod two_groups;
// The session's traffic policy held to its groups where it governs them, each member stepped by
// the test's turns.
#[cfg(all(feature = "group", feature = "app-transport", feature = "interceptors"))]
mod group_rules;
// The keys the program's objects hold in the session's key arena, counted as its blocks.
mod held_keys;
#[cfg(feature = "group-host")]
mod host_group;
// The endpoint a session reads its group by, over a group transport the program supplies.
#[cfg(all(feature = "group", feature = "app-transport", feature = "connectivity"))]
mod group_held;
// A session over the host's links driven as a program of its build drives it (`Driven`).
#[cfg(all(
    feature = "push",
    feature = "listen",
    any(
        feature = "quic",
        all(
            any(feature = "serial-host", feature = "unixpipe-host"),
            target_os = "linux"
        )
    )
))]
mod driven;
// Two sessions over a QUIC connection of the host's loopback, streamed and of datagrams alone.
#[cfg(all(feature = "push", all(feature = "quic", feature = "listen")))]
mod host_quic;
// A host's `dtls/` sessions and the endpoint each key is found for, over the simulated world.
#[cfg(feature = "link-dtls")]
mod dtls_keys;
// Sessions over `dtls/` and `tls/` links of a pre-shared key on the simulated world's network: what
// the network carries, whom a session meets, and what a network that loses, repeats and disorders
// datagrams leaves of its puts.
#[cfg(all(feature = "push", feature = "link-dtls"))]
mod psk_sessions;
// Two sessions over a `dtls/` link of the host's loopback, each stepped by its read task.
#[cfg(all(feature = "push", feature = "link-dtls", feature = "threads"))]
mod host_dtls;
// Two sessions over a `tls/` link of the host's loopback, the listener's read stepped by its task.
#[cfg(all(
    any(feature = "tls-rustls", feature = "tls-mbedtls"),
    feature = "listen",
    feature = "threads"
))]
#[cfg(feature = "push")]
mod host_tls;
// The `tls/` links of sessions of the simulated world: the certificate each listener presents, and
// the end of a link at its peer's expiry.
#[cfg(all(
    any(feature = "tls-rustls", feature = "tls-mbedtls"),
    feature = "listen",
    feature = "threads",
    feature = "push"
))]
mod tls_keys;
// Two sessions over a `ws/` link of the host's loopback, the listener's read stepped by its task.
#[cfg(all(
    feature = "push",
    feature = "ws-link-tests",
    all(unix, feature = "listen", feature = "threads")
))]
mod host_ws;
// Two sessions over a `unixsock-stream/` link of the host, its links composed as an ABI's are.
#[cfg(all(feature = "push", all(unix, feature = "listen", feature = "threads")))]
mod host_unixsock;
// Two sessions over the program's transport, a program of the test's carrying their streams.
#[cfg(all(
    unix,
    feature = "app-transport",
    feature = "listen",
    feature = "threads"
))]
#[cfg(feature = "push")]
mod host_app;
// A publish to one node that falls back to its groups, over a program that carries a stream
// beside the groups, the sessions stepped by the test's turns on the simulated world's clock.
#[cfg(all(
    unix,
    feature = "publish-fallback",
    feature = "app-transport",
    feature = "listen",
    feature = "multicast-beside-unicast",
    feature = "threads"
))]
mod publish_fallback;
// Two sessions over a serial wire of two pty pairs, the line's links composed as every ABI's are.
#[cfg(all(
    feature = "push",
    all(feature = "serial-host", feature = "listen", target_os = "linux")
))]
mod host_serial;
// Sessions over the host's named FIFOs, their links composed as every ABI's are.
#[cfg(all(
    feature = "push",
    all(feature = "unixpipe-host", feature = "listen", target_os = "linux")
))]
mod host_unixpipe;
#[cfg(feature = "push")]
mod in_place;
// The joins of a teardown made on a host thread while a step lets a place go on another.
#[cfg(all(
    feature = "threads",
    any(feature = "query", all(feature = "advanced", feature = "ticker"))
))]
mod joins_host;
// The closed key set a session asks its declarations of (`Prepared::hold_key_set`).
#[cfg(feature = "key-set-closed")]
mod key_set;
// A peer's Interest on a face the listener took off its port, asked as zenoh-pico's client asks it.
#[cfg(all(
    any(feature = "push", feature = "interest-answer"),
    feature = "listen",
    feature = "declare"
))]
mod link_interest;
// A session asks no node it stands north of: its Interests and snapshots go to the others alone.
#[cfg(feature = "listen")]
mod south_interest;
// What a peer sends the remote of each link, held against what upstream's routing takes from it.
#[cfg(feature = "listen")]
mod wire_legality;
// A client's put on a key it declared, retracted and closed on at once, as zenoh-pico's z_put.
#[cfg(all(feature = "push", feature = "listen"))]
mod declared_put;
mod link_sets;
// A publisher gated on each link by its history, its links dialled beside the dial role's.
#[cfg(all(feature = "link-history-gate", feature = "listen"))]
mod history_gate;
// A publish to all of its faces or none, on a build that carries it out.
#[cfg(all(feature = "push", wz_atomic_tx))]
mod atomic_tx;
// A publish to a set of nodes, over the listener's world.
#[cfg(all(
    feature = "publish-targets",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
#[cfg(feature = "push")]
mod put_targets;
// A droppable put beside a send of another thread on the same link, their orders searched by the
// model checker: on forms whose sends wait for room with no place and no send lock held, and, where
// a put waits behind such a wait (`tx-held-wait`), on those whose sends wait with that lock, or the
// session's one lock, held.
#[cfg(all(
    debug_assertions,
    any(
        all(
            any(all(wz_place_turns, wz_face_places), wz_lock_turns),
            wz_drops_whole,
            wz_behind_waiters
        ),
        all(
            wz_held_waits,
            any(all(wz_lock_held_in_room_wait, wz_in_place), wz_one_lock)
        )
    ),
    feature = "listen",
    feature = "local-queryable",
    feature = "model",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "std",
    feature = "threads"
))]
mod place_turn;
// The listener's tests run in the simulated world, every session handed to it or read on the
// test's own thread.
#[cfg(all(
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
mod listen;
// Which faces a read of a listener takes, alone and beside another read of the program's.
#[cfg(all(
    wz_leaders,
    feature = "listen",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
mod reads_at_once;
// What the seat of a read team leaves to the pool's owners, and what each end of an owned face
// makes them do, the team turned by the simulated world.
#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "listen",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "std"
))]
mod owned_faces;
// What a listener's read task counts of itself while its faces are quiet, the task's read made on
// the test's thread in the simulated world.
#[cfg(all(
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "push"
))]
mod quiet_read;
// A multicast group of the simulated world, joined over its datagram sockets.
#[cfg(feature = "group")]
mod world_group;
// A value one node says both on a link and through a group, handed once.
#[cfg(all(
    wz_two_ways,
    feature = "listen",
    feature = "query",
    feature = "queryable"
))]
mod two_ways;
// The listener entries of a session's listen list, each counting its handshakes against its own
// budget or the session's.
#[cfg(all(
    feature = "listen-set",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
mod listen_entries;
// What a session does with a message its link's step does not take, read on the wire of its
// streams.
#[cfg(all(
    feature = "interest-answer",
    feature = "push",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    debug_assertions,
    wz_face_places
))]
mod receive_table;
// The ring origin each end of a link announces in its Open, under each `open-initial-sn`.
#[cfg(all(
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "push"
))]
mod open_origin;
// A session's ports end at its close, not with its engine.
#[cfg(all(feature = "listen", feature = "std"))]
mod close_ports;
// What a session's close tells the peer of each of its links.
mod close_tells;
// A program's wait for what it had its session send.
#[cfg(all(feature = "send-wait", feature = "push"))]
mod send_wait;
// What a session's close writes of what its links hold, and how long it waits for their room.
// Two sessions of one thread, each a peer of the other: what the close of the first leaves to the
// reads of the second.
#[cfg(all(feature = "listen", feature = "push", not(feature = "threads")))]
mod close_beside;
#[cfg(feature = "push")]
mod close_drain;
// How long a session's close listens to a peer whose stack throws away at a reset what it had.
#[cfg(all(feature = "listen", feature = "push"))]
mod close_quiet;
// What a session's close does with what it took and its links' full streams have not.
#[cfg(all(
    feature = "listen",
    feature = "push",
    feature = "query",
    feature = "queryable"
))]
mod close_rest;
#[cfg(all(
    feature = "listen",
    feature = "push",
    feature = "threads",
    feature = "model"
))]
mod close_told;
// The locators a listening session's ports are reached at.
#[cfg(feature = "host-locators")]
mod listen_locators;
// A port to listen on whose endpoint names its host.
#[cfg(feature = "listen-host-names")]
mod listen_names;
// How long an open that tries again goes on under a schedule's rule and under zenoh-pico's.
#[cfg(all(
    feature = "retry-schedule",
    feature = "link-times",
    feature = "listen-in-background",
    feature = "listen-host-names"
))]
mod retry_budget;
// What a listener's read task does on a thread of its own, timed by the wall clock: the quiet read
// a build whose read steps every face itself enters, under the face's locks or, in the one-lock
// form, under the session's.
#[cfg(wz_host_listen_tests)]
mod listen_host;
// A jump of a client's reliable channel under `reliable-gap-reconnect`'s
// `until-declarations-synced`, before and after its peer ended its initial declarations.
#[cfg(all(
    feature = "push",
    any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    )
))]
mod gap_after_sync;
// The pacing of a UDP link's fragments (`datagram-fragment-pacing`) on the simulated network.
#[cfg(all(feature = "fragment-pacing", feature = "push"))]
mod fragment_pacing;
// A peer that never ends its initial declarations under each value of
// `declaration-sync-timeout`, over a link the session accepted and one it dialled.
#[cfg(all(
    feature = "declaration-sync-lose-link",
    feature = "listen",
    feature = "push"
))]
mod sync_timeout;
// A listening session read by a driver of the program's executor, turn by turn, on the wall clock.
// The driver polls the host's descriptors itself (`poll(2)`), as a POSIX program's executor does.
#[cfg(all(
    feature = "push",
    all(unix, feature = "driven-reader", feature = "listen")
))]
mod driven_host;
#[cfg(feature = "liveliness")]
mod liveliness;
#[cfg(all(feature = "push", feature = "local-subscriber"))]
mod local;
// A subscriber's machine held as a column of its row, and the life of its place.
#[cfg(feature = "advanced")]
mod column;
#[cfg(feature = "local-queryable")]
mod local_query;
// Two links to one node that went opposite ways, kept each or tied by zid (`crossing-links`), of
// sessions the world steps, in a build of one thread too.
#[cfg(all(feature = "listen", feature = "query", feature = "queryable"))]
mod crossing_links;
// A dial role that reaches a node the session holds a link to closes it in its handshake and
// stands by, whatever the session's policies (`link-admission` carries the handshake's question),
// and stands by from its link up where a build without it lets that link come up and be cut.
#[cfg(all(
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
mod glare;
// Three peers that each listen and dial the other two dial each endpoint they state once.
#[cfg(all(
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
mod peer_dials;
// One face to a node is the link admission's (`link-admission`); without it each link is a face.
#[cfg(all(
    feature = "link-admission",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
#[cfg(feature = "push")]
mod one_face;
// Every session of these is opened, called and read on a thread of its own (`OwnThread`).
#[cfg(all(
    not(feature = "threads"),
    any(
        feature = "listen",
        feature = "group-host",
        all(feature = "group", feature = "app-transport")
    )
))]
#[cfg(feature = "push")]
mod one_thread;
// The open's handshake, read by a program's reads where the read steps each face itself.
#[cfg(feature = "push")]
mod open_turn;
// A read task's step and its callbacks where the session's one lock keeps every value.
#[cfg(all(feature = "push", wz_one_lock))]
mod one_lock;
// The program's calls beside a read that takes the session's lost link apart, on two threads of the
// model checker's run.
#[cfg(all(feature = "push", feature = "threads", feature = "model"))]
mod calls_beside_a_loss;
// The sends of a read task's session whose faces share the session's send lock.
#[cfg(wz_send_lock)]
mod send_lock;
// The sends that wait for room as their link's peer leaves: in every form but the one whose send
// waits on its link while another thread reads it, whose peer's end that thread tells the wait.
#[cfg(all(feature = "push", any(not(wz_in_place), not(feature = "threads"))))]
mod lost_in_a_wait;
// The sends of a build whose reader waits, each ended in the call that makes it.
#[cfg(all(feature = "queryable", feature = "push", wz_in_place))]
mod ends_in_the_call;
// A get of two peers whose link to one takes no request.
#[cfg(all(feature = "listen", feature = "push", feature = "query"))]
mod unasked;
// The one wait of a message that may be dropped for a peer that takes nothing or little.
#[cfg(all(
    feature = "listen",
    feature = "push",
    feature = "link-facts",
    wz_drop_marks,
    wz_owes_answers
))]
mod drop_waits;
// What the log says of a peer's message the session drops with the link kept.
#[cfg(feature = "query")]
mod dropped;
#[cfg(all(
    feature = "listen",
    feature = "push",
    feature = "declare",
    wz_peer_progress
))]
mod long_callback;
// A peer's keys longer than the session's own.
#[cfg(all(
    feature = "shared-key-ids",
    feature = "push",
    feature = "listen",
    feature = "declare",
    feature = "query",
    feature = "queryable",
    feature = "liveliness-get"
))]
mod long_keys;
// A read held between its step of a link's end and its look at the loss, for the tests of a send
// that takes the face's place there.
#[cfg(all(
    debug_assertions,
    feature = "std",
    any(
        all(
            feature = "listen",
            feature = "query",
            feature = "queryable",
            wz_face_places,
            wz_place_waits
        ),
        all(feature = "threads", wz_dial_alone, not(feature = "connectivity"))
    )
))]
mod ended_look {
    use std::sync::mpsc::{channel, Receiver, Sender};

    /// How long the reads' thread is given to step a link's end, of the host's time.
    const END_STEPPED_WITHIN: std::time::Duration = std::time::Duration::from_secs(60);

    /// A read held before its look at a link whose session its step ended
    /// ([`hold_the_ended_look`]).
    pub(super) struct EndedLook {
        ended: Receiver<()>,
        look: Sender<()>,
    }

    impl EndedLook {
        /// Wait until the read stepped the end, the face's send place let go of by that step.
        pub(super) fn ended(&self) {
            self.ended
                .recv_timeout(END_STEPPED_WITHIN)
                .expect("the read steps the end of the face's link");
        }

        /// Let the read look at the loss.
        pub(super) fn goes_on(&self) {
            let _ = self.look.send(());
        }
    }

    /// Hold the next read of the session of `takes` that steps a link's end before its look at
    /// that loss: where a send that takes the face's place holds it as the face goes. A send that
    /// holds it before holds the step back for its write (`DirectSink::sends`), so a test that
    /// held the place until that read returned would wait on itself.
    pub(super) fn hold_the_ended_look(takes: &crate::engine::Takes) -> EndedLook {
        let (ended, ends) = channel();
        let (look, looks) = channel::<()>();
        takes.before_ended_look.set(Box::new(move || {
            let _ = ended.send(());
            let _ = looks.recv();
        }));
        EndedLook { ended: ends, look }
    }
}
// A placing left to the dial role's send place, which a send holds: the place is
// held by the test's thread, which only a build that keeps the dial role's place apart from the
// session's locks has (`wz_dial_alone`); a lost link dialled again at once needs no departure told
// (`connectivity`).
#[cfg(all(
    feature = "std",
    feature = "threads",
    debug_assertions,
    wz_dial_alone,
    not(feature = "connectivity")
))]
mod placing_left;
// What a hold's let-go writes, counted through the engine's test seam.
#[cfg(all(feature = "std", feature = "declare"))]
mod let_go;
// What a write filter lets through before its peers have told all they hold.
#[cfg(all(feature = "std", feature = "push", feature = "declare"))]
mod untold;
// What a peer declared in answer to an Interest once that Interest ended.
#[cfg(all(feature = "std", feature = "push", feature = "declare"))]
mod answers_end;
// What a publisher of a client that asks its peer one Interest at a time puts before each answer.
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "listen",
    feature = "interest-answer",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
mod first_values;
// A put's key named by the id of the build's key table, where the link agreed the table.
#[cfg(all(feature = "push", feature = "static-key-ids"))]
mod key_table;
#[cfg(feature = "push")]
mod plain_put;
// A key told the peers as one first declares what it reaches (`at-first-match`).
#[cfg(feature = "push")]
mod key_at_first_match;
// The same told to the links whose peer declared it alone (`write-filter-scope = link`).
#[cfg(all(
    feature = "push",
    feature = "listen",
    feature = "declare",
    not(wz_told_at_once)
))]
mod key_told_by_link;
mod program_clock;
// The Pushes of one publisher a link's read hands as a run.
#[cfg(wz_push_runs)]
mod push_runs;
#[cfg(feature = "queryable")]
mod queryable;
pub(crate) mod redial_heap;
mod redial_wait;
// The state of a session whose shape the build fixes: a build that plans at the open has none.
pub(crate) mod region;
// The rows of a session's tables committed as they are first used, over a memory that faults where
// they were not.
#[cfg(all(wz_rows_late, feature = "memory-rows", unix))]
mod late_rows;
mod replay;
#[cfg(all(feature = "push", feature = "std"))]
mod replay_names;
// What a new link's peer reads of the session's declarations, for each value of the pace.
mod declaration_pace;
// What a link still owed the end of its declarations carries of a message longer than a batch.
#[cfg(all(
    feature = "push",
    feature = "queryable",
    feature = "listen",
    wz_holds_chains
))]
mod final_first;
#[cfg(all(
    feature = "shared-key-ids",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
mod shared_key_ids;
// A peer that announces no dictionary of key ids on a link by which the deployment vouches for it.
#[cfg(all(
    feature = "shared-key-ids",
    feature = "push",
    feature = "listen",
    feature = "declare",
    feature = "query",
    feature = "queryable",
    feature = "liveliness-get"
))]
mod vouched_peer;
// The simulated world the unit tests of a session step through: an in-memory network, a clock
// the test moves and a router stand-in on the test's own thread.
// A peer's autoconnect finding a peer that answers its scouting group.
#[cfg(all(
    feature = "scout-autoconnect",
    feature = "scout-answer",
    feature = "threads"
))]
mod scout_autoconnect;
mod sim;
#[cfg(all(feature = "admission-retry", feature = "listen", feature = "push"))]
pub(crate) use sim::beside_a_retry_pause;
#[cfg(wz_behind_waiters)]
pub(crate) use sim::passes_in_the_world;
#[cfg(all(feature = "app-transport", feature = "group"))]
pub(crate) use sim::waits_for_the_program;
pub(crate) use sim::{host_of_the_world, sleeps_in_the_world};
#[cfg(feature = "liveliness-get")]
mod snapshot;
// What the ids of a session's Interests cost on the wire, read off a stream's bytes.
#[cfg(all(feature = "liveliness-get", feature = "listen", feature = "push"))]
mod interest_ids;
// The registry of the session's transports its admin space reads.
#[cfg(all(
    feature = "push",
    all(feature = "transport-stats", feature = "admin-space")
))]
mod stats_registry;
#[cfg(feature = "push")]
mod step;
// The session's warnings and its links', as the tests that read them do.
#[cfg(any(feature = "push", feature = "query", feature = "liveliness"))]
mod warnings;
// Two threads of the host step one session at once.
#[cfg(all(feature = "push", feature = "threads"))]
mod step_host;
#[cfg(feature = "ticker")]
mod ticker;
#[cfg(feature = "push")]
mod timestamps;
// The program's hold of its links' transmit admission, and its refusal by a build that keeps none.
mod transmit_hold;
// A short pool's slow link holds no spare slot, and a blocking publish waits for its room with
// nothing of the session held.
#[cfg(all(feature = "push", feature = "listen", wz_runtime_link_owes))]
mod tx_pool;
// A write some of its links took and another that stands did not.
#[cfg(all(
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
#[cfg(feature = "push")]
mod took_in_part;
// A stream link that owes its stream what it did not take: the stall the tests make.
#[cfg(feature = "push")]
mod tx_expiry;
// A peer's frame its stream takes in part is finished before the next, and the puts made meanwhile
// wait for the room or are dropped whole.
#[cfg(feature = "push")]
mod short_writes;
// What a datagram link loses is what its receiver's socket had no room for, read from the host's
// count of that socket's drops.
#[cfg(all(feature = "push", target_os = "linux"))]
mod udp_loss;
// What one session's work costs it, counted in the simulated world.
mod work_counts;
// A peer's Interests in what a session holds, asked over its link, in the simulated world.
#[cfg(any(feature = "interest-answer", wz_initial_final))]
mod peer_interests;
// A peer's Interests a session's face reads while the answer to an earlier one is owed.
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    any(feature = "listen", wz_dial_alone),
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
mod owed_interests;
// What a callback answers past its link's room, which waits there.
#[cfg(all(wz_owes_answers, not(wz_one_link), feature = "push"))]
mod waiting_replies;
// What a program held back for an answer and puts behind its Final, which comes back for a link's
// room.
#[cfg(all(wz_owes_answers, feature = "replay-cache"))]
mod held_puts;
// A send of the session's reader that waits for no room, where a blocking one waits for it with
// nothing held.
#[cfg(all(feature = "push", not(wz_in_place)))]
mod reader_room;
// Two sessions whose program threads fill each other's links, each read going on all along.
#[cfg(all(feature = "push", feature = "listen", feature = "threads"))]
mod mutual_room;
// One program thread's declaration and put reach the wire in its order beside another thread.
#[cfg(all(feature = "push", feature = "threads", feature = "model"))]
mod program_order;
// What tells a program's transport the thread that drives its session from another.
#[cfg(all(
    feature = "app-transport",
    feature = "push",
    any(feature = "listen", all(feature = "group", wz_face_places))
))]
mod program_thread;
// A client's rounds of a put and its answer through a router, its read task beside its thread.
#[cfg(all(feature = "push", feature = "threads"))]
mod routed_ping;
// What a session tells its links of the policies of its links, and of the interfaces its process
// lends a link.
#[cfg(any(
    feature = "dial-address-reader",
    feature = "handshake-sieve",
    feature = "link-interfaces"
))]
mod link_policies;
mod stated;

/// The one-lock form (`wz_one_lock`, the crate's build script) is kept by exactly the builds whose
/// read task runs beside the program's calls with no face's locks to hold its values under: a
/// `threads` build of a target with no host's lock or without 8- and 64-bit atomics, or one whose
/// environment withholds the face's locks (`WZ_COOP_VALUE_LOCKS=off`, read here as the compiler
/// was handed it). Such a build plans no send apart from the session's lock (`wz_plans`) and
/// gives no face a send place of its own (`wz_face_places`), which is built exactly where
/// `face-send-places` is named outside that form. A build whose faces join a second link to their
/// peer (`transport-multilink` with `listen`) keeps the face's locks where its target gives them,
/// its joined links' parts let go of once their face's place was free (`wz_joins_apart`). Turned
/// red by a script that gives the locks the environment withholds, keeps the one lock beside the face's locks,
/// gives the one-lock form plans or face places, gives a face its own place without the switch,
/// or has joins choose the one-lock form again.
#[test]
fn the_one_lock_form_is_kept_by_exactly_the_threads_builds_without_the_face_locks() {
    let withheld = option_env!("WZ_COOP_VALUE_LOCKS") == Some("off");
    let takes_faces = cfg!(any(feature = "listen", feature = "group"));
    let face_locks = !withheld
        && cfg!(all(
            any(unix, windows),
            target_has_atomic = "8",
            target_has_atomic = "64"
        ));
    let face_joins = cfg!(all(feature = "transport-multilink", feature = "listen"));
    assert_eq!(cfg!(wz_face_joins), face_joins);
    let one_lock = cfg!(feature = "threads") && !face_locks;
    assert_eq!(cfg!(wz_one_lock), one_lock);
    assert_eq!(
        cfg!(wz_joins_apart),
        face_joins && cfg!(feature = "threads") && !one_lock
    );
    assert!(!(one_lock && cfg!(wz_face_places)));
    assert_eq!(
        cfg!(wz_face_places),
        takes_faces && !one_lock && cfg!(feature = "face-send-places")
    );
    assert_eq!(
        cfg!(any(wz_face_places, wz_one_send_place)),
        takes_faces || cfg!(wz_send_lock)
    );
}

/// The send-lock form (`wz_send_lock`) is kept by exactly the `threads` builds with the face's
/// locks that name no `face-send-places`, but for one of the dial role's face alone whose reader
/// waits for no room (`reader-never-waits`), which keeps that face's place apart: zenoh-pico's
/// locks, every face sharing one send place behind the session's send lock. Such a build writes no plan
/// (`wz_plans`), which every other `threads` build with the face's locks writes. Turned red by a script that keeps the per-face form in a
/// build without the switch, takes the send-lock form where the switch is named, leaves a client
/// whose sends end in their call without it, or writes plans in it.
#[test]
fn the_send_lock_form_is_kept_by_exactly_the_threads_builds_whose_faces_share_one_place() {
    let takes_faces = cfg!(any(feature = "listen", feature = "group"));
    let threads_with_face_locks = cfg!(all(feature = "threads", not(wz_one_lock)));
    let send_lock = threads_with_face_locks
        && (takes_faces || !cfg!(feature = "reader-never-waits"))
        && !cfg!(feature = "face-send-places");
    assert_eq!(cfg!(wz_send_lock), send_lock);
    assert!(!(send_lock && cfg!(wz_face_places)));
    assert_eq!(cfg!(wz_plans), threads_with_face_locks && !send_lock);
    assert_eq!(
        cfg!(wz_dial_alone),
        !takes_faces && !send_lock && !cfg!(wz_one_lock)
    );
}

/// The Pushes of one publisher are handed as runs (`wz_push_runs`) by exactly the builds that name
/// `push-runs` and whose steps hand a link's records with the session's lock let go of: a build of
/// one thread, which takes no lock, and one whose read task steps so, whether its faces share one
/// send place (the send-lock form) or each keep one, a read team's build and one whose faces join a
/// second link among them, whether or not the session core counts each record or shares the frames
/// they lie in (`transport-stats`, `rx-shared-bytes`). Turned red by a script that asks for each
/// face's own send place or for `threads`, that leaves either of those out, that keeps the runs in a
/// build without the switch, or that keeps none where the core counts or shares.
#[test]
fn runs_are_handed_by_exactly_the_builds_that_name_them_and_step_faces_beside_the_session() {
    let steps_beside = cfg!(any(not(feature = "threads"), wz_send_lock, wz_face_places));
    assert_eq!(
        cfg!(wz_push_runs),
        cfg!(all(feature = "push", feature = "push-runs")) && steps_beside
    );
}

/// A put is sent after its take with nothing of the session taken but its place
/// (`wz_prepared_puts`) in exactly the builds that give each face a send place of its own or hold
/// the session's send lock. Turned red by a script that leaves either form out.
#[test]
fn prepared_puts_are_sent_in_exactly_the_face_place_and_send_lock_builds() {
    assert_eq!(
        cfg!(wz_prepared_puts),
        cfg!(any(wz_face_places, wz_send_lock))
    );
}

/// How many threads step the faces at once is asked of every build: a build whose read task makes
/// no team that leads and follows or owns faces answers one. Turned red by a width answered for a
/// team the build does not make.
#[cfg(not(all(feature = "read-team", wz_leaders)))]
#[test]
fn a_build_without_a_read_team_steps_faces_on_one_thread() {
    assert_eq!(crate::read_team_width(), 1);
}
