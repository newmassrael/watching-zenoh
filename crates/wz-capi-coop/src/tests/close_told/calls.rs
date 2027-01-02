// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a call beside the session's close is answered, under every schedule of the two threads: one
//! told it was taken was heard by the peer, and one the close came before is told the session is
//! closed. Each call is made as its door makes it, the session's life read first
//! (`Session::life`), on a session the engine waits for, on one its program steps, and on one over
//! the program's transport, whose links hold what another thread than the drive thread sends
//! (`program`). The searches of a process take turns, so the two halves are legs of two builds.

#[cfg(all(feature = "app-transport", feature = "lease-beside-read"))]
use std::net::SocketAddr;
use std::sync::Arc;

#[cfg(feature = "key-matching-listener")]
use wz_capi_port::MatchingSink;
use wz_capi_port::{
    EntityRow, FanoutError, FilterId, FilterPlane, FilteredPut, GetOf, GetOrder, ListenerAsk,
    LivelinessSink, QueryRow, QueryableSink, ReplyCallback, Retraction, SessionDrive,
    SubscriberSink, WireKey,
};
use wz_host_sync::model::scope;
use wz_host_sync::Mutex;
use wz_host_sync::Parker;
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::link_restriction::EntityLinks;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::query_sink::{AnswerParts, ReplyError, ReplyFrom};
use wz_session_core::session_tables::KeyexprHandle;
#[cfg(all(feature = "app-transport", feature = "lease-beside-read"))]
use wz_session_core::WhatAmI;

use super::super::get::{ask, remote_get};
use super::super::sim::{every_schedule, SetClock, Sim, StandIn, STAND_IN_AT};
#[cfg(all(feature = "app-transport", feature = "lease-beside-read"))]
use super::super::sim::{host, SESSION_HOST};
use super::super::{put_by_door, CatchAll, Command, Seen, Stated, ROUTER_ZID};
#[cfg(all(feature = "app-transport", feature = "lease-beside-read"))]
use crate::CoopConfig;
use crate::{CoopLinks, EngineHold, Session};

#[cfg(all(feature = "app-transport", feature = "lease-beside-read"))]
mod orders;
#[cfg(feature = "app-transport")]
mod program;

/// The key a call declares alone, and the one of the subscriber a call retracts.
const KEY_ALONE: &str = "demo/close/alone";
/// The key the calls name.
const KEY: &str = "demo/close/call";
/// The key the scene holds a declaration of.
const KEY_HELD: &str = "demo/close/held";

/// The most steps the open of a session its program steps takes.
const STEPS: usize = 16;

/// A session with its one link up and at rest, and what the calls name of it.
struct Scene<L: CoopLinks + 'static> {
    router: StandIn,
    engine: EngineHold<Session<L, SetClock>>,
    names: Names,
}

/// What the calls name of a session.
#[derive(Clone, Copy)]
struct Names {
    /// A publisher's filter, on the key its peer subscribes to, whose puts went before.
    publisher: FilterId,
    /// A query of the peer's its queryable keeps.
    query: QueryRow,
    /// A subscriber its peer was told of, on a key of its own.
    subscriber: EntityRow,
    /// A querier's filter, on the key its peer declares a queryable of.
    querier: FilterId,
    /// A key's declaration its peer was told of, with one holder.
    key: KeyexprHandle,
}

/// What a call came to, as its door tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Told {
    Taken,
    Closed,
    /// The link had no room for a put, which its door says and its peer does not hear.
    NoRoom,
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
    /// The declaration of a key.
    Key,
    /// The retraction of the scene's subscriber.
    Retraction,
    /// A get of the scene's querier.
    QueriersGet,
    Queryable,
    /// What a publisher's declaration asks of its peer, which its puts are judged by.
    WriteFilter,
    LivelinessSubscriber,
    /// A matching listener on a key, which asks an Interest of its own.
    #[cfg(feature = "key-matching-listener")]
    MatchingListener,
    /// The tokens alive on a key asked of the peer.
    #[cfg(feature = "liveliness-get")]
    TokensGet,
    /// The scene's subscriber told again.
    Redeclaration,
    /// Everything the session holds told again.
    RedeclarationOfAll,
    /// The scene's subscriber changed to hear its session alone, which its peer is told as a
    /// retraction.
    #[cfg(feature = "entity-change")]
    Change,
    /// The last hold of the scene's key given back.
    KeyRelease,
}

