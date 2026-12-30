// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a call beside the session's close is answered, under every schedule of the two threads: one
//! told it was taken was heard by the peer, and one the close came before is told the session is
//! closed. Each call is made as its door makes it, the session's life read first
//! (`Session::life`), on a session the engine waits for, on one its program steps, and on one over
//! the program's transport, whose links hold what another thread than the drive thread sends.

use std::net::SocketAddr;
#[cfg(feature = "lease-beside-read")]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[cfg(feature = "lease-beside-read")]
use wz_capi_port::ReadTaskStartRefused;
use wz_capi_port::{
    EntityRow, FanoutError, FilterId, FilterPlane, FilteredPut, ListenerAsk, QueryRow,
    QueryableSink, SessionDrive, SubscriberSink, WireKey,
};
use wz_host_sync::model::scope;
use wz_host_sync::Mutex;
#[cfg(feature = "lease-beside-read")]
use wz_host_sync::Parker;
#[cfg(feature = "lease-beside-read")]
use wz_platform::os;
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

use super::super::get::{ask, remote_get};
#[cfg(feature = "lease-beside-read")]
use super::super::sim::in_one_order;
use super::super::sim::{
    every_schedule, SetClock, Sim, SimStream, SimTcpDial, SimUdpSocket, StandIn, SESSION_HOST,
    STAND_IN_AT,
};
use super::super::{app_links, put_by_door, CatchAll, Command, Seen, ROUTER_ZID};
#[cfg(feature = "lease-beside-read")]
use crate::engine::ReaderBody;
use crate::{CoopConfig, CoopLinks, EngineHold, Session};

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

/// The read task of a session, started and to be run where the test says.
#[cfg(feature = "lease-beside-read")]
struct ReadTask<L: CoopLinks + 'static> {
    body: ReaderBody<L, SetClock>,
    /// The thread the session joins for the task's, which ends as the run does.
    ended: Arc<Parker>,
}

#[cfg(feature = "lease-beside-read")]
impl<L: CoopLinks + 'static> ReadTask<L> {
    /// Start the read task of `engine`, its run left to [`Self::run`].
    fn started(engine: &Session<L, SetClock>) -> Self {
        let made = Mutex::new(None);
        let ended = Arc::<Parker>::default();
        engine
            .start_reader(false, |body| {
                let mut first = made.lock();
                if first.is_some() {
                    // A team's other threads read nothing: the world is not theirs.
                    return os::spawn(move || drop(body))
                        .map_err(|_| ReadTaskStartRefused::NoThread);
                }
                *first = Some(body);
                let ended = Arc::clone(&ended);
                os::spawn(move || ended.park()).map_err(|_| ReadTaskStartRefused::NoThread)
            })
            .expect("the read task starts");
        let body = made.lock().take().expect("the start gave its body");
        Self { body, ended }
    }

    /// Run the task until it is stopped.
    fn run(self) {
        self.body.run();
        self.ended.unpark();
    }
}

/// `call` made on a thread of its own as the session of `scene` closes: what it was told is what
/// became of it, whichever comes first.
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
    #[cfg(feature = "lease-beside-read")]
    let read = matches!(over, Over::TcpRead).then(|| {
        sim.waits_sleep();
        ReadTask::started(&engine)
    });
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
        // The world is this thread's, so the task's run is too, and the close is another's.
        #[cfg(feature = "lease-beside-read")]
        if let Some(read) = read {
            let closing = threads.spawn(|| SessionDrive::close(&*engine));
            read.run();
            closing.join();
            return (beside.join(), other.join());
        }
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

/// `call` as its door makes it.
#[cfg(feature = "lease-beside-read")]
fn by_door<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    call: Call,
    publisher: FilterId,
    query: QueryRow,
) -> Told {
    if engine.life().is_closed() {
        return Told::Closed;
    }
    call.make(engine, publisher, query)
}

/// [`by_door`], and where it was told of the close, every call of its thread after it, each told so.
#[cfg(feature = "lease-beside-read")]
fn by_door_and_after<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    call: Call,
    publisher: FilterId,
    query: QueryRow,
) -> Told {
    let told = by_door(engine, call, publisher, query);
    if told == Told::Closed {
        for after in CALLS {
            assert_eq!(
                by_door(engine, after, publisher, query),
                Told::Closed,
                "{after:?} behind {call:?}, which was told of the close"
            );
        }
    }
    told
}

