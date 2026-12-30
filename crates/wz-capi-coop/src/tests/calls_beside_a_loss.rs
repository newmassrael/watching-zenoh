// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The program's calls that meet its session's read as it takes a link apart, the peer having
//! closed the session. zenoh-pico's read task clears the transport under a lock its sends do not
//! take, so an undeclaration or a put there writes on a transport half freed
//! (`vendor/zenoh-pico/src/transport/common/tx.c` @
//! `ret = _z_transport_tx_send_n_msg(ztc, z_msg, reliability, cong_ctrl, NULL);`). Here the look
//! that lost the link drops it under the session's lock and inside the link's send place
//! (`DirectFace::drop_link`), and every send reaches the link through one of the two.
//!
//! The call and the read are threads of the model checker's run in the simulated world
//! (`tests::sim`), whose schedules it searches (`every_schedule`). The call is let go from inside the
//! drop of the link's stream (`Sim::beside_the_link_drop`), which gives way to it there, so the
//! search runs the call as far as it goes with the link half gone.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{
    EntityRow, FanoutError, FilterId, FilterPlane, FilteredPut, FilteredWrite, ListenerAsk,
    Retraction, SessionApi, SubscriberSink, WireKey,
};
use wz_host_sync::model::{scope, switch_point};
use wz_host_sync::Parker;
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SendWithoutLink;
use wz_session_core::publish_options::{PublishOptions, QosLevels, WriteOwn};
use wz_session_core::qos::CongestionControl;
use wz_session_core::sink::SampleRef;

use super::sim::{
    each_seed, end_stream_beside, every_schedule, IpEngine, Sim, StandIn, SESSION_HOST, STAND_IN_AT,
};
use super::{CatchAll, Command, DoorPut, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

/// The key the session puts on, which the peer subscribes to.
const KEY: &str = "demo/lost";

/// What a session of the test declared before its link is lost.
#[derive(Clone, Copy)]
struct Declared {
    subscriber: EntityRow,
    /// A publisher's filter, on a key the peer subscribes to.
    publisher: FilterId,
    /// One on a key nobody subscribes to, which holds its puts back.
    unheard: FilterId,
}

/// A put that waits where it would be dropped.
fn blocking() -> PublishOptions<'static> {
    PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(CongestionControl::Block)
}

/// The filter of a publisher on `key`, named on the wire by `wire`.
fn publisher_on(engine: &IpEngine, key: &str, wire: &WireKey) -> FilterId {
    engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            key,
            wire,
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some(key),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("the session declares its publisher's filter")
        .id
}

/// A put of the publisher whose filter is `publisher`, made as its door makes one: from what the last
/// one left where a build keeps it.
fn publishers_put(session: &IpEngine, publisher: FilterId, payload: &[u8]) -> FilteredPut {
    let params = blocking().plain_put_params().expect("a plain put");
    session.put_as_door(
        publisher,
        payload,
        FilteredWrite::Bare(
            super::facts_of(QosLevels::of_plain(&params)),
            WriteOwn::NONE,
        ),
    )
}

/// How many schedules of a search ran the call while the link's drop was under way.
#[derive(Debug, Default)]
struct InTheDrop {
    /// Those in which the call began there.
    began: AtomicUsize,
    /// Those in which it also returned there.
    returned: AtomicUsize,
}

/// Each answer a session may give a put no link of it sent (`send-without-link`), beside what a put
/// is answered under it once the link is lost: zenoh-pico's client's
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `ret = _Z_ERR_TRANSPORT_TX_FAILED;`), and zenoh's,
/// whose put says nothing of its push.
const ANSWERS: [(SendWithoutLink, Result<usize, FanoutError>); 2] = [
    (SendWithoutLink::Refuse, Err(FanoutError::LinkLost)),
    (SendWithoutLink::Accept, Ok(0)),
];

