// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a call beside the session's close is answered, under every schedule of the two threads: one
//! told it was taken was heard by the peer, and one the close came before is told the session is
//! closed. Each call is made as its door makes it, the session's life read first
//! (`Session::life`), on a session the engine waits for, on one its program steps, and on one over
//! the program's transport, whose links hold what another thread than the drive thread sends.

use std::net::SocketAddr;
use std::sync::Arc;

use wz_capi_port::{
    EntityRow, FanoutError, FilterId, FilterPlane, FilteredPut, ListenerAsk, QueryRow,
    QueryableSink, SessionDrive, SubscriberSink, WireKey,
};
use wz_host_sync::model::scope;
use wz_host_sync::Mutex;
use wz_runtime_coop::read_right::ReadRight;
use wz_runtime_coop::stream_link::{StreamDial, StreamSocket};
use wz_runtime_coop::udp_link::DatagramSocket;
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport, TransportHold};
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::limit_binding::Quota;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::query_sink::{AnswerParts, ReplyError, ReplyFrom};
#[cfg(all(feature = "lease-beside-read", feature = "listen"))]
use wz_session_core::WhatAmI;

use super::super::get::{ask, remote_get};
#[cfg(all(feature = "lease-beside-read", feature = "listen"))]
use super::super::sim::host;
use super::super::sim::{
    every_schedule, SetClock, Sim, SimStream, SimTcpDial, SimUdpSocket, StandIn, SESSION_HOST,
    STAND_IN_AT,
};
use super::super::{app_links, put_by_door, CatchAll, Command, Seen, ROUTER_ZID};
#[cfg(all(feature = "lease-beside-read", feature = "listen"))]
use crate::CoopConfig;
use crate::{CoopLinks, EngineHold, Session};

/// The orders of a call and a close that are named one by one, over each form a session is run in.
#[cfg(feature = "lease-beside-read")]
mod orders;

/// The key the calls name.
const KEY: &str = "demo/close/call";

/// The most steps the open of a session its program steps takes.
const STEPS: usize = 16;

/// A session with its one link up and at rest, and what the calls name of it.
struct Scene<L: CoopLinks + 'static> {
    router: StandIn,
    engine: EngineHold<Session<L, SetClock>>,
    /// A publisher's filter, on the key its peer subscribes to, whose puts went before.
    publisher: FilterId,
    /// A query of the peer's its queryable keeps.
    query: QueryRow,
}

/// What a call came to, as its door tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Told {
    Taken,
    Closed,
}

/// A call of the session.
#[derive(Debug, Clone, Copy)]
enum Call {
    Put,
    Delete,
    PublishersPut,
    Get,
    Reply,
    Subscriber,
    Token,
}

impl Call {
    fn make<L: CoopLinks + 'static>(
        self,
        engine: &Session<L, SetClock>,
        publisher: FilterId,
        query: QueryRow,
    ) -> Told {
        match self {
            Self::Put => write(engine, PublishOptions::put()),
            Self::Delete => write(engine, PublishOptions::del()),
            Self::PublishersPut => publishers_put(engine, publisher),
            Self::Get => match ask(engine, KEY, &remote_get(), None).0 {
                Ok(_) => Told::Taken,
                Err(wz_capi_port::Refusal::Closed) => Told::Closed,
                Err(other) => panic!("a get beside a close came to {other:?}"),
            },
            Self::Reply => {
                let parts = AnswerParts::keyed(KEY, b"beside");
                match engine.reply_query(query, KEY, &(&parts).into(), ReplyFrom::default()) {
                    Ok(()) => Told::Taken,
                    Err(ReplyError::SessionClosed) => Told::Closed,
                    Err(other) => panic!("a reply beside a close came to {other:?}"),
                }
            }
            Self::Subscriber => declared(
                engine,
                ListenerAsk::subscriber(Locality::Any, SubscriberSink::shared(|_| ())),
            ),
            Self::Token => declared(engine, ListenerAsk::token(())),
        }
    }

    /// How many of its kind the peer heard.
    fn heard(self, seen: &Seen) -> usize {
        match self {
            Self::Put | Self::Delete | Self::PublishersPut => seen.pushes,
            Self::Get => seen.queries,
            Self::Reply => seen.responses.len(),
            Self::Subscriber => seen.declares,
            // A retraction the close sends takes the token out of what the peer holds.
            Self::Token => seen.token_changes.iter().filter(|(told, _)| *told).count(),
        }
    }
}