/// Every call.
const CALLS: &[Call] = &[
    Call::Put,
    Call::Delete,
    Call::PublishersPut,
    Call::Get,
    Call::Reply,
    Call::Subscriber,
    Call::Token,
    Call::Key,
    Call::Retraction,
    Call::QueriersGet,
    Call::Queryable,
    Call::WriteFilter,
    Call::LivelinessSubscriber,
    #[cfg(feature = "key-matching-listener")]
    Call::MatchingListener,
    #[cfg(feature = "liveliness-get")]
    Call::TokensGet,
    Call::Redeclaration,
    Call::RedeclarationOfAll,
    #[cfg(feature = "entity-change")]
    Call::Change,
    Call::KeyRelease,
];

impl Call {
    /// Every link has room for this call, which was `told` so, and for a put beside it, told `put`,
    /// but one of the program's behind everything told again: such a link holds one batch of what
    /// other threads send, and the frame all of it left in takes no message more.
    fn judge_room(self, over: Over, told: Told, put: Told) {
        let filled = matches!(self, Self::RedeclarationOfAll) && over.is_the_programs();
        assert!(
            told != Told::NoRoom && (put != Told::NoRoom || filled),
            "{self:?} told {told:?} over {over:?}, a put {put:?}"
        );
    }

    fn make<L: CoopLinks + 'static>(self, engine: &Session<L, SetClock>, names: Names) -> Told {
        match self {
            Self::Put => write(engine, PublishOptions::put()),
            Self::Delete => write(engine, PublishOptions::del()),
            Self::PublishersPut => publishers_put(engine, names.publisher),
            Self::Get => match ask(engine, KEY, &remote_get(), None).0 {
                Ok(_) => Told::Taken,
                Err(wz_capi_port::Refusal::Closed) => Told::Closed,
                Err(other) => panic!("a get beside a close came to {other:?}"),
            },
            Self::Reply => {
                let parts = AnswerParts::keyed(KEY, b"beside");
                match engine.reply_query(names.query, KEY, &(&parts).into(), ReplyFrom::default()) {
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
            Self::Key => match engine.acquire_keyexpr_on_links(KEY_ALONE, EntityLinks::ANY) {
                // The close lets go of the declaration, whoever holds it.
                Ok(_hold) => Told::Taken,
                Err(wz_capi_port::Refusal::Closed) => Told::Closed,
                Err(other) => panic!("a key's declaration beside a close came to {other:?}"),
            },
            Self::Retraction => ended(engine.undeclare_entity(names.subscriber)),
            Self::QueriersGet => {
                let options = remote_get();
                asked(engine, GetOf::Query(options.ask()), Some(names.querier))
            }
            Self::Queryable => declared(
                engine,
                ListenerAsk::queryable(
                    Locality::Any,
                    false,
                    false,
                    QueryableSink::shared(|_, _, _| ()),
                ),
            ),
            Self::WriteFilter => {
                came_to(filter(engine, FilterPlane::Subscribers, KEY_ALONE).map(|_| ()))
            }
            Self::LivelinessSubscriber => declared(
                engine,
                ListenerAsk::liveliness_subscriber(false, LivelinessSink::shared(|_| ())),
            ),
            #[cfg(feature = "key-matching-listener")]
            Self::MatchingListener => came_to(
                engine
                    .declare_matching_listener(
                        FilterPlane::Subscribers,
                        KEY_ALONE,
                        MatchingSink::shared(|_| ()),
                        false,
                    )
                    .map(|_| ()),
            ),
            #[cfg(feature = "liveliness-get")]
            Self::TokensGet => asked(engine, GetOf::tokens(0), None),
            Self::Redeclaration => told_again(engine.redeclare_entity(names.subscriber)),
            Self::RedeclarationOfAll => told_again(engine.redeclare()),
            #[cfg(feature = "entity-change")]
            Self::Change => {
                let alone = wz_capi_port::SettingsChange {
                    origin: Some(Locality::SessionLocal),
                    ..Default::default()
                };
                match engine.change_entity(names.subscriber, alone) {
                    Ok(()) => Told::Taken,
                    Err(wz_capi_port::ChangeRefusal::Closed) => Told::Closed,
                    other => panic!("a change beside a close came to {other:?}"),
                }
            }
            Self::KeyRelease => ended(engine.release_keyexpr(names.key)),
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
            Self::Key => seen.keyexprs.len(),
            Self::Retraction => seen.undeclared_subscribers.len(),
            Self::QueriersGet => seen.queries,
            Self::Queryable => seen.queryables.len(),
            // One a close ends names no kind to ask of.
            Self::WriteFilter | Self::LivelinessSubscriber => asks(seen),
            #[cfg(feature = "key-matching-listener")]
            Self::MatchingListener => asks(seen),
            #[cfg(feature = "liveliness-get")]
            Self::TokensGet => asks(seen),
            Self::Redeclaration => seen.declares,
            // The scene's one key is told with the rest.
            Self::RedeclarationOfAll => seen.keyexprs.len(),
            #[cfg(feature = "entity-change")]
            Self::Change => seen.undeclared_subscribers.len(),
            Self::KeyRelease => seen.undeclared_keyexprs.len(),
        }
    }
}

/// How many Interests the peer was asked, an Interest's end left out.
fn asks(seen: &Seen) -> usize {
    seen.interest_shapes.iter().flatten().count()
}

/// What a redeclaration over the scene's one link came to.
fn told_again(links: Result<usize, wz_capi_port::RedeclareRefusal>) -> Told {
    match links {
        Ok(1) => Told::Taken,
        Err(wz_capi_port::RedeclareRefusal::Closed) => Told::Closed,
        other => panic!("a redeclaration beside a close came to {other:?}"),
    }
}

/// What a retraction came to.
fn ended(came_to: Retraction) -> Told {
    match came_to {
        Retraction::Retracted => Told::Taken,
        Retraction::Closed => Told::Closed,
        other => panic!("a retraction beside a close came to {other:?}"),
    }
}

/// What the declaration of something no one ends again came to.
fn came_to(made: Result<(), wz_capi_port::Refusal>) -> Told {
    match made {
        Ok(()) => Told::Taken,
        Err(wz_capi_port::Refusal::Closed) => Told::Closed,
        Err(other) => panic!("a declaration beside a close came to {other:?}"),
    }
}

/// What a get of `of`, through the querier of `filter` where there is one, came to.
fn asked<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    of: GetOf<'_>,
    filter: Option<FilterId>,
) -> Told {
    let wire = WireKey::literal();
    let order = GetOrder {
        filter,
        ..GetOrder::plain(KEY, &wire, of)
    };
    came_to(
        engine
            .issue_get(&order, None, ReplyCallback::shared(|_| ()))
            .map(|_| ()),
    )
}