/// A session of `sim` with what the tests call declared, its link up and its publisher's puts sent
/// on it. It dials its router again rather than end with its link, and answers a put no link sent
/// as `unsent` says.
fn session_of(sim: &Sim, unsent: SendWithoutLink) -> (StandIn, EngineHold<IpEngine>, Declared) {
    // No catch-all: a build that answers Interests would tell it, and it opens every filter.
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
    let config = sim
        .config()
        .dial(vec![format!("tcp/{STAND_IN_AT}")])
        .with(|config| CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            // A put longer than a link's ring leaves in a chain of this session's batches.
            #[cfg(wz_promises)]
            batch_size: u16::try_from(super::SHORT_BATCH).expect("a batch a wire length holds"),
            ..config
        });
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_send_without_link(unsent)
        .expect("the test build's domain holds every value");
    #[cfg(all(feature = "admission-retry", feature = "listen"))]
    policy
        .select_publisher_admission_retry(wz_session_core::policy::PublisherAdmissionRetry::On)
        .expect("the test build's domain holds every value");
    #[cfg(wz_atomic_tx)]
    policy
        .select_multi_route_atomic_tx(wz_session_core::policy::MultiRouteAtomicTx::On)
        .expect("the test build's domain holds every value");
    let engine = sim
        .open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
        .expect("the session opens");
    let subscriber = engine
        .declare_entity_on_wire(
            "demo/own",
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("the session declares its subscriber")
        .id;
    let hold = engine
        .acquire_keyexpr(KEY)
        .expect("the session declares its key");
    let wire = WireKey::aliased_whole(super::held_mapping(&hold)).at_row(hold.row());
    let publisher = publisher_on(&engine, KEY, &wire);
    let unheard = publisher_on(&engine, "demo/unheard", &WireKey::literal());
    let params = blocking().plain_put_params().expect("a plain put");
    engine.keep_write_filter_plain(
        publisher,
        Some((QosLevels::of_plain(&params), wire.declared())),
    );
    assert!(engine.lift_write_filter(publisher));
    router.send(Command::DeclareSubscriber(1, KEY));
    sim.rest(&engine);
    // The second is sent from what the first left, in a build that keeps it.
    for _ in 0..2 {
        assert_eq!(
            publishers_put(&engine, publisher, b"kept"),
            FilteredPut::Sent(Ok(0)),
            "CONTROL: the publisher's put is sent while the link is up"
        );
    }
    assert_eq!(
        engine.put_plain_filtered(unheard, b"held back", &params),
        FilteredPut::Suppressed,
        "CONTROL: nobody subscribes to the other publisher's key"
    );
    let declared = Declared {
        subscriber,
        publisher,
        unheard,
    };
    (router, engine, declared)
}

/// Make `call` on a thread of its own, let go from inside the drop of the link of a session that
/// answers as `unsent` says, by the read that found the peer's Close, in every schedule of the two:
/// `judge` is handed what each answered. How many of them ran the call within that drop.
fn beside_the_loss<T: Send>(
    unsent: SendWithoutLink,
    call: impl Fn(&IpEngine, Declared) -> T + Sync + Send + 'static,
    judge: impl Fn(T) + Sync + Send + 'static,
) -> Arc<InTheDrop> {
    let seen = Arc::new(InTheDrop::default());
    let counts = seen.clone();
    every_schedule(move |sim| {
        let (router, engine, declared) = session_of(sim, unsent);
        let (reached, dropping) = (Arc::new(Parker::new()), Arc::new(AtomicBool::new(false)));
        {
            let (reached, dropping) = (reached.clone(), dropping.clone());
            sim.beside_the_link_drop(move || {
                dropping.store(true, Ordering::SeqCst);
                reached.unpark();
                switch_point();
                dropping.store(false, Ordering::SeqCst);
            });
        }
        router.send(Command::Close);
        drop(router);
        let answer = scope(|threads| {
            let calling = threads.spawn(|| {
                reached.park();
                let began = dropping.load(Ordering::SeqCst);
                let answer = call(&engine, declared);
                let returned = dropping.load(Ordering::SeqCst);
                counts.began.fetch_add(began.into(), Ordering::SeqCst);
                counts.returned.fetch_add(returned.into(), Ordering::SeqCst);
                answer
            });
            sim.reads_until(&engine, "the read to let the lost link go", || {
                engine.faces_up() == 0
            });
            calling.join()
        });
        judge(answer);
    });
    seen
}

