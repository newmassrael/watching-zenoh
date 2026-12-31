// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A send that waits for its link's room, and what the link's peer does in that wait. As the peer
//! leaves, by a Close whose sockets stay open and full, by the end of its stream or by its reset,
//! the call returns then, and says that nothing of the message left: its deadline is a live link's.
//! Where the session's read runs beside the call it takes the link apart inside the wait; where the
//! call is the session's one thread, the wait itself reads the link to learn that the peer left, and
//! what it read of a peer that stays is the program's at the session's next steps. A get that was
//! taken tells the rest by its callback.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use wz_capi_port::{BatchStep, FanoutError, ListenerAsk, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SendWithoutLink;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{
    beside_the_next_withheld_room, each_seed, leave_stream_beside, room_again, turn_beside,
    IpEngine, Leaves, Sim, StandIn, STAND_IN_AT,
};
use super::{CatchAll, Command, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

/// The key the calls name, which the peer subscribes to.
const KEY: &str = "demo/left";

/// The wait of a message, droppable or not, in microseconds: far past the peer's leaving.
const WAIT_US: u64 = 5_000_000;

/// How far into the wait the peer leaves.
const LEAVES_MS: u64 = 100;

/// The most a call takes to answer once its peer left, in microseconds: a few looks at the link,
/// and far below the keep-alive interval a Close of the session's own would wait for room.
const ANSWERS_US: u64 = 20_000;

/// More calls than a link's buffers hold before one waits.
const FILL: usize = 64;

/// A call that sends one message and waits for its link's room.
#[derive(Clone, Copy, Debug)]
enum Call {
    Blocking,
    Droppable,
    /// A put with a report of its one send, told as one its session answers wrongly where the
    /// report says that its link had no room.
    #[cfg(wz_write_reports)]
    Reported(CongestionControl),
    /// A put to the set of the peer's node alone.
    #[cfg(all(feature = "publish-targets", wz_promises))]
    Nodes(CongestionControl),
    #[cfg(feature = "query")]
    Get,
    #[cfg(all(feature = "query", feature = "liveliness-get"))]
    Snapshot,
}

/// Every call of the table.
const CALLS: &[Call] = &[
    Call::Blocking,
    Call::Droppable,
    #[cfg(wz_write_reports)]
    Call::Reported(CongestionControl::Block),
    #[cfg(wz_write_reports)]
    Call::Reported(CongestionControl::Drop),
    #[cfg(all(feature = "publish-targets", wz_promises))]
    Call::Nodes(CongestionControl::Block),
    #[cfg(all(feature = "publish-targets", wz_promises))]
    Call::Nodes(CongestionControl::Drop),
    #[cfg(feature = "query")]
    Call::Get,
    #[cfg(all(feature = "query", feature = "liveliness-get"))]
    Call::Snapshot,
];

/// What a call told its caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Told {
    Sent,
    Unsent,
    Other,
}

/// What a get's callback was handed, as it is read: whether it ended, and its replies.
#[cfg(feature = "query")]
type Heard = Box<dyn Fn() -> (bool, Replies)>;
#[cfg(feature = "query")]
type Replies = Vec<(wz_session_core::reply_sink::ReplyKind, String, Vec<u8>)>;
#[cfg(not(feature = "query"))]
type Heard = core::convert::Infallible;

impl Call {
    /// Whether the call asks, and its callback tells its caller that nobody answers.
    fn asks(self) -> bool {
        match self {
            Self::Blocking | Self::Droppable => false,
            #[cfg(wz_write_reports)]
            Self::Reported(_) => false,
            #[cfg(all(feature = "publish-targets", wz_promises))]
            Self::Nodes(_) => false,
            #[cfg(feature = "query")]
            Self::Get => true,
            #[cfg(all(feature = "query", feature = "liveliness-get"))]
            Self::Snapshot => true,
        }
    }

    /// What a get that answered `issued` told.
    #[cfg(feature = "query")]
    fn told(issued: Result<usize, wz_capi_port::Refusal>) -> Told {
        match issued {
            Ok(_) => Told::Sent,
            // The link the request was on is gone, or the session with it.
            Err(wz_capi_port::Refusal::Unavailable | wz_capi_port::Refusal::Closed) => Told::Unsent,
            Err(_) => Told::Other,
        }
    }