/// `sent` as the C door of a write tells it.
fn write_told(sent: FilteredPut) -> Told {
    match sent {
        FilteredPut::Sent(Ok(_)) | FilteredPut::Suppressed => Told::Taken,
        FilteredPut::Sent(Err(FanoutError::SessionClosed)) => Told::Closed,
        other => panic!("a write beside a close came to {other:?}"),
    }
}

fn write<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    options: PublishOptions<'_>,
) -> Told {
    let sent = engine.publish_on_wire_all(
        KEY,
        &WireKey::literal(),
        b"beside",
        // One that may be dropped is answered taken where it was, so the peer's count would not tell.
        &options
            .with_locality(Locality::Remote)
            .with_congestion_control(CongestionControl::Block),
    );
    write_told(FilteredPut::Sent(sent))
}

fn publishers_put<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    publisher: FilterId,
) -> Told {
    let options = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(CongestionControl::Block);
    write_told(put_by_door(engine, publisher, b"beside", &options).0)
}

fn declared<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    ask: ListenerAsk<wz_capi_port::OrderCallback<wz_capi_port::PortCallbacks>>,
) -> Told {
    let made: Result<EntityRow, _> = engine
        .declare_entity_on_wire(KEY, WireKey::literal(), None, ask)
        .map(|made| made.id);
    match made {
        Ok(_) => Told::Taken,
        Err(wz_capi_port::Refusal::Closed) => Told::Closed,
        Err(other) => panic!("a declaration beside a close came to {other:?}"),
    }
}

/// What the program carries a session's one link over: the world's stream or its datagrams.
enum Wire {
    Stream(SimStream),
    Datagrams(SimUdpSocket),
}

/// The program of a session whose one link is to the stand-in, over a [`Wire`].
#[derive(Default)]
struct Port(Mutex<Option<(LinkHandle, Wire)>>);

/// [`Port`] as the session's transport calls it.
struct Calls(Arc<Port>);

impl AppPort for Calls {
    fn open(&self, link: LinkHandle, kind: AppLinkKind, _locator: &str) -> ProgramOpen {
        let wire = match kind {
            AppLinkKind::StreamDial => Wire::Stream(
                SimTcpDial::on(SESSION_HOST)
                    .dial(STAND_IN_AT)
                    .expect("the stand-in listens"),
            ),
            AppLinkKind::Datagram => Wire::Datagrams(
                SimUdpSocket::bind(SocketAddr::new(SESSION_HOST, 0)).expect("a free port"),
            ),
            other => panic!("the session dials one link: {other:?}"),
        };
        *self.0 .0.lock() = Some((link, wire));
        ProgramOpen::Up
    }

    fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        match &*self.0 .0.lock() {
            Some((_, Wire::Stream(stream))) => {
                ProgramSend::Wrote(stream.write(bytes).expect("the stream is up"))
            }
            Some((_, Wire::Datagrams(socket))) => {
                socket
                    .send_to(STAND_IN_AT, bytes)
                    .expect("the world takes a datagram");
                ProgramSend::Wrote(bytes.len())
            }
            None => ProgramSend::Closed,
        }
    }

    fn close(&self, _link: LinkHandle) {
        if let Some((_, Wire::Stream(stream))) = self.0 .0.lock().take() {
            stream.shutdown();
        }
    }
}

impl Port {
    /// Hand `transport` what the stand-in wrote.
    fn hands_in(&self, transport: &TransportHold) {
        let mut buf = [0; 2_048];
        loop {
            let read = match &*self.0.lock() {
                // SAFETY: the port reads its wire here alone.
                Some((link, Wire::Stream(stream))) => stream
                    .try_read_by(unsafe { ReadRight::of_one_socket() }, &mut buf)
                    .ok()
                    .flatten()
                    .map(|len| (*link, len)),
                // SAFETY: as above.
                Some((link, Wire::Datagrams(socket))) => socket
                    .try_recv_by(unsafe { ReadRight::of_one_socket() }, &mut buf)
                    .ok()
                    .flatten()
                    .map(|received| (*link, received.len)),
                None => None,
            };
            let Some((link, len @ 1..)) = read else {
                return;
            };
            transport
                .received(link, &buf[..len], None)
                .expect("room for what the stand-in wrote");
        }
    }
}