/// No schedule let the call return while the link's drop was under way, and in some it began there.
#[track_caller]
fn waited(seen: &InTheDrop) {
    assert!(seen.began.load(Ordering::SeqCst) > 0, "CONTROL: {seen:?}");
    assert_eq!(seen.returned.load(Ordering::SeqCst), 0, "{seen:?}");
}

/// An undeclaration waits for the read to drop the link, then takes the entity out: the session
/// holds it no more. The CONTROL is a put its publisher's filter holds back, which asks nothing of
/// the session or its link and returns while the drop is under way. Turned red by a link dropped
/// with neither the session's lock nor its send place held.
#[test]
fn an_undeclaration_waits_for_the_read_that_drops_the_lost_link() {
    waited(&beside_the_loss(
        SendWithoutLink::Refuse,
        |session, declared| {
            (
                session.undeclare_entity(declared.subscriber),
                session.undeclare_entity(declared.subscriber),
            )
        },
        |undeclared| assert_eq!(undeclared, (Retraction::Retracted, Retraction::Unknown)),
    ));
    let held_back = beside_the_loss(
        SendWithoutLink::Refuse,
        |session, declared| {
            let params = blocking().plain_put_params().expect("a plain put");
            session.put_plain_filtered(declared.unheard, b"lost", &params)
        },
        // Read before the loss is written, its filter's word holds it back; after, the session
        // has no link to send it on.
        |put| {
            let unsent = FilteredPut::Sent(Err(wz_capi_port::FanoutError::LinkLost));
            assert!(put == FilteredPut::Suppressed || put == unsent, "{put:?}")
        },
    );
    assert!(
        held_back.returned.load(Ordering::SeqCst) > 0,
        "CONTROL: {held_back:?}"
    );
}

/// A put on a key waits for the read to drop the link, then is answered as one its link did not
/// send. Turned red as the undeclaration's test is.
#[test]
fn a_put_waits_for_the_read_that_drops_the_lost_link() {
    for (unsent, answer) in ANSWERS {
        waited(&beside_the_loss(
            unsent,
            |session, _| {
                session.publish_on_wire_all(KEY, &WireKey::literal(), b"lost", &blocking())
            },
            move |put| assert_eq!(put, answer, "{unsent:?}"),
        ));
    }
}

/// A publisher's put, which a build may send from what its last put left with nothing of the
/// session taken but the link's send place, waits for that place, and one that finds no link there
/// is answered as a put decided after the loss is: whether it was decided before is nothing its
/// caller can know. Turned red by a send place let go of before the link in it is dropped, and by a
/// put that found no link answered as sent under `refuse`.
#[test]
fn a_publishers_put_waits_for_the_read_that_drops_the_lost_link() {
    for (unsent, answer) in ANSWERS {
        waited(&beside_the_loss(
            unsent,
            |session, declared| publishers_put(session, declared.publisher, b"lost"),
            move |put| assert_eq!(put, FilteredPut::Sent(answer), "{unsent:?}"),
        ));
    }
}

