// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A send that waits for its link's room as the link's peer leaves, by a Close whose sockets stay
//! open and full, by the end of its stream or by its reset: the call returns then, and says that
//! nothing of the message left. Its deadline is a live link's. Where the session's read runs beside
//! the call it takes the link apart inside the wait; where the call is the session's one thread, the
//! wait itself is what learns that the peer left.

use std::cell::Cell;
use std::rc::Rc;

use wz_capi_port::{FanoutError, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::policy::SendWithoutLink;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, leave_stream_beside, IpEngine, Leaves, Sim, StandIn, STAND_IN_AT};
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
    #[cfg(feature = "query")]
    Get,
}

/// Every call of the table.
const CALLS: &[Call] = &[
    Call::Blocking,
    Call::Droppable,
    #[cfg(feature = "query")]
    Call::Get,
];

/// What a call told its caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Told {
    Sent,
    Unsent,
    Other,
}

impl Call {
    /// Whether the call asks, and its callback tells its caller that nobody answers.
    fn asks(self) -> bool {
        #[cfg(feature = "query")]
        return matches!(self, Self::Get);
        #[cfg(not(feature = "query"))]
        false
    }

    /// Make the call on `engine`.
    fn make(self, engine: &IpEngine) -> Told {
        let put = |congestion| {
            let options = PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(congestion);
            match engine.publish_on_wire_all(KEY, &WireKey::literal(), b"left", &options) {
                Ok(_) => Told::Sent,
                Err(FanoutError::LinkLost) => Told::Unsent,
                Err(_) => Told::Other,
            }
        };
        match self {
            Self::Blocking => put(CongestionControl::Block),
            Self::Droppable => put(CongestionControl::Drop),
            #[cfg(feature = "query")]
            Self::Get => {
                let options = wz_session_core::query_options::QueryOptions::get();
                match super::get::ask(engine, KEY, &options, None).0 {
                    Ok(_) => Told::Sent,
                    // The link the request was on is gone, or the session with it.
                    Err(wz_capi_port::Refusal::Unavailable | wz_capi_port::Refusal::Closed) => {
                        Told::Unsent
                    }
                    Err(_) => Told::Other,
                }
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
                Session::Peer => WhatAmI::Peer,
            },
            redial_ms: match session {
                Session::Client | Session::Peer => core::num::NonZeroU64::new(50),
                Session::EndingClient => None,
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
/// room, and how long after that it told it, in microseconds. The CONTROL is that a call waited:
/// the session makes calls, its link taking none of them, until one does.
fn told_as_the_peer_leaves(
    seed: u64,
    (session, unsent): (Session, SendWithoutLink),
    call: Call,
    leaves: Leaves,
) -> (Told, u64) {
    let sim = Sim::new(seed);
    let (_router, engine) = session_of(&sim, session, unsent);
    sim.withhold_room(STAND_IN_AT);
    let left_at = Rc::new(Cell::new(None));
    let (mark, clock) = (Rc::clone(&left_at), sim.clock());
    #[cfg(not(wz_in_place))]
    let beside = engine.clone();
    sim.beside_withheld_room(move || {
        clock.advance_ms(LEAVES_MS);
        mark.set(Some(clock.now_us()));
        leave_stream_beside(STAND_IN_AT, leaves);
        // The session's read, on the thread it has beside the call.
        #[cfg(not(wz_in_place))]
        while beside.faces_up() > 0 {
            let _ = wz_capi_port::SessionDrive::read(&*beside, false);
        }
    });
    let told = (0..FILL)
        .map(|_| call.make(&engine))
        .find(|_| left_at.get().is_some())
        .expect("CONTROL: a call waits for room");
    let left_at = left_at.get().expect("the peer left in that call");
    (told, sim.clock().now_us().saturating_sub(left_at))
}

/// Every call that waits as its link's peer leaves, however the peer leaves and whatever the
/// session is once its link is gone, returns as the peer leaves and tells its caller that nothing
/// was sent, or, in a session that accepts a message no link sent, that it was accepted. A peer's
/// get is answered as sent, to nobody, whatever the session accepts, as zenoh-pico's peer's is
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, &curr_peer->_socket);`). Turned red
/// by a wait that runs to the message's deadline on a link whose peer left, by a session's Close
/// that waits for room of such a link before the wait ends, and by a message that waited and left
/// nowhere answered as sent.
#[test]
fn a_call_whose_peer_leaves_in_its_wait_returns_then_and_says_nothing_was_sent() {
    let answers = [
        (SendWithoutLink::Refuse, Told::Unsent),
        (SendWithoutLink::Accept, Told::Sent),
    ];
    let mut wrong = Vec::new();
    for session in [Session::Client, Session::EndingClient, Session::Peer] {
        for (unsent, answer) in answers {
            for &call in CALLS {
                let answer = if matches!(session, Session::Peer) && call.asks() {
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
                        let (told, after_us) =
                            told_as_the_peer_leaves(seed, (session, unsent), call, leaves);
                        // A session that ended answers a get as ended, whatever it accepts.
                        let ended = matches!(session, Session::EndingClient)
                            && unsent == SendWithoutLink::Accept
                            && told == Told::Unsent;
                        if (told != answer && !ended) || after_us > ANSWERS_US {
                            seen.set(Some((seed, told, after_us)));
                        }
                    });
                    if let Some((seed, told, after_us)) = seen.get() {
                        wrong.push(format!(
                            "{session:?} {unsent:?} {call:?} {leaves:?}: {told:?} after \
                             {after_us} us (seed {seed:#x})"
                        ));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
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
        for call in [Call::Blocking, Call::Droppable] {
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
                    let at_the_end = [(); 3].map(|()| call.make(&engine));
                    assert_eq!(sim.clock().now_us(), began_us, "CONTROL: no put waited");
                    sim.reads_until(&engine, "the session to know of the end", || {
                        engine.faces_up() == 0
                    });
                    let after = call.make(&engine);
                    let (peer, known) = match session {
                        Session::Peer => (true, Told::Sent),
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