/// A write filter on `key` that asks its Interest of the peer.
fn filter<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    plane: FilterPlane,
    key: &str,
) -> Result<FilterId, wz_capi_port::Refusal> {
    engine
        .declare_write_filter(
            plane,
            key,
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some(key),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .map(|made| made.id)
}

/// `sent` as the C door of a write tells it.
fn write_told(sent: FilteredPut) -> Told {
    match sent {
        FilteredPut::Sent(Ok(_)) | FilteredPut::Suppressed => Told::Taken,
        FilteredPut::Sent(Err(FanoutError::SessionClosed)) => Told::Closed,
        FilteredPut::Sent(Err(FanoutError::NoRoom)) => Told::NoRoom,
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
    came_to(
        engine
            .declare_entity_on_wire(KEY, WireKey::literal(), None, ask)
            .map(|_| ()),
    )
}

/// Over what a session's one link runs, and who waits for it.
#[derive(Debug, Clone, Copy)]
enum Over {
    /// The world's TCP, waited for by the engine.
    Tcp,
    /// The world's TCP, dialled by the peer to the session, which listens.
    #[cfg(all(feature = "app-transport", feature = "lease-beside-read"))]
    TcpListened,
    /// The world's TCP, read by the session's own read task, which the close stops.
    #[cfg(all(feature = "app-transport", feature = "lease-beside-read"))]
    TcpRead,
    /// The world's TCP, stepped by the program.
    TcpStepped,
    /// A stream of the program's transport, stepped by the thread that closes the session.
    #[cfg(feature = "app-transport")]
    Program,
    /// Datagrams of the program's transport, stepped so.
    #[cfg(feature = "app-transport")]
    ProgramDatagrams,
    /// Datagrams of the program's transport, of a session the library drives: each thread writes what
    /// it sends in the program's own call.
    #[cfg(all(feature = "app-transport", feature = "lease-beside-read"))]
    ProgramDatagramsSent,
}

impl Over {
    /// Whether the link is of the program's own transport.
    fn is_the_programs(self) -> bool {
        #[cfg(all(feature = "app-transport", feature = "lease-beside-read"))]
        if matches!(self, Self::ProgramDatagramsSent) {
            return true;
        }
        #[cfg(feature = "app-transport")]
        return matches!(self, Self::Program | Self::ProgramDatagrams);
        #[cfg(not(feature = "app-transport"))]
        false
    }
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
    let publisher = filter(&engine, FilterPlane::Subscribers, KEY)
        .expect("the session declares its publisher's filter");
    let querier = filter(
        &engine,
        FilterPlane::Queryables {
            complete_required: false,
        },
        KEY,
    )
    .expect("the session declares its querier's filter");
    let subscriber = engine
        .declare_entity_on_wire(
            KEY_ALONE,
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(Locality::Any, SubscriberSink::shared(|_| ())),
        )
        .expect("the session declares its subscriber")
        .id;
    let (key, _) = engine
        .acquire_keyexpr_on_links(KEY_HELD, EntityLinks::ANY)
        .expect("the session declares its key")
        .into_parts();
    router.send(Command::DeclareSubscriber(9, KEY));
    router.send(Command::DeclareQueryable(10, KEY, true));
    router.send(Command::Query(1, KEY));
    rests(&engine);
    assert_eq!(publishers_put(&engine, publisher), Told::Taken);
    rests(&engine);
    let query = kept.lock().take();
    Scene {
        router,
        engine,
        names: Names {
            publisher,
            query: query.expect("CONTROL: the queryable keeps the peer's query"),
            subscriber,
            querier,
            key: key.expect("the hold names its row"),
        },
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
        names,
    } = scene;
    let before = router.seen(|seen| (call.heard(seen), seen.pushes));
    let told = scope(|threads| {
        let beside = threads.spawn(|| {
            if engine.life().is_closed() {
                Told::Closed
            } else {
                call.make(&engine, names)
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
    call.judge_room(over, told.0, told.1);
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

/// Where the session listens that its peer dials, and the peer's host.
#[cfg(all(feature = "app-transport", feature = "lease-beside-read"))]
const LISTENER_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);
#[cfg(all(feature = "app-transport", feature = "lease-beside-read"))]
const DIALLER_HOST: u8 = 3;

/// What a session states, each `None` where it states the scene's own.
#[derive(Clone, Copy, Default)]
struct States {
    lease_ms: Option<u64>,
    /// How long a message that may be dropped waits.
    wait_before_drop_us: Option<u64>,
}

/// What a test does with a session whose scene stands, over whichever links it runs.
trait Act {
    type Out;

    /// What the session states where it is not the scene's own.
    fn states(&self) -> States {
        States::default()
    }

    fn on<L: CoopLinks + 'static>(self, sim: &Sim, scene: Scene<L>, over: Over) -> Self::Out;
}

/// The config of a session that holds one link and no more: its open lays out what each face it
/// admits is lent, and writes all of it, so one that admits the build's own number spends a run on
/// links no scene has. It states `states`.
fn of_one_link(sim: &Sim, states: States) -> Stated {
    let mut config = sim.config();
    config.max_faces = 1;
    config.lease_ms = states.lease_ms.unwrap_or(config.lease_ms);
    let waits = &mut config.tx_queue.wait_before_drop_us;
    *waits = states.wait_before_drop_us.unwrap_or(*waits);
    config
}

/// `act` on the scene of a session over `over`.
fn on_scene<A: Act>(sim: &Sim, over: Over, act: A) -> A::Out {
    #[cfg(feature = "app-transport")]
    if over.is_the_programs() {
        return program::on_scene(sim, over, act);
    }
    let config = of_one_link(sim, act.states());
    #[cfg(all(feature = "app-transport", feature = "lease-beside-read"))]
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
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let config = config.dial(vec![format!("tcp/{STAND_IN_AT}")]);
    // One the program steps is opened by its steps, and any other by a call that waits.
    let engine = if matches!(over, Over::TcpStepped) {
        let engine = sim.open_ip_begun(config);
        up(sim, &engine, || ());
        engine
    } else {
        #[cfg(all(
            feature = "app-transport",
            feature = "lease-beside-read",
            feature = "local-subscriber"
        ))]
        {
            // Its put asks the session's own subscribers too, of which the scene has none.
            let policy = super::super::delivering_locally(&config);
            sim.open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
                .expect("the session opens")
        }
        #[cfg(not(all(
            feature = "app-transport",
            feature = "lease-beside-read",
            feature = "local-subscriber"
        )))]
        sim.open_ip(config)
    };
    let scene = scene(router, engine, |engine| sim.rest(engine));
    act.on(sim, scene, over)
}