/// Over what a session's one link runs, and who waits for it.
#[derive(Debug, Clone, Copy)]
enum Over {
    /// The world's TCP, waited for by the engine.
    Tcp,
    /// The world's TCP, dialled by the peer to the session, which listens.
    #[cfg(all(feature = "lease-beside-read", feature = "listen"))]
    TcpListened,
    /// The world's TCP, read by the session's own read task, which the close stops.
    #[cfg(feature = "lease-beside-read")]
    TcpRead,
    /// The world's TCP, stepped by the program.
    TcpStepped,
    /// A stream of the program's transport, stepped by the thread that closes the session.
    Program,
    /// Datagrams of the program's transport, stepped so.
    ProgramDatagrams,
}

/// Step `engine` and turn the world, `between` after each, until its link is up.
fn up<L: CoopLinks + 'static>(sim: &Sim, engine: &Session<L, SetClock>, between: impl Fn()) {
    let up = (0..STEPS).any(|_| {
        SessionDrive::step_once(engine, 0).expect("the handshake is under way");
        sim.turn();
        between();
        engine.faces_up() == 1
    });
    assert!(up, "CONTROL: the program's steps bring the link up");
}

/// The scene of `engine`, whose link to `router` is up; `rests` brings the world to rest with it.
fn scene<L: CoopLinks + 'static>(
    router: StandIn,
    engine: EngineHold<Session<L, SetClock>>,
    rests: impl Fn(&Session<L, SetClock>),
) -> Scene<L> {
    let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
    let slot = Arc::clone(&kept);
    let session = EngineHold::downgrade(&engine);
    engine
        .declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            ListenerAsk::queryable(
                Locality::Remote,
                false,
                false,
                QueryableSink::shared(move |_, row, _| {
                    let engine = session.upgrade().expect("the session answers its query");
                    *slot.lock() = engine.keep_query(row).expect("room to keep the query");
                }),
            ),
        )
        .expect("the session declares its queryable");
    let publisher = engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            KEY,
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some(KEY),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("the session declares its publisher's filter")
        .id;
    router.send(Command::DeclareSubscriber(9, KEY));
    router.send(Command::Query(1, KEY));
    rests(&engine);
    assert_eq!(publishers_put(&engine, publisher), Told::Taken);
    rests(&engine);
    let query = kept.lock().take();
    Scene {
        router,
        engine,
        publisher,
        query: query.expect("CONTROL: the queryable keeps the peer's query"),
    }
}

/// The call made on a thread of its own as the session of its scene closes: what it was told is
/// what became of it, whichever comes first.
struct BesideTheClose(Call);

impl Act for BesideTheClose {
    type Out = ();

    fn on<L: CoopLinks + 'static>(self, sim: &Sim, scene: Scene<L>, over: Over) {
        made_beside_its_close(sim, scene, self.0, over);
    }
}

fn made_beside_its_close<L: CoopLinks + 'static>(
    sim: &Sim,
    scene: Scene<L>,
    call: Call,
    over: Over,
) {
    let Scene {
        router,
        engine,
        publisher,
        query,
    } = scene;
    let before = router.seen(|seen| (call.heard(seen), seen.pushes));
    let told = scope(|threads| {
        let beside = threads.spawn(|| {
            if engine.life().is_closed() {
                Told::Closed
            } else {
                call.make(&engine, publisher, query)
            }
        });
        let other = threads.spawn(|| {
            if engine.life().is_closed() {
                Told::Closed
            } else {
                write(&engine, PublishOptions::put())
            }
        });
        SessionDrive::close(&*engine);
        (beside.join(), other.join())
    });
    sim.turns_to_rest();
    let after = router.seen(|seen| (call.heard(seen), seen.pushes));
    let taken = |told| usize::from(told == Told::Taken);
    let pushes = matches!(call, Call::Put | Call::Delete | Call::PublishersPut);
    let both = taken(told.0) + taken(told.1);
    let expected = if pushes {
        (both, both)
    } else {
        (taken(told.0), taken(told.1))
    };
    assert_eq!(
        (after.0 - before.0, after.1 - before.1),
        expected,
        "{call:?} and a put over {over:?}, told {told:?}"
    );
}

/// What a link of the program's transport queues here: a whole batch, and more than the calls send.
const QUEUE: usize = 128 * 1024;

/// Where the session listens that its peer dials, and the peer's host.
#[cfg(all(feature = "lease-beside-read", feature = "listen"))]
const LISTENER_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);
#[cfg(all(feature = "lease-beside-read", feature = "listen"))]
const DIALLER_HOST: u8 = 3;