    /// Make the call on `engine`: what it told, and a get's callback.
    fn make(self, engine: &IpEngine) -> (Told, Option<Heard>) {
        let options = |congestion| {
            PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(congestion)
        };
        let put = |options: &PublishOptions<'_>| match engine.publish_on_wire_all(
            KEY,
            &WireKey::literal(),
            b"left",
            options,
        ) {
            Ok(_) => Told::Sent,
            Err(FanoutError::LinkLost) => Told::Unsent,
            // No failure to its caller, as the put a session accepts with no link is none.
            #[cfg(all(feature = "publish-targets", wz_promises))]
            Err(FanoutError::NotHonoured(wz_capi_port::StatementNotHonoured::NodesUnreached)) => {
                Told::Sent
            }
            Err(_) => Told::Other,
        };
        match self {
            Self::Blocking => (put(&options(CongestionControl::Block)), None),
            Self::Droppable => (put(&options(CongestionControl::Drop)), None),
            #[cfg(wz_write_reports)]
            Self::Reported(congestion) => {
                use wz_session_core::link_report::LinkOutcome;
                let report = crate::tests::Reported::with_room(2);
                let told = put(&options(congestion).with_link_report(&report));
                let full = (report.entries().iter()).any(|entry| entry.2 == LinkOutcome::Dropped);
                (if full { Told::Other } else { told }, None)
            }
            #[cfg(all(feature = "publish-targets", wz_promises))]
            Self::Nodes(congestion) => {
                let zid = super::config_zid(ROUTER_ZID).expect("the peer's id");
                let mut node = [0; wz_session_core::peer_target::MAX_PEER_ID_BYTES];
                node[..zid.as_slice().len()].copy_from_slice(zid.as_slice());
                let nodes = [node];
                let set = wz_session_core::peer_target::TargetNodes::new(&nodes)
                    .expect("a set of one node");
                (put(&options(congestion).with_target_nodes(set)), None)
            }
            #[cfg(feature = "query")]
            Self::Get => {
                let options = wz_session_core::query_options::QueryOptions::get();
                let (issued, leg) = super::get::ask(engine, KEY, &options, None);
                let heard = move || {
                    let leg = leg.lock().unwrap();
                    (leg.ended, leg.replies.clone())
                };
                (Self::told(issued), Some(Box::new(heard)))
            }
            #[cfg(all(feature = "query", feature = "liveliness-get"))]
            Self::Snapshot => {
                let (issued, leg) = super::snapshot::ask(engine, KEY, 0, None);
                let heard = move || {
                    let leg = leg.lock();
                    (leg.ended, leg.replies.clone())
                };
                (Self::told(issued), Some(Box::new(heard)))
            }
        }
    }
}

/// What a session is once its one link is lost.
#[derive(Clone, Copy, Debug)]
enum Session {
    /// A client that dials again.
    Client,
    /// A client that ends with its link.
    EndingClient,
    /// A peer, which stands with no link and dials again.
    Peer,
    /// A peer that ends with its link.
    EndingPeer,
}

/// A session of `sim` whose link is up, its peer subscribed to the key, that answers a message no
/// link sent as `unsent` says.
fn session_of(
    sim: &Sim,
    session: Session,
    unsent: SendWithoutLink,
) -> (StandIn, EngineHold<IpEngine>) {
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
    let config = sim
        .config()
        .dial(vec![format!("tcp/{STAND_IN_AT}")])
        .with(|config| CoopConfig {
            whatami: match session {
                Session::Client | Session::EndingClient => WhatAmI::Client,
                Session::Peer | Session::EndingPeer => WhatAmI::Peer,
            },
            redial_ms: match session {
                Session::Client | Session::Peer => core::num::NonZeroU64::new(50),
                Session::EndingClient | Session::EndingPeer => None,
            },
            open_timeout_ms: 300,
            tx_queue: TxQueueConf {
                wait_before_close_us: WAIT_US,
                wait_before_drop_us: WAIT_US,
                no_progress_us: None,
                expiry_keeps_session: true,
                batching: false,
                ..config.tx_queue
            },
            ..config
        });
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_send_without_link(unsent)
        .expect("the test build's domain holds every value");
    let engine = sim
        .open_ip_keyed(
            super::sim::SESSION_HOST,
            config,
            policy,
            crate::OpenKeyIds::none(),
        )
        .expect("the session opens");
    router.send(Command::DeclareSubscriber(1, KEY));
    sim.rest(&engine);
    (router, engine)
}

/// What `call` tells its caller where its link's peer leaves by `leaves` in the call's wait for
/// room, how long after that it told it, in microseconds, and whether a get's callback tells what the
/// call left unsaid: once, by one error, that the link of a get that was taken ended, and nothing of
/// one refused. The CONTROL is that a call waited:
/// the session makes calls, its link taking none of them, until one does.
fn told_as_the_peer_leaves(
    seed: u64,
    (session, unsent): (Session, SendWithoutLink),
    call: Call,
    leaves: Leaves,
) -> (Told, u64, bool) {
    let sim = Sim::new(seed);
    let (_router, engine) = session_of(&sim, session, unsent);
    let left_at = leaves_in_the_next_wait(&sim, &engine, leaves);
    let (told, heard) = (0..FILL)
        .map(|_| call.make(&engine))
        .find(|_| left_at.get().is_some())
        .expect("CONTROL: a call waits for room");
    let after_us = since(&sim, &left_at);
    // A session its program reads finds its link's end by the next read, or in the call by the
    // write that failed, and tells a get's callback of it by a read of the program either way; one
    // read beside the call found and told it there.
    #[cfg(any(not(feature = "threads"), wz_in_place))]
    if told == Told::Sent {
        sim.reads_until(&engine, "the program's read to tell the link's end", || {
            engine.faces_up() == 0 && heard.as_ref().is_none_or(has_ended)
        });
    }
    (
        told,
        after_us,
        heard.is_none_or(|heard| says_the_rest(told, &heard)),
    )
}