/// `call` beside the close of a session over each of `forms`, under every schedule.
fn told_over(forms: [Over; 2], call: Call) {
    for over in forms {
        every_schedule(move |sim| on_scene(sim, over, BesideTheClose(call)));
    }
}

/// [`told_over`] the world's links whose sends differ: the forms that read otherwise, or were opened
/// otherwise, are walked by the named orders, and the program's links by their own tests.
fn told_what_became_of_it(call: Call) {
    told_over([Over::Tcp, Over::TcpStepped], call);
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

#[test]
fn a_keys_declaration_beside_a_close() {
    told_what_became_of_it(Call::Key);
}

#[test]
fn a_retraction_beside_a_close() {
    told_what_became_of_it(Call::Retraction);
}

#[test]
fn a_queriers_get_beside_a_close() {
    told_what_became_of_it(Call::QueriersGet);
}

#[test]
fn a_queryable_beside_a_close() {
    told_what_became_of_it(Call::Queryable);
}

#[test]
fn a_write_filter_beside_a_close() {
    told_what_became_of_it(Call::WriteFilter);
}

#[test]
fn a_liveliness_subscriber_beside_a_close() {
    told_what_became_of_it(Call::LivelinessSubscriber);
}

#[cfg(feature = "key-matching-listener")]
#[test]
fn a_matching_listener_beside_a_close() {
    told_what_became_of_it(Call::MatchingListener);
}

#[cfg(feature = "liveliness-get")]
#[test]
fn a_get_of_the_tokens_beside_a_close() {
    told_what_became_of_it(Call::TokensGet);
}

#[test]
fn a_redeclaration_beside_a_close() {
    told_what_became_of_it(Call::Redeclaration);
}

#[test]
fn a_redeclaration_of_all_beside_a_close() {
    told_what_became_of_it(Call::RedeclarationOfAll);
}

#[cfg(feature = "entity-change")]
#[test]
fn a_change_beside_a_close() {
    told_what_became_of_it(Call::Change);
}

#[test]
fn a_keys_release_beside_a_close() {
    told_what_became_of_it(Call::KeyRelease);
}

/// The call made once the close marked the session, which goes no further until the call returned.
#[derive(Clone, Copy)]
struct PastTheMark(Call);

impl Act for PastTheMark {
    type Out = ();

    fn on<L: CoopLinks + 'static>(self, sim: &Sim, scene: Scene<L>, over: Over) {
        let Scene {
            router,
            engine,
            names,
        } = scene;
        let Self(call) = self;
        let before = router.seen(|seen| call.heard(seen));
        let (marked, made) = (Arc::new(Parker::new()), Arc::new(Parker::new()));
        let (at_mark, at_made) = (Arc::clone(&marked), Arc::clone(&made));
        engine.takes.close_marked.set(Box::new(move |_| {
            at_mark.unpark();
            at_made.park();
        }));
        let told = scope(|threads| {
            let closing = threads.spawn(|| SessionDrive::close(&*engine));
            marked.park();
            let told = call.make(&engine, names);
            made.unpark();
            closing.join();
            told
        });
        sim.turns_to_rest();
        assert_eq!(told, Told::Closed, "{call:?} over {over:?}");
        let heard = router.seen(|seen| call.heard(seen)) - before;
        assert_eq!(heard, 0, "CONTROL: {call:?} over {over:?}");
    }
}