/// What a test does with a session whose scene stands, over whichever links it runs.
trait Act {
    type Out;

    fn on<L: CoopLinks + 'static>(self, sim: &Sim, scene: Scene<L>, over: Over) -> Self::Out;
}

/// `act` on the scene of a session over `over`.
fn on_scene<A: Act>(sim: &Sim, over: Over, act: A) -> A::Out {
    let config = sim.config();
    #[cfg(all(feature = "lease-beside-read", feature = "listen"))]
    if matches!(over, Over::TcpListened) {
        let config = config
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .listen(vec![format!("tcp/{LISTENER_AT}")]);
        // Its peer dials it once it stands, so no call waits for that link.
        let engine = sim.open_ip_begun(config);
        let peer = sim.tcp_stand_in_dialling_with(
            host(DIALLER_HOST),
            LISTENER_AT,
            ROUTER_ZID,
            WhatAmI::Peer,
            CatchAll::Held,
        );
        sim.reads_until(&engine, "CONTROL: the peer's link", || {
            sim.turn();
            engine.faces_up() == 1
        });
        let scene = scene(peer, engine, |engine| sim.rest(engine));
        return act.on(sim, scene, over);
    }
    let (router, kind) = match over {
        Over::ProgramDatagrams => (sim.stand_in(CatchAll::Held), "udp"),
        _ => {
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
            (router, "tcp")
        }
    };
    let mut config = config.dial(vec![format!("{kind}/{STAND_IN_AT}")]);
    if !matches!(over, Over::Program | Over::ProgramDatagrams) {
        // One the program steps is opened by its steps, and any other by a call that waits.
        let engine = if matches!(over, Over::TcpStepped) {
            let engine = sim.open_ip_begun(config);
            up(sim, &engine, || ());
            engine
        } else {
            sim.open_ip(config)
        };
        let scene = scene(router, engine, |engine| sim.rest(engine));
        return act.on(sim, scene, over);
    }
    // Every run lays out its link's queue: the room these calls need, where the build's own bound
    // may be stated.
    let _ = (config.limits).select_app_link_queue_bytes(Quota::at_most(QUEUE));
    let port = Arc::new(Port::default());
    let transport = AppTransport::over_port(
        AppLinkTable::new(),
        Calls(Arc::clone(&port)),
        Some(crate::calling_thread),
    );
    let links =
        SessionTransport::new(transport.clone(), &config.limits).driven_on(crate::calling_thread());
    let engine = sim.open_begun_over(app_links(links).waited_by_owner(), config);
    let hands_in = || port.hands_in(&transport);
    up(sim, &engine, hands_in);
    let scene = scene(router, engine, |engine| {
        let rested = (0..STEPS).any(|_| {
            let at_rest = sim.rests(engine);
            SessionDrive::step_once(engine, 0).expect("the session stands");
            sim.turn();
            hands_in();
            at_rest && sim.rests(engine)
        });
        assert!(rested, "CONTROL: the program's steps leave nothing to do");
    });
    let out = act.on(sim, scene, over);
    transport.end_drive(crate::calling_thread());
    out
}

/// `call` beside the close of a session over the links whose sends differ, under every schedule: the
/// forms that read otherwise, or were opened otherwise, are walked by the named orders.
fn told_what_became_of_it(call: Call) {
    for over in [
        Over::Tcp,
        Over::TcpStepped,
        Over::Program,
        Over::ProgramDatagrams,
    ] {
        every_schedule(move |sim| on_scene(sim, over, BesideTheClose(call)));
    }
}

#[test]
fn a_put_beside_a_close() {
    told_what_became_of_it(Call::Put);
}

#[test]
fn a_delete_beside_a_close() {
    told_what_became_of_it(Call::Delete);
}

#[test]
fn a_publishers_put_beside_a_close() {
    told_what_became_of_it(Call::PublishersPut);
}

#[test]
fn a_get_beside_a_close() {
    told_what_became_of_it(Call::Get);
}

#[test]
fn a_reply_beside_a_close() {
    told_what_became_of_it(Call::Reply);
}

#[test]
fn a_declaration_beside_a_close() {
    told_what_became_of_it(Call::Subscriber);
}

#[test]
fn a_token_beside_a_close() {
    told_what_became_of_it(Call::Token);
}