/// Make `call` on a thread of its own beside the read that finds the peer's Close, in every schedule
/// of the two: `judge` is handed what each answered, and whether it was handed to its link. The
/// CONTROL is that some schedules hand it to the link and some to none, told by the count the form's
/// walk keeps of its legs: the places tried where each face has its own, and the marks of the one
/// holder where the sends share a lock.
#[cfg(any(wz_send_lock, wz_write_reports))]
fn beside_the_read<T: Send>(
    call: impl Fn(&IpEngine, Declared) -> T + Sync + Send + 'static,
    judge: impl Fn(T, bool) + Sync + Send + 'static,
) {
    // The schedules whose put no link was handed, and those whose put one was.
    let seen = Arc::new([AtomicUsize::new(0), AtomicUsize::new(0)]);
    let counts = seen.clone();
    every_schedule(move |sim| {
        let (router, engine, declared) = session_of(sim, SendWithoutLink::Refuse);
        #[cfg(wz_face_places)]
        let legs = &engine.takes.place_tries;
        #[cfg(not(wz_face_places))]
        let legs = &engine.takes.face_marks;
        let handed = || legs.load(Ordering::SeqCst);
        let before = handed();
        router.send(Command::Close);
        drop(router);
        let answer = scope(|threads| {
            let calling = threads.spawn(|| call(&engine, declared));
            sim.reads_until(&engine, "the read to let the lost link go", || {
                engine.faces_up() == 0
            });
            calling.join()
        });
        let handed = handed() != before;
        judge(answer, handed);
        counts[usize::from(handed)].fetch_add(1, Ordering::SeqCst);
    });
    for (count, how) in seen.iter().zip(["to none", "to its link"]) {
        assert!(
            count.load(Ordering::SeqCst) > 0,
            "CONTROL: no put handed {how}"
        );
    }
}

/// The report of a put its session's read may lose the link beside at any point names that link by
/// its end or as one that took the put, and never by a want of room: the put waited for none. Turned
/// red by an entry left as the take noted it where the link went before the put's one pass
/// (`direct::FaceLeg::no_link`).
#[cfg(wz_write_reports)]
#[test]
fn a_report_of_a_put_beside_the_loss_names_no_want_of_room() {
    use wz_session_core::link_report::LinkOutcome;
    beside_the_read(
        |session, _| {
            let report = crate::tests::Reported::with_room(1);
            let options = blocking().with_link_report(&report);
            let _ = session.publish_on_wire_all(KEY, &WireKey::literal(), b"lost", &options);
            report.entries()
        },
        |noted, handed| {
            let wrong = noted.iter().any(|entry| entry.2 == LinkOutcome::Dropped);
            assert!(!wrong, "handed to the link: {handed}: {noted:?}");
        },
    );
}

/// A put its session's read may lose the link beside at any point is answered as one decided after
/// the loss where no link was handed it, whether or not the session had decided it by then: no lock
/// is held from the decision to the send, so the read can take the link apart between the two. The
/// CONTROL is that the search hands it to its link in some schedules and to none in others. Turned
/// red by a put that passes over the link it lost and is told sent.
#[cfg(wz_send_lock)]
#[test]
fn a_put_handed_to_no_link_beside_the_loss_is_answered_as_one_after() {
    let whole: fn(&IpEngine, Declared) -> Result<usize, FanoutError> =
        |session, _| session.publish_on_wire_all(KEY, &WireKey::literal(), b"lost", &blocking());
    let publishers: fn(&IpEngine, Declared) -> Result<usize, FanoutError> =
        |session, declared| match publishers_put(session, declared.publisher, b"lost") {
            FilteredPut::Sent(sent) => sent,
            other => panic!("the put's filter lets it through: {other:?}"),
        };
    for call in [whole, publishers] {
        beside_the_read(call, |answer, handed| {
            assert!(
                handed || answer == Err(FanoutError::LinkLost),
                "handed to no link, and answered {answer:?}"
            );
        });
    }
}

/// The set of the node at the far end of the session's link alone, for a put addressed to it.
#[cfg(all(feature = "publish-targets", wz_promises))]
fn the_router() -> [[u8; wz_session_core::peer_target::MAX_PEER_ID_BYTES]; 1] {
    let zid = super::config_zid(ROUTER_ZID).expect("the router's id");
    let mut node = [0; wz_session_core::peer_target::MAX_PEER_ID_BYTES];
    node[..zid.as_slice().len()].copy_from_slice(zid.as_slice());
    [node]
}