/// Where a named order of a call and a close has its threads stand (`stand_back_after`).
#[cfg(feature = "lease-beside-read")]
#[derive(Debug, Clone, Copy)]
enum Stands {
    /// The call stands after so many steps while a put of another thread is made and answered, and
    /// the close is called behind that answer.
    BesideAPut(usize),
    /// The call stands after so many steps, the close after so many of its own, and the call goes
    /// on to its end before the close does.
    AmidTheClose(usize, usize),
    /// A put of another thread stands after so many steps, the call is made behind it, the close is
    /// called once the call ended or waits, and the put goes on once the close waits too.
    BehindAPut(usize),
}

/// How long a call that stands beside a put does not go on at all: past every wait of the close
/// for it that has a bound.
#[cfg(feature = "lease-beside-read")]
const STILL_NS: u64 = 3_600_000_000_000;

/// How long a put a call is made behind does not go on: until the close waits, and short of any
/// bound of its wait.
#[cfg(feature = "lease-beside-read")]
const HOLDS_NS: u64 = 10_000_000;

/// `call` and a close in the order `stands` names: whether the thread that stands first did, and
/// whether the close stood, or, behind a put, began before the call was answered.
#[cfg(feature = "lease-beside-read")]
fn made_in_order(call: Call, stands: Stands) -> (bool, bool) {
    use wz_host_sync::model::{stand_back_after, stood_back};

    in_one_order(move |sim| {
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let config = (sim.config())
            .with(|config| CoopConfig {
                whatami: wz_session_core::WhatAmI::Peer,
                ..config
            })
            .dial(vec![format!("tcp/{STAND_IN_AT}")]);
        let Scene {
            router,
            engine,
            publisher,
            query,
        } = scene(router, sim.open_ip(config), |engine| sim.rest(engine));
        let before = router.seen(|seen| (call.heard(seen), seen.pushes));
        // The close's own sleeps pass the time a thread stands for.
        sim.waits_sleep();
        // A call the close goes on past stands until the close waits for it alone.
        let (first, steps, still_ns) = match stands {
            Stands::BesideAPut(steps) => (call, steps, STILL_NS),
            Stands::AmidTheClose(steps, _) => (call, steps, 0),
            Stands::BehindAPut(steps) => (Call::Put, steps, HOLDS_NS),
        };
        let began = AtomicBool::new(false);
        let (told, put, called, closed) = scope(|threads| {
            let beside = threads.spawn(|| {
                stand_back_after(steps, still_ns);
                let told = by_door_and_after(&engine, first, publisher, query);
                (told, stood_back())
            });
            let stands_behind = || {
                stand_back_after(0, 0);
                wz_host_sync::model::switch_point();
            };
            let (other, closed) = match stands {
                Stands::BesideAPut(_) => {
                    let other = threads.spawn(|| by_door(&engine, Call::Put, publisher, query));
                    let other = other.join();
                    assert_eq!(other, Told::Taken, "CONTROL: the session stands");
                    SessionDrive::close(&*engine);
                    (Some(other), stood_back())
                }
                Stands::AmidTheClose(_, steps) => {
                    stands_behind();
                    stand_back_after(steps, 0);
                    SessionDrive::close(&*engine);
                    (None, stood_back())
                }
                Stands::BehindAPut(_) => {
                    let other = threads.spawn(|| {
                        let told = by_door_and_after(&engine, call, publisher, query);
                        (told, began.load(Ordering::Relaxed))
                    });
                    stands_behind();
                    began.store(true, Ordering::Relaxed);
                    SessionDrive::close(&*engine);
                    let (told, crossed) = other.join();
                    (Some(told), crossed)
                }
            };
            let (told, called) = beside.join();
            match stands {
                Stands::BehindAPut(_) => (other.unwrap_or(told), Some(told), called, closed),
                _ => (told, other, called, closed),
            }
        });
        sim.turns_to_rest();
        let after = router.seen(|seen| (call.heard(seen), seen.pushes));
        let taken = |told| usize::from(told == Told::Taken);
        let puts = put.map_or(0, taken);
        let expected = if matches!(call, Call::Put | Call::Delete | Call::PublishersPut) {
            (taken(told) + puts, taken(told) + puts)
        } else {
            (taken(told), puts)
        };
        assert_eq!(
            (after.0 - before.0, after.1 - before.1),
            expected,
            "{call:?} standing as {stands:?} says, told {told:?}, a put {put:?}"
        );
        (called, closed)
    })
}

/// What a link of the program's transport queues here: a whole batch, and more than the calls send.
const QUEUE: usize = 128 * 1024;