/// How long ago, in microseconds, the peer left as `left_at` says ([`leaves_in_the_next_wait`]).
fn since(sim: &Sim, left_at: &Cell<Option<u64>>) -> u64 {
    let left_at = left_at.get().expect("CONTROL: the peer left in that wait");
    sim.clock().now_us().saturating_sub(left_at)
}

/// Withhold the room of the link of `engine` from here on, its peer leaving by `leaves` inside the
/// next wait for it, some way into that wait: when it left, once it did.
fn leaves_in_the_next_wait(
    sim: &Sim,
    engine: &EngineHold<IpEngine>,
    leaves: Leaves,
) -> Rc<Cell<Option<u64>>> {
    sim.withhold_room(STAND_IN_AT);
    let left_at = Rc::new(Cell::new(None));
    let (mark, clock) = (Rc::clone(&left_at), sim.clock());
    // Named by its threads too: on the call's own thread the read would ask for what the call holds.
    #[cfg(all(feature = "threads", not(wz_in_place)))]
    let beside = engine.clone();
    sim.beside_withheld_room(move || {
        clock.advance_ms(LEAVES_MS);
        mark.set(Some(clock.now_us()));
        leave_stream_beside(STAND_IN_AT, leaves);
        // The session's read, on the thread it has beside the call.
        #[cfg(all(feature = "threads", not(wz_in_place)))]
        while beside.faces_up() > 0 {
            let _ = wz_capi_port::SessionDrive::read(&*beside, false);
        }
    });
    #[cfg(not(all(feature = "threads", not(wz_in_place))))]
    let _ = engine;
    left_at
}

/// Whether the callback `heard` is of has ended.
#[cfg(all(feature = "query", any(not(feature = "threads"), wz_in_place)))]
fn has_ended(heard: &Heard) -> bool {
    heard().0
}

#[cfg(all(not(feature = "query"), any(not(feature = "threads"), wz_in_place)))]
fn has_ended(heard: &Heard) -> bool {
    match *heard {}
}

/// Whether `heard` was told once that its link ended where its get was taken, and nothing where the
/// call told that it was not, and ended in either.
#[cfg(feature = "query")]
fn says_the_rest(told: Told, heard: &Heard) -> bool {
    let (ended, replies) = heard();
    let errors: &[&[u8]] = match told {
        Told::Sent => &[b"Link lost"],
        Told::Unsent | Told::Other => &[],
    };
    ended && super::get::errors_after(&replies) == (0, errors.to_vec())
}

#[cfg(not(feature = "query"))]
fn says_the_rest(_told: Told, heard: &Heard) -> bool {
    match *heard {}
}