/// A put sent to every link it reaches or to none, whose link is lost once it was decided, is
/// answered as one decided after the loss: its link takes no part in it, and no other took it.
/// Turned red by one answered as sent under `refuse`.
#[cfg(wz_atomic_tx)]
#[test]
fn an_all_or_none_put_waits_for_the_read_that_drops_the_lost_link() {
    for (unsent, answer) in ANSWERS {
        waited(&beside_the_loss(
            unsent,
            |session, _| {
                let options = blocking().with_atomic_tx();
                session.publish_on_wire_all(KEY, &WireKey::literal(), b"lost", &options)
            },
            move |put| assert_eq!(put, answer, "{unsent:?}"),
        ));
    }
}

/// Have the read of `session` take the link it lost apart, whose far end `router` is, until the link
/// is dropped: what a test runs inside a put's wait that holds nothing of the session.
#[cfg(not(wz_in_place))]
fn lose_the_link(session: &IpEngine, router: StandIn, dropped: &Cell<bool>) {
    end_stream_beside(STAND_IN_AT);
    drop(router);
    while !dropped.get() {
        let _ = wz_capi_port::SessionDrive::read(session, false);
    }
}

/// Mark `dropped` as `sim` drops the session's link.
#[cfg(not(wz_in_place))]
fn mark_the_drop(sim: &Sim) -> Rc<Cell<bool>> {
    let dropped = Rc::new(Cell::new(false));
    let mark = Rc::clone(&dropped);
    sim.beside_the_link_drop(move || mark.set(true));
    dropped
}

/// Where a test loses a put's link: within a wait of the put for the link's room, or in the pause of
/// its admission retry.
#[cfg(not(wz_in_place))]
type Beside = fn(&Sim, Box<dyn FnOnce()>);

/// Within the put's wait for room.
#[cfg(not(wz_in_place))]
fn in_its_wait(sim: &Sim, lose: Box<dyn FnOnce()>) {
    sim.beside_withheld_room(lose);
}

/// The first put of `payload` by `options` whose link is lost `beside` it, nothing of the session
/// held there, is answered as `answer` says, by a session that answers as `unsent` says. The CONTROL
/// is that a put met the loss: a session sends puts, its link taking none of them, until one does.
#[cfg(not(wz_in_place))]
#[track_caller]
fn answered_as_its_link_goes(
    beside: Beside,
    (payload, options): (&[u8], &PublishOptions<'_>),
    (unsent, answer): (SendWithoutLink, Result<usize, FanoutError>),
) {
    /// More puts than a link's buffers hold before one waits.
    const FILL: usize = 64;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine, _) = session_of(&sim, unsent);
        let dropped = mark_the_drop(&sim);
        sim.withhold_room(STAND_IN_AT);
        let session = engine.clone();
        let lost = Rc::clone(&dropped);
        beside(
            &sim,
            Box::new(move || lose_the_link(&session, router, &lost)),
        );
        let put = (0..FILL)
            .map(|_| engine.publish_on_wire_all(KEY, &WireKey::literal(), payload, options))
            .find(|_| dropped.get());
        assert_eq!(put, Some(answer), "{unsent:?} (seed {seed:#x})");
    });
}

/// A put that waits for its link's room as the link is lost is answered as one decided after the
/// loss, as nothing of it left: its session's read takes the link apart inside the wait, which holds
/// nothing of the session. Turned red by a pass after the wait that passes over the lost link and
/// answers the put as sent. A put whose wait is its link's own keeps the read from the link until
/// the wait ends.
#[cfg(not(wz_in_place))]
#[test]
fn a_put_that_waits_for_room_as_its_link_is_lost_is_answered_as_one_after() {
    for expected in ANSWERS {
        answered_as_its_link_goes(in_its_wait, (b"waits", &blocking()), expected);
    }
}