/// `call` beside the close of a session over each of [`Over`].
fn told_what_became_of_it(call: Call) {
    for over in [
        Over::Tcp,
        #[cfg(feature = "lease-beside-read")]
        Over::TcpRead,
        Over::TcpStepped,
        Over::Program,
        Over::ProgramDatagrams,
    ] {
        #[cfg(feature = "lease-beside-read")]
        if matches!(over, Over::TcpRead) {
            continue;
        }
        every_schedule(move |sim| {
            let (router, kind) = match over {
                Over::ProgramDatagrams => (sim.stand_in(CatchAll::Held), "udp"),
                _ => {
                    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
                    (router, "tcp")
                }
            };
            let config = sim
                .config()
                .with(|config| CoopConfig {
                    whatami: wz_session_core::WhatAmI::Peer,
                    ..config
                })
                .dial(vec![format!("{kind}/{STAND_IN_AT}")]);
            match over {
                Over::TcpStepped => {
                    let engine = sim.open_ip_begun(config);
                    up(sim, &engine, || ());
                    let scene = scene(router, engine, |engine| sim.rest(engine));
                    made_beside_its_close(sim, scene, call, over);
                }
                // A session its opener waited for, read by its task or by the test.
                _ if !matches!(over, Over::Program | Over::ProgramDatagrams) => {
                    let scene = scene(router, sim.open_ip(config), |engine| sim.rest(engine));
                    made_beside_its_close(sim, scene, call, over);
                }
                _ => {
                    // Every run lays out its link's queue: the room these calls need, where the
                    // build's own bound may be stated.
                    let mut config = config;
                    let _ = (config.limits).select_app_link_queue_bytes(Quota::at_most(QUEUE));
                    let port = Arc::new(Port::default());
                    let transport = AppTransport::over_port(
                        AppLinkTable::new(),
                        Calls(Arc::clone(&port)),
                        Some(crate::calling_thread),
                    );
                    let links = SessionTransport::new(transport.clone(), &config.limits)
                        .driven_on(crate::calling_thread());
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
                    made_beside_its_close(sim, scene, call, over);
                    transport.end_drive(crate::calling_thread());
                }
            }
        });
    }
}

/// The calls whose orders with a close are named here.
#[cfg(feature = "lease-beside-read")]
const CALLS: [Call; 7] = [
    Call::Put,
    Call::Delete,
    Call::PublishersPut,
    Call::Get,
    Call::Reply,
    Call::Subscriber,
    Call::Token,
];

/// Every put answered before the close began reaches the peer, wherever a call of another thread
/// stands meanwhile: each step of the call is one it stands at. Turned red by a close that ends the
/// link behind what a call left to another's.
#[cfg(feature = "lease-beside-read")]
#[test]
fn a_put_answered_before_the_close_is_heard_wherever_another_call_stands() {
    for call in CALLS {
        let steps = (0..).take_while(|at| made_in_order(call, Stands::BesideAPut(*at)).0);
        assert!(steps.count() > 0, "CONTROL: {call:?} stood");
    }
}

/// How many steps of a close lie between two at which it stands for one step of a call.
#[cfg(feature = "lease-beside-read")]
const CLOSE_STRIDE: usize = 29;

/// A call that goes on to its end amid the close is heard or told of the close, wherever each stands
/// as the other goes on. Turned red by a close that marks the session and looks at its links in two
/// steps a call ends between.
#[cfg(feature = "lease-beside-read")]
#[test]
fn a_call_that_ends_amid_the_close_is_heard_or_told_of_it() {
    for call in CALLS {
        for at in 0.. {
            let mut stood = false;
            for close_at in (at % CLOSE_STRIDE..).step_by(CLOSE_STRIDE) {
                let (called, closed) = made_in_order(call, Stands::AmidTheClose(at, close_at));
                stood |= called;
                if !closed {
                    break;
                }
            }
            if !stood {
                break;
            }
        }
    }
}

/// A call that waits behind a put of another thread as the close begins is heard or told of the
/// close, wherever that put stands. Turned red by a call answered taken whose link the close ended
/// before it had its turn there.
#[cfg(feature = "lease-beside-read")]
#[test]
fn a_call_behind_a_put_the_close_overtakes_is_heard_or_told_of_it() {
    for call in CALLS {
        let mut waited = 0;
        for at in 0.. {
            let (stood, crossed) = made_in_order(call, Stands::BehindAPut(at));
            waited += usize::from(crossed);
            if !stood {
                break;
            }
        }
        assert!(waited > 0, "CONTROL: {call:?} waited behind the put");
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