/// A call of a session its close marked, and did not let go of yet, is told the close. Turned red by a retraction whose row leaves the tables there, told no one,
/// and is answered retracted (`Session::undeclare_row_as`).
#[test]
fn a_call_past_the_closes_mark_is_told_the_close() {
    for &call in CALLS {
        every_schedule(move |sim| on_scene(sim, Over::Tcp, PastTheMark(call)));
    }
}

/// The call made while another thread holds its link's send place for longer than the close's last
/// writes wait, until the close marked the session: how many runs told it taken, and how many closed.
#[cfg(all(wz_face_places, wz_close_waits_place, debug_assertions))]
#[derive(Clone)]
struct BehindAHolder {
    call: Call,
    told: Arc<[std::sync::atomic::AtomicUsize; 2]>,
}

#[cfg(all(wz_face_places, wz_close_waits_place, debug_assertions))]
impl Act for BehindAHolder {
    type Out = ();

    fn on<L: CoopLinks + 'static>(self, sim: &Sim, scene: Scene<L>, over: Over) {
        let Scene {
            router,
            engine,
            names,
        } = scene;
        let call = self.call;
        let before = router.seen(|seen| call.heard(seen));
        let (held, marked) = (Parker::new(), Arc::new(Parker::new()));
        let marks = Arc::clone(&marked);
        engine
            .takes
            .close_marked
            .set(Box::new(move |_| marks.unpark()));
        let told = scope(|threads| {
            let holder = threads.spawn(|| {
                let ran = engine.holding_the_send_place_of(0, || {
                    held.unpark();
                    marked.park();
                });
                assert!(ran.is_some(), "CONTROL: the row has a link to hold");
            });
            held.park();
            let beside = threads.spawn(|| {
                if engine.life().is_closed() {
                    Told::Closed
                } else {
                    call.make(&engine, names)
                }
            });
            SessionDrive::close(&*engine);
            holder.join();
            beside.join()
        });
        sim.turns_to_rest();
        assert_eq!(
            router.seen(|seen| call.heard(seen)) - before,
            usize::from(told == Told::Taken),
            "{call:?} over {over:?}, told {told:?}"
        );
        call.judge_room(over, told, Told::Taken);
        let [taken, closed] = &*self.told;
        let count = if told == Told::Taken { taken } else { closed };
        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// A call that waits for its link's place as the close marks the session is told the close, as its
/// peer hears none of it from then on. Turned red, within the
/// search's bound and not by its samples, by one answered taken there (`Session::overtaken`, which
/// `Session::finish_plan` and `Session::redeclare_faces` answer by, and each reader of their
/// answers).
#[cfg(all(wz_face_places, wz_close_waits_place, debug_assertions))]
#[test]
fn a_call_behind_a_holder_the_close_outwaits_is_told_the_close() {
    for &call in CALLS {
        let act = BehindAHolder {
            call,
            told: Arc::default(),
        };
        let told = Arc::clone(&act.told);
        every_schedule(move |sim| on_scene(sim, Over::Tcp, act.clone()));
        let closed = told[1].load(std::sync::atomic::Ordering::Relaxed);
        assert!(closed > 0, "CONTROL: {call:?}: a close that came first");
    }
}