/// A put whose link waits for its stream's room itself, the peer ending that stream meanwhile, is
/// answered as one decided after the loss, not as one whose wait was spent: zenoh-pico's send, which
/// waits in its socket's write, fails there with it (`vendor/zenoh-pico/src/link/link.c` @
/// `if ((wb == SIZE_MAX) || (wb > n)) {`). Turned red by a link that waits its whole wait out on an
/// ended stream, or answers no room for it.
#[cfg(wz_in_place)]
#[test]
fn a_put_whose_stream_ends_in_its_links_own_wait_is_answered_as_one_after() {
    for (unsent, answer) in ANSWERS {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (_router, engine, _) = session_of(&sim, unsent);
            let ended = Rc::new(Cell::new(false));
            let mark = Rc::clone(&ended);
            sim.withhold_room(STAND_IN_AT);
            sim.beside_withheld_room(move || {
                end_stream_beside(STAND_IN_AT);
                mark.set(true);
            });
            let put = engine.publish_on_wire_all(KEY, &WireKey::literal(), b"waits", &blocking());
            assert!(ended.get(), "CONTROL: the put waits (seed {seed:#x})");
            assert_eq!(put, answer, "{unsent:?} (seed {seed:#x})");
        });
    }
}

/// A put that states an admission retry, whose link is lost in the pause between two of its passes,
/// is answered as one decided after the loss, whether or not it states the all-or-none form: the
/// pass after the pause has no link to offer it to. Turned red by a retry that ends at a lost link
/// as one whose faces took the put, and by an all-or-none pass that commits a put no link has a
/// part in.
#[cfg(all(not(wz_in_place), feature = "admission-retry", feature = "listen"))]
#[test]
fn a_retried_put_whose_link_is_lost_in_a_pause_is_answered_as_one_after() {
    let in_a_pause: Beside = |sim, lose| sim.beside_a_retry_pause(lose);
    let retry = wz_session_core::admission_retry::AdmissionRetry::new(3, 1_000)
        .expect("a retry of three further passes");
    let retried = blocking().with_admission_retry(retry);
    #[cfg(wz_atomic_tx)]
    let whole = retried.clone().with_atomic_tx();
    for expected in ANSWERS {
        answered_as_its_link_goes(in_a_pause, (b"tried", &retried), expected);
        #[cfg(wz_atomic_tx)]
        answered_as_its_link_goes(in_a_pause, (b"tried", &whole), expected);
    }
}

/// A put longer than its link's ring, sent to every link it reaches or to none, whose link promised
/// it room and is lost with the chain begun, is answered as one decided after the loss: no peer has
/// the message whole. Turned red by one answered as sent since every link had promised it room.
#[cfg(wz_atomic_tx)]
#[test]
fn a_begun_all_or_none_put_whose_link_is_lost_is_answered_as_one_after() {
    let long = super::longer_than_a_ring();
    let whole = blocking().with_atomic_tx();
    for expected in ANSWERS {
        answered_as_its_link_goes(in_its_wait, (&long, &whole), expected);
    }
}

/// A put addressed to a set of nodes, whose one node's link is lost as the put waits for its room,
/// before any promise or with its chain begun, is answered the loss by a session that tells an unsent
/// write, as any put that waited for a link is; one that accepts such a write is told that the set is
/// not reached, as a put decided after the loss is under either. Turned red by a loss answered as a
/// set never reached, which its caller reads as no failure, or by a begun put answered as sent since
/// every link of the set had promised it room.
#[cfg(all(feature = "publish-targets", wz_promises))]
#[test]
fn a_put_to_a_set_whose_link_is_lost_is_answered_as_one_after() {
    let nodes = the_router();
    let set = wz_session_core::peer_target::TargetNodes::new(&nodes).expect("a set of one node");
    let options = blocking().with_target_nodes(set);
    let unreached = Err(wz_capi_port::StatementNotHonoured::NodesUnreached.into());
    let long = super::longer_than_a_ring();
    for (unsent, answer) in ANSWERS {
        let told = answer.and(unreached);
        for payload in [&b"waits"[..], &long] {
            answered_as_its_link_goes(in_its_wait, (payload, &options), (unsent, told));
        }
    }
}