/// Every call that waits as its link's peer leaves, however the peer leaves and whatever the
/// session is once its link is gone, returns as the peer leaves and tells its caller that nothing
/// was sent, or, in a session that accepts a message no link sent, that it was accepted. A peer's
/// get is taken, whatever the session accepts, as zenoh-pico's peer's is
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, &curr_peer->_socket);`). A get that was taken is told
/// by its callback that its link ended, once, and one refused by its call alone. A put's report
/// names no link for want of room. Turned red
/// by a wait that runs to the message's deadline on a link whose peer left, by a session's Close
/// that waits for room of such a link before the wait ends, by a message that waited and left
/// nowhere answered as sent, and by a taken get that ends with the drop of its callback alone.
#[test]
fn a_call_whose_peer_leaves_in_its_wait_returns_then_and_says_nothing_was_sent() {
    let answers = [
        (SendWithoutLink::Refuse, Told::Unsent),
        (SendWithoutLink::Accept, Told::Sent),
    ];
    let mut wrong = Vec::new();
    for session in [
        Session::Client,
        Session::EndingClient,
        Session::Peer,
        Session::EndingPeer,
    ] {
        for (unsent, answer) in answers {
            for &call in CALLS {
                let answer =
                    if matches!(session, Session::Peer | Session::EndingPeer) && call.asks() {
                        Told::Sent
                    } else {
                        answer
                    };
                for leaves in [
                    Leaves::Close,
                    Leaves::CloseThenEnd,
                    Leaves::End,
                    Leaves::Reset,
                ] {
                    let seen = Cell::new(None);
                    each_seed(|seed| {
                        let (told, after_us, whole) =
                            told_as_the_peer_leaves(seed, (session, unsent), call, leaves);
                        // A session that ended answers a get as ended, whatever it accepts.
                        let ended = matches!(session, Session::EndingClient)
                            && unsent == SendWithoutLink::Accept
                            && told == Told::Unsent;
                        if (told != answer && !ended) || after_us > ANSWERS_US || !whole {
                            seen.set(Some((seed, told, after_us, whole)));
                        }
                    });
                    if let Some((seed, told, after_us, whole)) = seen.get() {
                        wrong.push(format!(
                            "{session:?} {unsent:?} {call:?} {leaves:?}: {told:?} after \
                             {after_us} us, its callback right: {whole} (seed {seed:#x})"
                        ));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A get whose deadline passes while its request waits for its link's room, the session's read
/// beside the call finding it, is refused by its call, as one whose send failed, and its callback is
/// let go of with nothing told: the get asked nobody. So it is whether or not the session passes over a
/// link that ends. Turned red by a read that tells the callback the deadline of a request that waits
/// (`Session::hold_for_the_wait`).
#[cfg(all(feature = "query", feature = "threads", wz_request_waits))]
#[test]
fn a_get_whose_deadline_passes_in_its_wait_is_refused_by_its_call_alone() {
    const DEADLINE_MS: u32 = 50;
    each_seed(|seed| {
        for session in [Session::Client, Session::Peer] {
            let sim = Sim::new(seed);
            let (_router, engine) = session_of(&sim, session, SendWithoutLink::Refuse);
            sim.withhold_room(STAND_IN_AT);
            let passed = Rc::new(Cell::new(false));
            let (mark, clock, beside) = (Rc::clone(&passed), sim.clock(), engine.clone());
            sim.beside_withheld_room(move || {
                clock.advance_ms(u64::from(DEADLINE_MS) * 2);
                let _ = wz_capi_port::SessionDrive::read(&*beside, false);
                mark.set(true);
            });
            let mut options = wz_session_core::query_options::QueryOptions::get();
            options.timeout_ms = DEADLINE_MS;
            let (issued, leg) = (0..FILL)
                .map(|_| super::get::ask(&engine, KEY, &options, None))
                .find(|_| passed.get())
                .expect("CONTROL: a get waits for room");
            assert_eq!(
                issued,
                Err(wz_capi_port::Refusal::Unavailable),
                "seed {seed:#x}, {session:?}"
            );
            let leg = leg.lock().unwrap();
            assert!(leg.ended, "seed {seed:#x}, {session:?}");
            assert!(leg.replies.is_empty(), "seed {seed:#x}, {session:?}");
        }
    });
}

/// The report of a get whose request waited for the session's one link names that link by what ended
/// the wait: cut off where the peer left or the session closed in it. Turned red by an entry left
/// as the decision noted it where no write comes back to the link, as no wait of a closed session
/// does (`ReportedLegs::left_waiting`).
#[cfg(all(
    feature = "query",
    feature = "link-report",
    feature = "threads",
    not(wz_in_place)
))]
#[test]
fn a_waiting_gets_report_names_its_one_link_by_what_ended_the_wait() {
    use wz_session_core::link_report::LinkOutcome;
    each_seed(|seed| {
        for closes in [false, true] {
            let sim = Sim::new(seed);
            let (_router, engine) = session_of(&sim, Session::Client, SendWithoutLink::Refuse);
            let ended = if closes {
                sim.withhold_room(STAND_IN_AT);
                let closed_at = Rc::new(Cell::new(None));
                let (mark, clock) = (Rc::clone(&closed_at), sim.clock());
                let session = EngineHold::downgrade(&engine);
                sim.beside_withheld_room(move || {
                    let engine = session.upgrade().expect("the test holds the session");
                    mark.set(Some(clock.now_us()));
                    wz_capi_port::SessionDrive::close(&*engine);
                });
                closed_at
            } else {
                leaves_in_the_next_wait(&sim, &engine, Leaves::Reset)
            };
            let noted = (0..FILL)
                .find_map(|_| {
                    let report = crate::tests::Reported::with_room(2);
                    let options = super::get::remote_get().with_link_report(&report);
                    let _ = super::get::ask(&engine, KEY, &options, None);
                    ended.get().map(|_| report.entries())
                })
                .expect("CONTROL: a request waits for the link");
            let outcomes: Vec<LinkOutcome> = noted.iter().map(|entry| entry.2).collect();
            assert_eq!(
                outcomes,
                [LinkOutcome::Aborted],
                "seed {seed:#x}, closes: {closes}"
            );
        }
    });
}

/// A put that failed on the client's one link, whose peer left as `leaves` says, names that link and
/// what ended it, whether the put met the end or came after one that did; and one answered as sent
/// names none.
#[cfg(feature = "call-cause")]
fn noted_as_told(told: Told, leaves: Leaves) {
    use wz_session_core::link::LinkCauseKind;
    use wz_session_core::link_restriction::LinkSlot;
    let noted = wz_session_core::write_failure::take();
    if told != Told::Unsent {
        assert_eq!(noted, None, "{leaves:?}: {told:?}");
        return;
    }
    let noted = noted.unwrap_or_else(|| panic!("{leaves:?}: a put that failed names its link"));
    let slot = LinkSlot::dial(0)
        .filter(|_| cfg!(feature = "link-sets"))
        .map(LinkSlot::get);
    assert_eq!((noted.links, noted.slot), (1, slot), "{leaves:?}");
    if leaves == Leaves::Reset {
        assert_eq!(noted.cause.kind, LinkCauseKind::Reset, "{leaves:?}");
    }
}

/// A put made as its session's one link had just ended, which waits for nothing, is answered as
/// the next one is, made once the session knows of the end: a peer's as sent, its transport
/// standing without the link, and a client's that goes nowhere as not sent, its link being its
/// transport. One a link that stands still took, its peer's Close not read, is sent. The CONTROL is
/// that no put of the scene waited. Turned red by a peer's put that answers the failure of a link
/// it never waited in (`SessionLinkActions::fails_unlinked`), or by a client's that hides it.
#[test]
fn a_put_made_as_the_link_had_ended_is_answered_as_one_made_after() {
    let wrong = core::cell::RefCell::new(Vec::new());
    for session in [Session::Client, Session::Peer] {
        for call in [
            Call::Blocking,
            Call::Droppable,
            #[cfg(wz_write_reports)]
            Call::Reported(CongestionControl::Block),
        ] {
            for leaves in [
                Leaves::Close,
                Leaves::CloseThenEnd,
                Leaves::End,
                Leaves::Reset,
            ] {
                each_seed(|seed| {
                    let sim = Sim::new(seed);
                    let (router, engine) = session_of(&sim, session, SendWithoutLink::Refuse);
                    router.freeze();
                    let began_us = sim.clock().now_us();
                    leave_stream_beside(STAND_IN_AT, leaves);
                    let at_the_end = [(); 3].map(|()| {
                        #[cfg(feature = "call-cause")]
                        wz_session_core::write_failure::forget();
                        let told = call.make(&engine).0;
                        #[cfg(feature = "call-cause")]
                        noted_as_told(told, leaves);
                        told
                    });
                    assert_eq!(sim.clock().now_us(), began_us, "CONTROL: no put waited");
                    sim.reads_until(&engine, "the session to know of the end", || {
                        engine.faces_up() == 0
                    });
                    let (after, _) = call.make(&engine);
                    let (peer, known) = match session {
                        Session::Peer | Session::EndingPeer => (true, Told::Sent),
                        Session::Client | Session::EndingClient => (false, Told::Unsent),
                    };
                    let hidden = peer && at_the_end.iter().any(|&told| told != Told::Sent);
                    let other = at_the_end.contains(&Told::Other);
                    if after != known || hidden || other {
                        wrong.borrow_mut().push(format!(
                            "{session:?} {call:?} {leaves:?}: {at_the_end:?} then {after:?} \
                             (seed {seed:#x})"
                        ));
                    }
                });
            }
        }
    }
    let wrong = wrong.into_inner();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A client's call whose message is the first over a link its peer reset, before the session read the
/// end, tells the reset, and a declaration made next, refused for the same link, tells it too. Turned
/// red by a call that notes no link, or by a next one that waits for the read to say why.
#[cfg(all(feature = "call-cause", feature = "query"))]
#[test]
fn the_calls_after_a_links_reset_tell_it_before_the_session_reads_it() {
    use wz_capi_port::SessionApi as _;
    use wz_session_core::link::LinkCauseKind;
    let kind =
        || wz_session_core::write_failure::take().map(|noted| (noted.links, noted.cause.kind));
    let reset = Some((1, LinkCauseKind::Reset));
    each_seed(|seed| {
        for asks in [false, true] {
            let sim = Sim::new(seed);
            let (router, engine) = session_of(&sim, Session::Client, SendWithoutLink::Refuse);
            router.freeze();
            leave_stream_beside(STAND_IN_AT, Leaves::Reset);
            wz_session_core::write_failure::forget();
            let refused = if asks {
                let options = super::get::remote_get();
                super::get::ask(&engine, KEY, &options, None).0.is_err()
            } else {
                engine.acquire_keyexpr("demo/first").is_err()
            };
            assert!(refused, "asks {asks}, seed {seed:#x}");
            assert_eq!(kind(), reset, "asks {asks}, seed {seed:#x}");
            if engine.declaration_unlinked() {
                engine.note_refusing_links();
            } else {
                assert!(
                    asks,
                    "a declaration its link refused leaves none to tell the next"
                );
                assert!(engine.acquire_keyexpr("demo/next").is_err());
            }
            assert_eq!(kind(), reset, "the next, asks {asks}, seed {seed:#x}");
        }
    });
}

/// A client's declaration refused while its session dials again after its peer reset the link, the new
/// stream made and nothing answered on it, tells that reset: the link being made ended for nothing.
/// CONTROL: the endpoint was tried again, and no link is up. Turned red by a refusal that asks the
/// link its row holds before the end the row was told of (`Session::note_refusing_links`).
#[cfg(feature = "call-cause")]
#[test]
fn a_declaration_while_a_new_dial_goes_unanswered_tells_the_last_links_end() {
    use wz_session_core::link::LinkCauseKind;
    use wz_session_core::link_restriction::LinkSlot;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = session_of(&sim, Session::Client, SendWithoutLink::Refuse);
        let tries = || {
            let slot = LinkSlot::dial(0).expect("a slot of the build's");
            let facts = engine.endpoint_facts(slot).expect("the session is open");
            facts.expect("the endpoint it dials").tries
        };
        router.freeze();
        leave_stream_beside(STAND_IN_AT, Leaves::Reset);
        sim.reads_until(&engine, "the session to know of the end", || {
            engine.faces_up() == 0
        });
        // A node that takes the stream and says nothing on it.
        let silent = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        silent.freeze();
        let before = tries();
        for _ in 0..FILL {
            if tries() > before {
                break;
            }
            sim.clock().advance_ms(10);
            let _ = wz_capi_port::SessionDrive::read(&*engine, false);
        }
        // The reads that place the stream the dial made and send the handshake's first message on it.
        for _ in 0..4 {
            let _ = wz_capi_port::SessionDrive::read(&*engine, false);
        }
        assert_eq!(tries(), before + 1, "CONTROL: one dial, seed {seed:#x}");
        assert_eq!(engine.faces_up(), 0, "CONTROL: seed {seed:#x}");
        wz_session_core::write_failure::forget();
        assert!(engine.declaration_unlinked(), "seed {seed:#x}");
        engine.note_refusing_links();
        let noted = wz_session_core::write_failure::take();
        assert_eq!(
            noted.map(|noted| (noted.links, noted.cause.kind)),
            Some((1, LinkCauseKind::Reset)),
            "seed {seed:#x}"
        );
    });
}

/// A message whose wait for its link's room was spent behind declarations the link is owed goes on no
/// later link, and the session's next message of that kind goes on the link its dial made anew: what
/// a plan's write gave up leaves nothing in its slot, which the next operation takes. The CONTROLs
/// are that the first message waited and came back with the declarations owed still, and that
/// nothing was cut before the second. Turned red by a leg kept once its writer comes back with it no
/// more (`plan::ComesBack`), which holds the next message for a link that is gone.
#[cfg(all(wz_plans, not(wz_told_at_once)))]
#[test]
fn a_message_after_one_its_link_never_had_room_for_goes_on_the_next_link() {
    /// A KeepAlive on a stream: its length in two bytes, and its header.
    const KEEP_ALIVE: usize = 3;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = session_of(&sim, Session::Client, SendWithoutLink::Refuse);
        sim.withhold_room(STAND_IN_AT);
        let owes = (0..FILL).any(|one| {
            let _ = engine.declare_entity_on_wire(
                &format!("demo/own/{one}"),
                WireKey::literal(),
                None,
                ListenerAsk::subscriber(Locality::Any, SubscriberSink::shared(|_| {})),
            );
            engine.told_owes(0)
        });
        assert!(owes, "CONTROL: a declaration owed, seed {seed:#x}");
        let began = sim.clock().now_us();
        engine.send_keep_alive().expect("the session is open");
        let waited = sim.clock().now_us().saturating_sub(began);
        assert_ne!(waited, 0, "CONTROL: it waited, seed {seed:#x}");
        assert!(engine.told_owes(0), "CONTROL: seed {seed:#x}");
        router.freeze();
        leave_stream_beside(STAND_IN_AT, Leaves::Reset);
        sim.reads_until(&engine, "the session to know of the end", || {
            engine.faces_up() == 0
        });
        // Its end, with what it never read, is no longer one of the address the next node takes.
        drop(router);
        sim.give_room(STAND_IN_AT);
        let _again = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        sim.steps_with_time(&engine, 10, "the next link", || engine.faces_up() == 1);
        sim.rest(&engine);
        assert!(sim.cut_writes().is_empty(), "CONTROL: seed {seed:#x}");
        sim.cut_the_next_write(STAND_IN_AT, KEEP_ALIVE);
        engine.send_keep_alive().expect("the session is open");
        assert_eq!(
            sim.cut_writes(),
            [(KEEP_ALIVE, KEEP_ALIVE)],
            "seed {seed:#x}"
        );
        sim.give_room(STAND_IN_AT);
    });
}

/// Every way a peer leaves.
const LEAVES: [Leaves; 4] = [
    Leaves::Close,
    Leaves::CloseThenEnd,
    Leaves::End,
    Leaves::Reset,
];

/// A client's flush that waits for its link to write the window returns as the link's peer leaves,
/// however it leaves, and answers its puts unwritten. A session that accepts a message no link sent
/// answers them written while the failed link stands, and unwritten where its read took the link
/// apart beside the flush, as a flush of a session with no transport is. CONTROL: the flush waited. Turned red by a flush that waits for the room of a link
/// whose peer left to the end of its wait (`Session::batch_written`).
#[test]
fn a_flush_whose_peer_leaves_in_its_wait_returns_then() {
    let stands = !cfg!(all(feature = "threads", not(wz_in_place)));
    let wrong = core::cell::RefCell::new(Vec::new());
    for (unsent, answer) in [
        (SendWithoutLink::Refuse, Some(false)),
        (SendWithoutLink::Accept, Some(stands)),
    ] {
        for leaves in LEAVES {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let (_router, engine) = session_of(&sim, Session::Client, unsent);
                assert_eq!(engine.batch_door(BatchStep::Start), Some(true));
                assert_eq!(Call::Blocking.make(&engine).0, Told::Sent, "in the window");
                let left_at = leaves_in_the_next_wait(&sim, &engine, leaves);
                let wrote = engine.batch_door(BatchStep::Flush);
                let after_us = since(&sim, &left_at);
                if wrote != answer || after_us > ANSWERS_US {
                    wrong.borrow_mut().push(format!(
                        "{unsent:?} {leaves:?}: {wrote:?} after {after_us} us (seed {seed:#x})"
                    ));
                }
            });
        }
    }
    let wrong = wrong.into_inner();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Declare subscribers on `engine` until one waits for room and the peer leaves in that wait.
#[cfg(wz_told_at_once)]
fn declares_until(engine: &IpEngine, left_at: &Cell<Option<u64>>) {
    let _waited = (0..FILL)
        .map(|one| {
            engine.declare_entity_on_wire(
                &format!("demo/own/{one}"),
                WireKey::literal(),
                None,
                ListenerAsk::subscriber(Locality::Any, SubscriberSink::shared(|_| {})),
            )
        })
        .find(|_| left_at.get().is_some())
        .expect("CONTROL: a declaration waits for room");
}

/// A peer's put made after another call lost the session's one link in its wait is answered as one
/// made after the link's end: that wait was the other call's, and its end is not the put's. CONTROL:
/// the other call waited. Turned red by a wait's end left for the next put to read
/// (`SessionLinkActions::ended_a_wait`).
#[cfg(any(wz_told_at_once, feature = "query"))]
#[test]
fn a_put_after_a_call_that_lost_the_link_in_its_wait_is_answered_as_one_made_after() {
    type Waits = fn(&IpEngine, &Cell<Option<u64>>);
    #[cfg(feature = "query")]
    fn asks_until(engine: &IpEngine, left_at: &Cell<Option<u64>>) {
        let _waited = (0..FILL)
            .map(|_| Call::Get.make(engine))
            .find(|_| left_at.get().is_some())
            .expect("CONTROL: a get waits for room");
    }
    let others: &[(&str, Waits)] = &[
        #[cfg(wz_told_at_once)]
        ("declaration", declares_until),
        #[cfg(feature = "query")]
        ("get", asks_until),
    ];
    let wrong = core::cell::RefCell::new(Vec::new());
    for &(other, waits) in others {
        for leaves in LEAVES {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let (_router, engine) = session_of(&sim, Session::Peer, SendWithoutLink::Refuse);
                let left_at = leaves_in_the_next_wait(&sim, &engine, leaves);
                waits(&engine, &left_at);
                let (told, _) = Call::Blocking.make(&engine);
                if told != Told::Sent {
                    let told = format!("{other} {leaves:?}: {told:?} (seed {seed:#x})");
                    wrong.borrow_mut().push(told);
                }
            });
        }
    }
    let wrong = wrong.into_inner();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A declaration that waits for its link's room, in a session that tells its peer of each as it is
/// made, returns as the link's peer leaves. CONTROL: one of them waited. Turned red by a change that
/// waits for the room of a link whose peer left to the end of its wait (`replay::at_once`).
#[cfg(wz_told_at_once)]
#[test]
fn a_declaration_whose_peer_leaves_in_its_wait_returns_then() {
    let wrong = core::cell::RefCell::new(Vec::new());
    for leaves in LEAVES {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (_router, engine) = session_of(&sim, Session::Client, SendWithoutLink::Refuse);
            let left_at = leaves_in_the_next_wait(&sim, &engine, leaves);
            declares_until(&engine, &left_at);
            let after_us = since(&sim, &left_at);
            if after_us > ANSWERS_US {
                let late = format!("{leaves:?}: after {after_us} us (seed {seed:#x})");
                wrong.borrow_mut().push(late);
            }
        });
    }
    let wrong = wrong.into_inner();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The key the peer sends the session's own subscriber.
const IN: &str = "demo/in";

/// How many samples the peer sends while a call waits.
const SAMPLES: usize = 12;

/// The samples the peer sends: small ones, and ones each in a batch of its own, which no receive
/// buffer holds together.
static SMALL: [[u8; 1]; SAMPLES] = numbered();
static LARGE: [[u8; 900]; SAMPLES] = numbered();

/// `SAMPLES` payloads, each led by its number.
const fn numbered<const N: usize>() -> [[u8; N]; SAMPLES] {
    let mut made = [[0; N]; SAMPLES];
    let mut at = 0;
    while at < SAMPLES {
        made[at][0] = at as u8;
        at += 1;
    }
    made
}

/// Inside a wait of a call for room, the peer sends the first `each` of `left`, and the rest so
/// inside the next waits of the same call; the room is given back in the wait after the last.
fn send_beside(router: Rc<StandIn>, left: &'static [&'static [u8]], each: usize) {
    if left.is_empty() {
        return room_again(STAND_IN_AT);
    }
    let (now, rest) = left.split_at(each.min(left.len()));
    for one in now {
        router.send(Command::Push(IN, one));
    }
    turn_beside();
    beside_the_next_withheld_room(move || send_beside(router, rest, each));
}

/// What the peer sends while a call waits for its link's room is the program's after the call:
/// each sample whole, once and in its order, at steps that wait for nothing, however much of it the
/// wait read and whether or not it outgrows what the link holds. Turned red by a wait that reads
/// its link and tells its session of nothing held, and by one that reads past what it was handed.
#[test]
fn what_a_peer_sends_in_a_calls_wait_is_handed_over_after_it_whole_and_in_order() {
    let small: Vec<&'static [u8]> = SMALL.iter().map(|one| one.as_slice()).collect();
    let large: Vec<&'static [u8]> = LARGE.iter().map(|one| one.as_slice()).collect();
    // The large ones fill what the link holds, after which the call waits for room alone and none
    // of the peer's further messages ends a wait: it sends them all in one.
    let bursts: [(&'static [&'static [u8]], usize); 2] =
        [(small.leak(), 1), (large.leak(), SAMPLES)];
    for (sent, each) in bursts {
        for call in [Call::Blocking, Call::Droppable] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let (router, engine) = session_of(&sim, Session::Client, SendWithoutLink::Refuse);
                let router = Rc::new(router);
                let received: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
                let into = Arc::clone(&received);
                engine
                    .declare_entity_on_wire(
                        IN,
                        WireKey::literal(),
                        None,
                        ListenerAsk::subscriber(
                            Locality::Any,
                            SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                                into.lock().unwrap().push(sample.payload.to_vec());
                            }),
                        ),
                    )
                    .expect("the session declares the subscriber");
                sim.rest(&engine);
                sim.withhold_room(STAND_IN_AT);
                let begun = Rc::new(Cell::new(false));
                let (mark, beside) = (Rc::clone(&begun), Rc::clone(&router));
                sim.beside_withheld_room(move || {
                    mark.set(true);
                    send_beside(beside, sent, each);
                });
                let (told, _) = (0..FILL)
                    .map(|_| call.make(&engine))
                    .find(|_| begun.get())
                    .expect("CONTROL: a call waits for room");
                assert_eq!(
                    told,
                    Told::Sent,
                    "the room came back in the wait (seed {seed:#x})"
                );
                assert!(
                    received.lock().unwrap().is_empty(),
                    "no callback runs inside a call (seed {seed:#x})"
                );
                sim.rest(&engine);
                let received = received.lock().unwrap();
                assert!(
                    received.iter().map(Vec::as_slice).eq(sent.iter().copied()),
                    "{call:?} handed {:?} of {SAMPLES} (seed {seed:#x})",
                    received.iter().map(|one| one.first()).collect::<Vec<_>>()
                );
            });
        }
    }
}

/// A put that waited as its link's peer left, and left nowhere, is counted once among the messages
/// the session's links lost, whatever its call answered and however the peer left. So is each before
/// it, which its link had taken and held for a stream with no room. Turned red by a link that ends
/// with what it holds unwritten and counts none of it (`LinkTx::count_unwritten`), by a wait that
/// ends on a link that is gone and counts nothing (`Session::count_lost_waiting`), by one that
/// counts again what the link it asked counted (`SendWait::met`), or by a send gate that counts
/// nothing of a put its caller is told of (`SessionLinkActions::dispatch_network_message_at`).
#[cfg(feature = "session-counts")]
#[test]
fn a_put_whose_link_goes_in_its_wait_is_counted_lost_once() {
    for session in [Session::Client, Session::Peer] {
        for unsent in [SendWithoutLink::Refuse, SendWithoutLink::Accept] {
            for call in [Call::Blocking, Call::Droppable] {
                for leaves in LEAVES {
                    each_seed(|seed| {
                        let sim = Sim::new(seed);
                        let (router, engine) = session_of(&sim, session, unsent);
                        router.freeze();
                        sim.withhold_room(STAND_IN_AT);
                        let left = Rc::new(Cell::new(false));
                        let (mark, clock) = (Rc::clone(&left), sim.clock());
                        #[cfg(all(feature = "threads", not(wz_in_place)))]
                        let beside = engine.clone();
                        sim.beside_withheld_room(move || {
                            clock.advance_ms(LEAVES_MS);
                            mark.set(true);
                            leave_stream_beside(STAND_IN_AT, leaves);
                            #[cfg(all(feature = "threads", not(wz_in_place)))]
                            while beside.faces_up() > 0 {
                                let _ = wz_capi_port::SessionDrive::read(&*beside, false);
                            }
                        });
                        let puts = (1..=FILL)
                            .find(|_| {
                                let _ = call.make(&engine);
                                left.get()
                            })
                            .expect("CONTROL: a call waits for room");
                        assert!(puts > 1, "CONTROL: the link took one before it");
                        sim.reads_until(&engine, "the session to know of the end", || {
                            engine.faces_up() == 0
                        });
                        let counts = wz_capi_port::SessionApi::session_counts(&*engine)
                            .expect("an open session reads its counts");
                        assert_eq!(
                            counts.messages_lost, puts as u64,
                            "seed {seed:#x}: {session:?} {unsent:?} {call:?} {leaves:?}"
                        );
                    });
                }
            }
        }
    }
}
