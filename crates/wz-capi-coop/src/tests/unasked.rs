// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A get of two peers, one of which is not asked: its link has no room for the request to the end
//! of its wait, or ends as the request is sent. The other answers whole, and the get's callback is
//! told once, behind that answer, that a peer was not asked. The session listens and both peers
//! dial it, in the simulated world, under each seed of its list.

use std::cell::Cell;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use wz_capi_port::{FanoutError, GetOf, GetOrder, GetsOwner, Refusal, ReplyCallback, WireKey};
#[cfg(wz_asks_again)]
use wz_capi_port::{LegLeft, LegsLeft};
#[cfg(any(feature = "app-transport", wz_request_waits, wz_asks_again))]
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::WhatAmI;

use super::get::{errors_after, remote_get, telling_no_cut};
use super::sim::{
    each_seed, leave_stream_beside, room_again, IpEngine, Leaves, Sim, StandIn, SESSION_HOST,
};
use super::{client_config, config_zid, Command};
use crate::{CoopConfig, EngineHold, OpenKeyIds};

/// The key each get asks, which the other peer answers.
const KEY: &str = "demo/unasked/a";

/// The wait of a message for its link's room, in microseconds: well inside the session's lease.
const WAIT_US: u64 = 50_000;

/// More puts than a link's buffers hold before one waits.
const FILLS: usize = 4_096;

/// What asks.
#[derive(Clone, Copy, Debug)]
enum Asks {
    Get,
    Querier,
    #[cfg(all(feature = "liveliness", feature = "liveliness-get"))]
    Tokens,
}

const EACH: &[Asks] = &[
    Asks::Get,
    Asks::Querier,
    #[cfg(all(feature = "liveliness", feature = "liveliness-get"))]
    Asks::Tokens,
];

/// What a get's callback was handed, and whether it ended.
#[derive(Default)]
struct Told {
    ended: bool,
    replies: Vec<(ReplyKind, String, Vec<u8>)>,
}

/// The end of the callback that holds it.
struct Ends(Arc<Mutex<Told>>);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.lock().unwrap().ended = true;
    }
}

impl Asks {
    fn ask(self, engine: &IpEngine) -> (Result<usize, Refusal>, Arc<Mutex<Told>>) {
        self.ask_by(engine, remote_get(), 0)
    }

    /// [`Self::ask`], a query's as `options` state it, whose deadline is `timeout_ms` from now, the
    /// platform's where that is zero.
    fn ask_by(
        self,
        engine: &IpEngine,
        mut options: wz_session_core::query_options::QueryOptions,
        timeout_ms: u32,
    ) -> (Result<usize, Refusal>, Arc<Mutex<Told>>) {
        if timeout_ms != 0 {
            options.timeout_ms = timeout_ms;
        }
        let told: Arc<Mutex<Told>> = Arc::default();
        let ends = Ends(Arc::clone(&told));
        let callback = ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
            ends.0.lock().unwrap().replies.push((
                reply.kind,
                reply.keyexpr.to_owned(),
                reply.payload.to_vec(),
            ));
        });
        let mut query = options.ask();
        let of = match self {
            Self::Get => GetOf::Query(query),
            Self::Querier => {
                query.owner = Some(GetsOwner::of_querier(core::ptr::from_ref(engine)));
                GetOf::Query(query)
            }
            #[cfg(all(feature = "liveliness", feature = "liveliness-get"))]
            Self::Tokens => GetOf::tokens(timeout_ms),
        };
        let issued = engine.issue_get(
            &GetOrder::plain(KEY, &WireKey::literal(), of),
            None,
            callback,
        );
        (issued, told)
    }
}

/// A session that listens, the peer that is not asked and the one that answers each get, each with
/// the address its stream is read at.
struct World {
    sim: Sim,
    engine: EngineHold<IpEngine>,
    peers: [(StandIn, SocketAddr); 2],
}

impl World {
    fn new(seed: u64, tells: bool) -> Self {
        Self::of(seed, WhatAmI::Peer, tells)
    }

    /// [`Self::new`], both that dial the session in the role `peers`.
    fn of(seed: u64, peers: WhatAmI, tells: bool) -> Self {
        Self::between(seed, peers, WAIT_US, |config| {
            if tells {
                crate::engine::resolve_policy(config)
            } else {
                telling_no_cut(config)
            }
        })
    }

    /// [`Self::new`], both that dial the session in the role `peers`, a message that may be dropped
    /// waiting `drop_us` for its link's room, the session under the policies `policy` makes of its
    /// config.
    fn between(
        seed: u64,
        peers: WhatAmI,
        drop_us: u64,
        policy: impl FnOnce(&super::Stated) -> wz_session_core::policy::SessionPolicy,
    ) -> Self {
        Self::queued(seed, peers, policy, |queue| TxQueueConf {
            wait_before_drop_us: drop_us,
            ..queue
        })
    }

    /// [`Self::between`], each link's queue as `queue` makes it of the scene's.
    fn queued(
        seed: u64,
        peers: WhatAmI,
        policy: impl FnOnce(&super::Stated) -> wz_session_core::policy::SessionPolicy,
        queue: impl FnOnce(TxQueueConf) -> TxQueueConf,
    ) -> Self {
        Self::stated(seed, peers, policy, |stated| {
            stated.with(|config| CoopConfig {
                tx_queue: queue(config.tx_queue),
                ..config
            })
        })
    }

    /// [`Self::between`], what the session's open states as `states` makes it of the scene's.
    fn stated(
        seed: u64,
        peers: WhatAmI,
        policy: impl FnOnce(&super::Stated) -> wz_session_core::policy::SessionPolicy,
        states: impl FnOnce(super::Stated) -> super::Stated,
    ) -> Self {
        let sim = Sim::new(seed);
        let to = SocketAddr::new(SESSION_HOST, 7447);
        let config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                max_faces: 2,
                tx_queue: TxQueueConf {
                    wait_before_close_us: WAIT_US,
                    wait_before_drop_us: WAIT_US,
                    no_progress_us: None,
                    expiry_keeps_session: true,
                    ..super::one_batch_a_lane(config.tx_queue)
                },
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            });
        let config = states(config).listen(vec![format!("tcp/{to}")]);
        let policy = policy(&config);
        let engine = sim
            .open_ip_keyed(SESSION_HOST, config, policy, OpenKeyIds::none())
            .expect("the session opens");
        let host = |last| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
        let peers = [(3, 0xc1), (4, 0xc2)].map(|(last, zid)| {
            let peer = sim.tcp_stand_in_dialling(host(last), to, zid, peers);
            let faces = engine.faces_up();
            sim.steps_until(&engine, 0, "the peer's face", || {
                engine.faces_up() == faces + 1
            });
            peer.send(Command::Answer("demo/unasked/**", b"whole"));
            #[cfg(all(feature = "liveliness", feature = "liveliness-get"))]
            peer.send(Command::HoldToken(9, KEY));
            let at = sim.dialled_from(host(last), to).expect("the peer dialled");
            (peer, at)
        });
        sim.rest(&engine);
        Self { sim, engine, peers }
    }

    /// Take the room of the links of `stalled`, and fill what each holds of its own: how many puts
    /// they held before the one that found them full.
    fn stall(&self, stalled: &[usize]) -> usize {
        for &n in stalled {
            self.sim.withhold_room(self.peers[n].1);
        }
        let waited = Rc::new(Cell::new(false));
        let full = Rc::clone(&waited);
        self.sim.beside_withheld_room(move || full.set(true));
        let held = (0..FILLS)
            .find(|_| {
                let put = self.fill();
                waited.get() && (put.is_err() || stalled.len() < self.peers.len())
            })
            .expect("CONTROL: a put finds each of them full");
        assert_eq!(self.engine.faces_up(), 2, "CONTROL: their links stand");
        held
    }

    /// Step the session through `ms` of the clock: one that owes a full link a write does not rest.
    #[cfg(wz_asks_again)]
    fn stands_for(&self, ms: u64) {
        let until_us = self.sim.clock().now_us() + ms * 1_000;
        self.sim
            .steps_with_time(&self.engine, 10, "the time to pass", || {
                self.sim.clock().now_us() >= until_us
            });
    }

    /// One of the puts [`Self::stall`] fills the links with.
    fn fill(&self) -> Result<usize, FanoutError> {
        self.engine.publish_on_wire_all(
            "demo/fill",
            &WireKey::literal(),
            &[b'f'; 512],
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block),
        )
    }

    /// Take the room of the links of `stalled`, and fill what each holds of its own, with no send's
    /// wait spent on them: a peer found at rest by one is waited for by no send after it until it takes more
    /// (`Session::progress_left_us`). Each reads what found its link full, and the puts the links then
    /// held are made again.
    #[cfg(not(wz_in_place))]
    fn fill_unwaited(&self, stalled: &[usize]) {
        let held = self.stall(stalled);
        for &n in stalled {
            self.sim.give_room(self.peers[n].1);
        }
        self.sim.rest(&self.engine);
        for &n in stalled {
            self.sim.withhold_room(self.peers[n].1);
        }
        let waited = Rc::new(Cell::new(false));
        let full = Rc::clone(&waited);
        self.sim.beside_withheld_room(move || full.set(true));
        for put in 0..held {
            assert_eq!(self.fill(), Ok(0), "CONTROL: put {put} of {held}");
        }
        assert!(!waited.get(), "CONTROL: none of them waits");
    }

    /// What `make` comes to in the callback of a get asked now, before the links fill: on the
    /// session's reader, which waits for no link's room. Read once [`Self::called`] answers it.
    fn in_a_callback<T: Send + 'static>(
        &self,
        case: &str,
        make: impl Fn(&IpEngine) -> T + Send + Sync + 'static,
    ) -> Arc<Mutex<Option<T>>> {
        let made: Arc<Mutex<Option<T>>> = Arc::default();
        let (into, engine) = (
            Arc::clone(&made),
            core::ptr::from_ref::<IpEngine>(&self.engine) as usize,
        );
        let callback = ReplyCallback::shared(move |_: &ReplyRef<'_>| {
            let mut into = into.lock().unwrap();
            if into.is_none() {
                // SAFETY: the session outlives its callbacks, and is stepped by this test alone.
                let engine = unsafe { &*(engine as *const IpEngine) };
                *into = Some(make(engine));
            }
        });
        let asked = self.engine.issue_get(
            &GetOrder::plain(KEY, &WireKey::literal(), GetOf::Query(remote_get().ask())),
            None,
            callback,
        );
        assert_eq!(
            asked,
            Ok(2),
            "CONTROL: {case}: asked before the links filled"
        );
        made
    }

    /// What the callback of [`Self::in_a_callback`] made, the session stepped until it did.
    fn called<T>(&self, made: &Mutex<Option<T>>) -> T {
        self.sim
            .steps_until(&self.engine, 0, "the callback to make it", || {
                made.lock().unwrap().is_some()
            });
        made.lock().unwrap().take().expect("made in the callback")
    }

    /// What the get that answered `told` came to: how many replies, and each error after them.
    fn end(&self, told: &Mutex<Told>) -> (usize, Vec<Vec<u8>>) {
        self.sim.steps_until(&self.engine, 0, "the get to end", || {
            told.lock().unwrap().ended
        });
        let told = told.lock().unwrap();
        let (replies, errors) = errors_after(&told.replies);
        assert_eq!(
            told.replies.len(),
            replies + errors.len(),
            "no reply behind the error"
        );
        (replies, errors.into_iter().map(<[u8]>::to_vec).collect())
    }
}

/// A get one of whose peers' links has no room to the end of the request's wait is asked of the
/// other alone, and told so once behind the other's answer; in a session that tells no cut, by its
/// end alone. One whose link has room again within the wait is asked of both and told nothing, as
/// is one asked before the link filled, or left in a link that was not yet found full
/// (`StreamFlow::write_frame`), which are the CONTROLs. Turned red by an issue that takes
/// the leg back and leaves the get answered (`GetSend::cut_by`).
#[test]
fn a_get_that_left_out_a_peer_whose_link_is_full_is_told_so_once() {
    each_seed(|seed| {
        for (&asks, tells) in EACH.iter().flat_map(|asks| [(asks, true), (asks, false)]) {
            let case = format!("seed {seed:#x}, {asks:?}, tells {tells}");
            let world = World::new(seed, tells);
            let (issued, told) = asks.ask(&world.engine);
            assert_eq!(issued, Ok(2), "CONTROL: {case}: both have room");
            assert_eq!(world.end(&told).1, Vec::<Vec<u8>>::new(), "CONTROL: {case}");

            let slow = world.peers[0].1;
            // A send that ends in its call waits for a link no send spent a wait on, and one that
            // does not once what the link holds of its own is full.
            #[cfg(wz_in_place)]
            world.sim.withhold_room(slow);
            #[cfg(not(wz_in_place))]
            world.fill_unwaited(&[0]);
            // A send that ends in its call leaves a message that may be dropped, as the Interest of a
            // liveliness get is, in a link it did not find full, for the peer to read.
            let waits = !cfg!(wz_in_place) || matches!(asks, Asks::Get | Asks::Querier);
            let waited = Rc::new(Cell::new(false));
            let gives = Rc::clone(&waited);
            if waits {
                world.sim.beside_withheld_room(move || {
                    gives.set(true);
                    room_again(slow);
                });
            }
            let (issued, told) = asks.ask(&world.engine);
            assert_eq!(waited.get(), waits, "CONTROL: {case}: the full link");
            if !waits {
                world.sim.give_room(slow);
            }
            assert_eq!(issued, Ok(2), "CONTROL: {case}: room within the wait");
            assert_eq!(world.end(&told).1, Vec::<Vec<u8>>::new(), "CONTROL: {case}");

            world.stall(&[0]);
            let (issued, told) = asks.ask(&world.engine);
            assert_eq!(issued, Ok(1), "{case}: the peer with room alone");
            let expected = if tells {
                vec![b"Link full".to_vec()]
            } else {
                Vec::new()
            };
            assert_eq!(world.end(&told), (1, expected), "{case}");
        }
    });
}

/// How long a get whose deadline comes within its request's wait stands, in milliseconds.
#[cfg(wz_request_waits)]
const SHORT_MS: u32 = 20;

/// Run the clock to the deadline of a get asked for [`SHORT_MS`] inside its request's wait, the read
/// beside the call finding it there, as a session's own thread does.
#[cfg(all(wz_request_waits, feature = "threads"))]
fn read_past_the_deadline(world: &World) {
    let (clock, beside) = (world.sim.clock(), world.engine.clone());
    world.sim.beside_withheld_room(move || {
        clock.advance_ms(u64::from(SHORT_MS));
        let _ = wz_capi_port::SessionDrive::read(&*beside, false);
    });
}

/// A get whose request finds a link full waits for its room no longer than to its own deadline, and is
/// told what came of it once: refused by its call, its callback let go of with nothing told, where no
/// link took the request, and by its callback, once, where one did, its call counting that one. The
/// links the wait ended on stand, and take the next get as they have room; the get with time left waits
/// their whole wait ([`a_get_that_may_be_dropped_waits_as_a_droppable_message_does`]). Turned red by a wait that outlasts the get
/// (`SendWait::ends_by`), by a sweep that tells a get of its deadline while its request waits
/// (`SessionTables::take_deadline`), by a deadline not given back (`SessionTables::give_deadline`), or
/// by one that ends the link as its own spent wait would.
#[cfg(wz_request_waits)]
#[test]
fn a_get_waits_for_its_links_room_to_its_own_deadline_and_is_told_once() {
    let short_us = u64::from(SHORT_MS) * 1_000;
    each_seed(|seed| {
        for (&asks, stalled) in EACH
            .iter()
            .flat_map(|asks| [(asks, &[0, 1][..]), (asks, &[0])])
        {
            let case = format!("seed {seed:#x}, {asks:?}, full {stalled:?}");
            let world = World::new(seed, true);
            for (peer, _) in &world.peers {
                peer.send(Command::Silence);
            }
            world.sim.rest(&world.engine);
            world.fill_unwaited(stalled);
            #[cfg(feature = "threads")]
            read_past_the_deadline(&world);
            let from_us = world.sim.clock().now_us();
            let (issued, told) = asks.ask_by(&world.engine, remote_get(), SHORT_MS);
            let took_us = world.sim.clock().now_us() - from_us;
            // At most the look the read ran the clock in, past the deadline.
            assert!(
                (short_us..=short_us + 1_000).contains(&took_us),
                "{case}: held for {took_us} us"
            );
            if stalled.len() == world.peers.len() {
                assert_eq!(issued, Err(Refusal::Unavailable), "{case}");
                let told = told.lock().unwrap();
                assert!(told.ended, "{case}: let go of by the call");
                assert!(told.replies.is_empty(), "{case}: {:?}", told.replies);
            } else {
                assert_eq!(issued, Ok(1), "{case}: the peer with room alone");
                // The peer with room keeps quiet of a query, and says which tokens it holds.
                let (replies, errors) = world.end(&told);
                assert_eq!(errors.len(), 1, "{case}: {errors:?}");
                if !matches!(asks, Asks::Get | Asks::Querier) {
                    assert!(replies <= 1, "{case}: {replies}");
                } else {
                    assert_eq!((replies, &errors[0][..]), (0, &b"Timeout"[..]), "{case}");
                }
            }
            assert_eq!(world.engine.faces_up(), 2, "{case}: the links stand");

            for &n in stalled {
                world.sim.give_room(world.peers[n].1);
            }
            world.sim.rest(&world.engine);
            let from_us = world.sim.clock().now_us();
            let (issued, _) = asks.ask(&world.engine);
            assert_eq!(issued, Ok(2), "{case}: room again");
            assert_eq!(world.sim.clock().now_us(), from_us, "{case}: at once");
        }
    });
}

/// A peer that takes nothing is waited for once by all that wait for it, those among them that leave by
/// their own deadline: each get waits what the ones before it left of the peer's wait, and once that
/// is over the next get and the next put are refused at once, whichever get asks and whether the
/// link's stack counts what its peer took or not. A peer that takes more is waited for anew. Turned
/// red by a rest of the peer that each wait counts from its own begin (`PeerProgress::rests_anew`).
#[cfg(all(
    wz_request_waits,
    wz_peer_progress,
    feature = "push",
    feature = "listen"
))]
#[test]
fn gets_that_leave_by_their_deadlines_count_on_in_their_peers_wait() {
    let short_us = u64::from(SHORT_MS) * 1_000;
    each_seed(|seed| {
        for (&asks, stalled) in EACH
            .iter()
            .flat_map(|asks| [(asks, &[0, 1][..]), (asks, &[0])])
        {
            for counts in [true, false] {
                let case = format!("seed {seed:#x}, {asks:?}, full {stalled:?}, counts {counts}");
                let world = World::new(seed, true);
                if !counts {
                    world.sim.count_nothing_of_peers();
                }
                world.fill_unwaited(stalled);
                let clock = world.sim.clock();
                let left = match stalled.len() {
                    1 => Ok(1),
                    _ => Err(Refusal::Unavailable),
                };
                let mut rest_us = WAIT_US;
                for get in 0..4 {
                    let from_us = clock.now_us();
                    let (issued, _) = asks.ask_by(&world.engine, remote_get(), SHORT_MS);
                    let took_us = clock.now_us() - from_us;
                    assert_eq!(issued, left, "{case}: get {get}");
                    let due_us = short_us.min(rest_us);
                    // The rest is counted in whole milliseconds.
                    assert!(
                        took_us.abs_diff(due_us) <= 1_000,
                        "{case}: get {get} held for {took_us} us of {due_us}"
                    );
                    rest_us = rest_us.saturating_sub(took_us);
                    if get == 3 {
                        assert_eq!(took_us, 0, "{case}: the peer's wait is over");
                    }
                }
                let from_us = clock.now_us();
                assert!(world.fill().is_err(), "{case}: the put is given up");
                assert_eq!(clock.now_us(), from_us, "{case}: at once too");
                assert_eq!(world.engine.faces_up(), 2, "{case}: the links stand");
            }
        }
    });
}

/// The same of gets that may be dropped, whose peer is waited for `wait_before_drop`: past it the next
/// get and the next droppable put are dropped at once. Turned red by a peer that falls behind only where
/// one message waited the whole of it (`Session::drop_rest_left_us`).
#[cfg(all(wz_request_waits, wz_drop_marks))]
#[test]
fn gets_that_may_be_dropped_count_on_in_their_peers_wait_too() {
    each_seed(|seed| {
        for asks in [Asks::Get, Asks::Querier] {
            let case = format!("seed {seed:#x}, {asks:?}");
            let world = World::new(seed, true);
            world.fill_unwaited(&[0, 1]);
            let clock = world.sim.clock();
            let mut waited_us = 0;
            for get in 0..5 {
                let from_us = clock.now_us();
                let options = remote_get().with_congestion_control(CongestionControl::Drop);
                let (issued, _) = asks.ask_by(&world.engine, options, SHORT_MS);
                assert_eq!(issued, Err(Refusal::Unavailable), "{case}: get {get}");
                let took_us = clock.now_us() - from_us;
                assert!(
                    took_us <= u64::from(SHORT_MS) * 1_000 + 1_000,
                    "{case}: get {get} held for {took_us} us"
                );
                waited_us += took_us;
                if get == 4 {
                    assert_eq!(took_us, 0, "{case}: the peer's wait is over");
                }
            }
            // One get past the wait at most: the one that found it over.
            assert!(
                (WAIT_US..=WAIT_US + u64::from(SHORT_MS) * 1_000 + 2_000).contains(&waited_us),
                "{case}: held for {waited_us} us"
            );
            let from_us = clock.now_us();
            let _ = world.engine.publish_on_wire_all(
                "demo/fill",
                &WireKey::literal(),
                b"dropped",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Drop),
            );
            assert_eq!(clock.now_us(), from_us, "{case}: a put at once too");
            assert_eq!(world.engine.faces_up(), 2, "{case}: the links stand");
        }
    });
}

/// A long request its link took the first fragments of is given up with its get: the message after it
/// waits behind nothing of it. Turned red by a chain the link keeps for a sender that comes back no
/// more (`RequestLeg::send_on`).
#[cfg(wz_request_waits)]
#[test]
fn a_long_request_its_get_ended_before_holds_no_message_after_it() {
    each_seed(|seed| gives_a_long_request_up(seed, &World::new(seed, true), 2));
}

/// [`a_long_request_its_get_ended_before_holds_no_message_after_it`], of a request the session's router
/// asks the faces. Turned red by a chain a face's link keeps for the get that ended
/// (`Session::owed_legs`).
#[cfg(all(
    feature = "router",
    feature = "key-matching-listener",
    wz_request_waits
))]
#[test]
fn a_long_request_the_router_asks_its_get_ended_before_holds_no_message_after_it() {
    each_seed(|seed| {
        let world = World::of(seed, WhatAmI::Client, true);
        assert_eq!(world.engine.route_faces(), 2, "the router holds both faces");
        for (peer, _) in &world.peers {
            peer.send(Command::DeclareQueryable(1, KEY, false));
        }
        world.sim.rest(&world.engine);
        // The router's leg is the get's one.
        gives_a_long_request_up(seed, &world, 1);
    });
}

/// A long get of `world`, whose first peer takes none of it, ends by its deadline: no link keeps a
/// chain of it, and once that peer takes messages again the next get, of `legs` legs, is asked of both
/// at once.
#[cfg(wz_request_waits)]
fn gives_a_long_request_up(seed: u64, world: &World, legs: usize) {
    use wz_session_core::query_mode::ConsolidationMode;

    let (sim, slow) = (&world.sim, world.peers[0].1);
    sim.withhold_room(slow);
    let long = remote_get()
        .with_payload(vec![
            b'l';
            wz_session_core::caps::PICO_FRAG_MAX_BYTES - 1_024
        ])
        .with_congestion_control(CongestionControl::Block);
    let from_us = sim.clock().now_us();
    let _ = Asks::Get.ask_by(&world.engine, long, SHORT_MS);
    let took_us = sim.clock().now_us() - from_us;
    assert!(
        (u64::from(SHORT_MS) * 1_000..WAIT_US).contains(&took_us),
        "seed {seed:#x}: CONTROL: it waited to its deadline, {took_us} us"
    );
    assert!(
        !world.engine.keeps_chain_of(&|sender| sender != 0),
        "seed {seed:#x}: a link keeps the request's chain for the get that ended"
    );
    sim.give_room(slow);
    let from_us = sim.clock().now_us();
    // Each answer told, though both are on one key.
    let each = remote_get().with_consolidation(ConsolidationMode::None);
    let (issued, told) = Asks::Get.ask_by(&world.engine, each, 0);
    assert_eq!(issued, Ok(legs), "seed {seed:#x}");
    assert_eq!(sim.clock().now_us(), from_us, "seed {seed:#x}: at once");
    let (replies, errors) = world.end(&told);
    assert_eq!(replies, 2, "seed {seed:#x}: both answer");
    assert!(errors.is_empty(), "seed {seed:#x}: {errors:?}");
}

/// A get whose request may be dropped waits for a full link as a droppable message does, and no longer:
/// its call refuses it, and its callback is let go of with nothing told.
/// The CONTROL is the same get that may not be dropped. Turned red by a request that waits as one that
/// may not be whatever its congestion control (`Session::bound_by_the_get`).
#[cfg(all(wz_request_waits, feature = "push"))]
#[test]
fn a_get_that_may_be_dropped_waits_as_a_droppable_message_does() {
    const DROP_US: u64 = 5_000;
    each_seed(|seed| {
        for asks in [Asks::Get, Asks::Querier] {
            for (congestion, waits) in [
                (CongestionControl::Drop, DROP_US..DROP_US + 1_000),
                (CongestionControl::Block, WAIT_US..WAIT_US + 1_000),
            ] {
                let case = format!("seed {seed:#x}, {asks:?}, {congestion:?}");
                let world = World::between(seed, WhatAmI::Peer, DROP_US, |config| {
                    crate::engine::resolve_policy(config)
                });
                world.fill_unwaited(&[0, 1]);
                let from_us = world.sim.clock().now_us();
                let options = remote_get().with_congestion_control(congestion);
                let (issued, told) = asks.ask_by(&world.engine, options, 200);
                let took_us = world.sim.clock().now_us() - from_us;
                assert!(waits.contains(&took_us), "{case}: held for {took_us} us");
                assert_eq!(issued, Err(Refusal::Unavailable), "{case}");
                let told = told.lock().unwrap();
                assert!(told.ended && told.replies.is_empty(), "{case}");
                assert_eq!(world.engine.faces_up(), 2, "{case}: the links stand");
            }
        }
    });
}

/// A get of a session its program drives, whose sends wait for no link's room, is asked of the peer
/// whose link has some and told once, behind that peer's answer, of the one whose link is full; it is
/// told nothing where both have room, which is the CONTROL, and refused by its call alone where
/// neither has. Turned red by an issue that takes a leg back whose send gave it up with no wait and
/// leaves the get answered (`GetSend::cut_by`).
#[cfg(feature = "app-transport")]
#[test]
fn a_get_of_a_driven_session_is_told_of_a_peer_whose_link_is_full() {
    each_seed(|seed| {
        for (&asks, tells) in EACH.iter().flat_map(|asks| [(asks, true), (asks, false)]) {
            for stalled in [&[][..], &[0], &[0, 1]] {
                let case = format!("seed {seed:#x}, {asks:?}, tells {tells}, full {stalled:?}");
                let world = World::new(seed, tells);
                if !stalled.is_empty() {
                    world.stall(stalled);
                }
                world.engine.driven_by_program();
                let from_us = world.sim.clock().now_us();
                let (issued, told) = asks.ask(&world.engine);
                #[cfg(not(wz_in_place))]
                assert_eq!(
                    world.sim.clock().now_us(),
                    from_us,
                    "CONTROL: {case}: no wait"
                );
                #[cfg(wz_in_place)]
                let _ = from_us;
                match stalled.len() {
                    0 => assert_eq!(issued, Ok(2), "CONTROL: {case}"),
                    1 => assert_eq!(issued, Ok(1), "{case}: the peer with room alone"),
                    _ => assert_eq!(issued, Err(Refusal::Unavailable), "{case}"),
                }
                let cut = tells && stalled.len() == 1;
                let errors = cut.then(|| b"Link full".to_vec());
                let (replies, told) = world.end(&told);
                assert_eq!(told, errors.into_iter().collect::<Vec<_>>(), "{case}");
                match stalled.len() {
                    0 => assert_ne!(replies, 0, "CONTROL: {case}"),
                    full => assert_eq!(replies, 2 - full, "{case}: the peer asked alone"),
                }
            }
        }
    });
}

/// A droppable put is one loss of each full link, of the transport's drops and of the link's lost
/// messages, whether it waited for room or, made in a callback, waited for none. One of a session its
/// program drives is a loss of each full link too, and one drop of the session's, as no link was sent
/// it: answered as sent where the other link took it, and refused where none did. Turned red by a
/// send that waits for no room and counts its drop once for the put, on no link, or both ways, or by
/// a refused put its session counts as no drop (`Session::count_unsent_drop`).
#[cfg(all(
    feature = "app-transport",
    feature = "link-facts",
    feature = "transport-stats"
))]
#[test]
fn a_droppable_put_is_a_loss_of_each_full_link_whether_it_waited_or_not() {
    let put = |engine: &IpEngine| {
        engine.publish_on_wire_all(
            "demo/fill",
            &WireKey::literal(),
            b"dropped",
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Drop),
        )
    };
    let counts = |engine: &IpEngine| {
        let lost = wz_capi_port::SessionApi::session_link_counts(engine).messages_lost_this_life;
        (lost, engine.transport_stats().tx.n_dropped)
    };
    each_seed(|seed| {
        for stalled in [&[0][..], &[0, 1]] {
            let case = format!("seed {seed:#x}, full {stalled:?}");
            let full = (stalled.len() as u64, stalled.len());
            let world = World::new(seed, true);
            let inner = world.in_a_callback(&case, move |engine| {
                let before = counts(engine);
                let answer = put(engine);
                let after = counts(engine);
                (answer, (after.0 - before.0, after.1 - before.1))
            });
            world.stall(stalled);

            let before = counts(&world.engine);
            let waited = put(&world.engine);
            let after = counts(&world.engine);
            let by_wait = (after.0 - before.0, after.1 - before.1);
            assert_eq!(by_wait, full, "{case}: waited, answered {waited:?}");

            let (answer, by_callback) = world.called(&inner);
            assert_eq!(by_callback, full, "{case}: in a callback");
            assert_eq!(answer, waited, "{case}: answered as the one that waited");

            world.engine.driven_by_program();
            let before = counts(&world.engine);
            let driven = put(&world.engine);
            let after = counts(&world.engine);
            let by_program = (after.0 - before.0, after.1 - before.1);
            let answer = if stalled.len() < world.peers.len() {
                Ok(0)
            } else {
                Err(FanoutError::HeldConduit)
            };
            assert_eq!(driven, answer, "{case}: driven");
            assert_eq!(by_program, (full.0, 1), "{case}: driven");
        }
    });
}

/// A put or a get that may not be dropped is refused its caller where a link had no room for it, in a
/// callback, once its wait is spent and in a session its program drives: it is lost once on the full
/// link where the other took it, and on none where no link did, as one to a set of nodes, which goes
/// to all of them or to none, never is. A get that may be dropped is lost on each full link. Turned
/// red by a refusal that counts nothing (`Session::lost_on`, `Session::count_unasked`), or by one that
/// counts what its caller keeps (`Session::keeps_refused`, `DispatchStage::SENDER_COUNTS`).
#[cfg(all(feature = "app-transport", feature = "link-facts"))]
#[test]
fn what_a_full_link_is_refused_in_a_callback_is_lost_on_that_link() {
    type Lost = fn(&IpEngine) -> bool;
    fn put_with(engine: &IpEngine, bytes: &[u8], options: PublishOptions<'_>) -> bool {
        engine
            .publish_on_wire_all(
                "demo/fill",
                &WireKey::literal(),
                bytes,
                &options
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block),
            )
            .is_err()
    }
    fn put(engine: &IpEngine) -> bool {
        put_with(engine, b"refused", PublishOptions::put())
    }
    // More than one frame carries.
    fn long(engine: &IpEngine) -> bool {
        put_with(engine, &[b'l'; 8_000], PublishOptions::put())
    }
    // Refused where no peer was asked, and else told by its callback.
    fn get(engine: &IpEngine) -> bool {
        let options = remote_get().with_congestion_control(CongestionControl::Block);
        let _ = Asks::Get.ask_by(engine, options, 0);
        true
    }
    fn droppable_get(engine: &IpEngine) -> bool {
        let options = remote_get().with_congestion_control(CongestionControl::Drop);
        let _ = Asks::Get.ask_by(engine, options, 0);
        true
    }
    #[cfg(all(feature = "publish-targets", feature = "threads", wz_promises))]
    fn set(engine: &IpEngine) -> bool {
        use wz_session_core::peer_target::TargetNodes;

        let id = |byte| super::put_targets::padded(config_zid(byte).expect("the config's id"));
        let nodes = [id(0xc1), id(0xc2)];
        let nodes = TargetNodes::new(&nodes).expect("a set of nodes");
        let options = PublishOptions::put().with_target_nodes(nodes);
        put_with(engine, b"refused", options)
    }
    let lost = |engine: &IpEngine| {
        wz_capi_port::SessionApi::session_link_counts(engine).messages_lost_this_life
    };
    // How many links lose each where one of the two is full, and where both are.
    let sends: &[(&str, Lost, [u64; 2])] = &[
        ("put", put, [1, 0]),
        ("long put", long, [1, 0]),
        // The links of a request that ends in its call count it themselves.
        ("get", get, [1, if cfg!(wz_request_waits) { 0 } else { 2 }]),
        ("droppable get", droppable_get, [1, 2]),
        #[cfg(all(feature = "publish-targets", feature = "threads", wz_promises))]
        ("set", set, [0, 0]),
    ];
    each_seed(|seed| {
        for &(what, send, loses) in sends {
            for (stalled, loses) in [&[0][..], &[0, 1]].into_iter().zip(loses) {
                let case = format!("seed {seed:#x}, {what}, full {stalled:?}");
                let world = World::new(seed, true);
                let inner = world.in_a_callback(&case, move |engine| {
                    let before = lost(engine);
                    (send(engine), lost(engine) - before)
                });
                world.stall(stalled);
                assert_eq!(world.called(&inner), (true, loses), "{case}: in a callback");
                let before = lost(&world.engine);
                assert!(send(&world.engine), "CONTROL: {case}: its wait was spent");
                assert_eq!(lost(&world.engine) - before, loses, "{case}: waited");

                world.engine.driven_by_program();
                let before = lost(&world.engine);
                assert!(
                    send(&world.engine),
                    "CONTROL: {case}: refused to its caller"
                );
                assert_eq!(lost(&world.engine) - before, loses, "{case}: driven");
            }
        }
    });
}

/// A put its session rewrites the key of, as one under a routing namespace, is lost on the links that
/// had no room for it as any other: once on each full one where another took it or it may be dropped,
/// and on none where its caller is refused it. The CONTROL is that put once the links have room.
/// Turned red by an owned Push its link counts itself (`SessionLinkActions::send_owned_put` asked at
/// another stage than `SessionLinkActions::send_put`).
#[cfg(all(
    feature = "link-facts",
    feature = "routing-namespace",
    feature = "push"
))]
#[test]
fn a_put_under_a_namespace_is_lost_where_any_other_is() {
    use wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr;

    let lost = |engine: &IpEngine| {
        wz_capi_port::SessionApi::session_link_counts(engine).messages_lost_this_life
    };
    each_seed(|seed| {
        for (congestion, loses) in [
            (CongestionControl::Block, [1, 0]),
            (CongestionControl::Drop, [1, 2]),
        ] {
            for (stalled, loses) in [&[0][..], &[0, 1]].into_iter().zip(loses) {
                let case = format!("seed {seed:#x}, {congestion:?}, full {stalled:?}");
                let world = World::stated(
                    seed,
                    WhatAmI::Peer,
                    |config| crate::engine::resolve_policy(config),
                    |stated| {
                        stated.asking(|asks| crate::OpenAsks {
                            namespace: Some(OwnedNonWildKeyExpr::new("myns").expect("a namespace")),
                            ..asks
                        })
                    },
                );
                let put = || {
                    let before = lost(&world.engine);
                    let answer = world.engine.publish_on_wire_all(
                        "demo/fill",
                        &WireKey::literal(),
                        &[b'n'; 512],
                        &PublishOptions::put()
                            .with_locality(Locality::Remote)
                            .with_congestion_control(congestion),
                    );
                    (answer, lost(&world.engine) - before)
                };
                world.stall(stalled);
                assert_eq!(put().1, loses, "{case}");
                for &n in stalled {
                    world.sim.give_room(world.peers[n].1);
                }
                world.sim.rest(&world.engine);
                assert_eq!(put(), (Ok(0), 0), "CONTROL: {case}: with room");
            }
        }
    });
}

/// A put that states an admission retry is lost once on each link that had no room on its last
/// pass, and in a session its program drives too, but for one that may not be dropped and no link
/// took, which its caller is refused. The CONTROL is the same put whose link has room again in the
/// pause. Turned red by an offer that counts nothing where the retry ends with it
/// (`Session::given_up_for`), by one that counts each, or by one that counts what its caller keeps.
#[cfg(all(feature = "link-facts", feature = "admission-retry"))]
#[test]
fn what_a_spent_retry_left_no_room_for_is_lost_on_that_link() {
    use wz_capi_port::FanoutError;
    use wz_session_core::admission_retry::AdmissionRetry;
    use wz_session_core::policy::PublisherAdmissionRetry;

    let lost = |engine: &IpEngine| {
        wz_capi_port::SessionApi::session_link_counts(engine).messages_lost_this_life
    };
    each_seed(|seed| {
        for congestion in [CongestionControl::Block, CongestionControl::Drop] {
            for stalled in [&[0][..], &[0, 1]] {
                let case = format!("seed {seed:#x}, {congestion:?}, full {stalled:?}");
                let world = World::between(seed, WhatAmI::Peer, WAIT_US, |config| {
                    let mut policy = crate::engine::resolve_policy(config);
                    policy
                        .select_publisher_admission_retry(PublisherAdmissionRetry::On)
                        .expect("the test build's domain holds every value");
                    policy
                });
                let put = || {
                    let before = lost(&world.engine);
                    let answer = world.engine.publish_on_wire_all(
                        "demo/fill",
                        &WireKey::literal(),
                        &[b'r'; 512],
                        &PublishOptions::put()
                            .with_locality(Locality::Remote)
                            .with_congestion_control(congestion)
                            .with_admission_retry(
                                AdmissionRetry::new(3, 1_000).expect("further passes"),
                            ),
                    );
                    (answer, lost(&world.engine) - before)
                };
                world.stall(stalled);
                let full = match (congestion, stalled.len()) {
                    (CongestionControl::Block, 2) => 0,
                    (_, full) => full as u64,
                };
                let spent = if stalled.len() == 2 {
                    Err(FanoutError::RetrySpent)
                } else {
                    Ok(0)
                };
                assert_eq!(put(), (spent, full), "{case}");
                #[cfg(feature = "app-transport")]
                {
                    world.engine.driven_by_program();
                    assert_eq!(put(), (spent, full), "{case}: driven");
                }
                let slow: Vec<SocketAddr> = stalled.iter().map(|&n| world.peers[n].1).collect();
                world
                    .sim
                    .beside_a_retry_pause(move || slow.into_iter().for_each(room_again));
                assert_eq!(put(), (Ok(0), 0), "CONTROL: {case}: room in the pause");
            }
        }
    });
}

/// A droppable put that states an admission retry and finds each link's place held by another send, its
/// wait none, is one drop of the session, as one that states none is, and one loss of each link, where it
/// is longer than what lies laid for a holder to send (`Session::lay_put`). Turned red by a retry that
/// counts the put dropped once for each link (`Session::walk_ends`).
#[cfg(all(
    feature = "admission-retry",
    feature = "link-facts",
    feature = "std",
    feature = "transport-stats",
    feature = "tx-lend-only",
    wz_face_places,
    wz_owes_answers,
    wz_peer_progress,
    wz_place_waits,
    wz_runtime_link_owes,
    not(wz_dial_alone),
    not(wz_one_link)
))]
#[test]
fn a_retried_put_dropped_behind_each_links_holder_is_one_drop_of_the_session() {
    use wz_session_core::admission_retry::AdmissionRetry;
    use wz_session_core::policy::PublisherAdmissionRetry;

    each_seed(|seed| {
        let world = World::between(seed, WhatAmI::Peer, 0, |config| {
            let mut policy = crate::engine::resolve_policy(config);
            policy
                .select_publisher_admission_retry(PublisherAdmissionRetry::On)
                .expect("the test build's domain holds every value");
            policy
        });
        let engine = &world.engine;
        let counts = || {
            let lost =
                wz_capi_port::SessionApi::session_link_counts(&**engine).messages_lost_this_life;
            (lost, engine.transport_stats().tx.n_dropped)
        };
        let ordinary = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(CongestionControl::Drop);
        let retried =
            (ordinary.clone()).with_admission_retry(AdmissionRetry::new(3, 1_000).expect("passes"));
        // Past the bytes of a place's ring (`wz_session_core::laid_puts::PUT_BYTES`).
        let value = vec![b'h'; 1 << 17];
        for (of, options) in [("ordinary", ordinary), ("retried", retried)] {
            let before = counts();
            let answer = engine.with_place_held(0, false, || {
                engine.with_place_held(1, false, || {
                    engine.publish_on_wire_all("demo/fill", &WireKey::literal(), &value, &options)
                })
            });
            let after = counts();
            assert_eq!(
                (after.0 - before.0, after.1 - before.1),
                (2, 1),
                "seed {seed:#x}, {of}, answered {answer:?}"
            );
        }
    });
}

/// A get made inside a reply callback, on the session's reader, which waits for no link's room
/// either, is told of the peer whose link is full as any other. Turned red as
/// [`a_get_of_a_driven_session_is_told_of_a_peer_whose_link_is_full`] is.
#[test]
fn a_get_made_in_a_callback_is_told_of_a_peer_whose_link_is_full() {
    each_seed(|seed| {
        for &asks in EACH {
            let case = format!("seed {seed:#x}, {asks:?}");
            let world = World::new(seed, true);
            let inner = world.in_a_callback(&case, move |engine| asks.ask(engine));
            // Filled by the one wait a link is spared for: a build that counts them
            // (`tx-expiry-run`) closes a link at a run of spent waits.
            world.stall(&[0]);
            let (issued, told) = world.called(&inner);
            assert_eq!(
                world.engine.faces_up(),
                2,
                "CONTROL: {case}: the full link stands"
            );
            assert_eq!(issued, Ok(1), "{case}: the peer with room alone");
            let expected = (1, vec![b"Link full".to_vec()]);
            assert_eq!(world.end(&told), expected, "{case}");
        }
    });
}

/// A get no link took is refused by its call, and its callback is told nothing beside: it ends
/// before the call returns. Turned red by a refused get handed the word of a full link as well.
#[test]
fn a_get_no_peer_was_asked_is_told_by_its_call_alone() {
    each_seed(|seed| {
        for asks in EACH {
            let case = format!("seed {seed:#x}, {asks:?}");
            let world = World::new(seed, true);
            world.stall(&[0, 1]);
            let (issued, told) = asks.ask(&world.engine);
            assert_eq!(issued, Err(Refusal::Unavailable), "{case}");
            let told = told.lock().unwrap();
            assert!(told.ended, "{case}");
            assert!(told.replies.is_empty(), "{case}: {:?}", told.replies);
        }
    });
}

/// The report of a get whose request waited names the full link by what ended the wait, and the
/// other peer's as one that took it: cut off by its link's end where the link was reset or the
/// session closed, and dropped where it stood without room to the end, whether or not the session
/// ends the link for that. Turned red by an entry left as the decision noted it where the session
/// closed (`ReportedLegs::left_waiting`), or by one read off a link its own spent wait ended
/// (`GetSend::send_to`).
#[cfg(all(feature = "link-report", not(wz_in_place)))]
#[test]
fn a_waiting_gets_report_names_the_full_link_by_what_ended_the_wait() {
    use wz_session_core::link_report::LinkOutcome;
    use wz_session_core::policy::TxExpiryKeepsSession;
    /// What ends the request's wait for the full link.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Wait {
        Reset,
        #[cfg(feature = "threads")]
        Closed,
        Spent(TxExpiryKeepsSession),
    }
    let ends = [
        (Wait::Reset, LinkOutcome::Aborted),
        #[cfg(feature = "threads")]
        (Wait::Closed, LinkOutcome::Aborted),
        (Wait::Spent(TxExpiryKeepsSession::On), LinkOutcome::Dropped),
        (Wait::Spent(TxExpiryKeepsSession::Off), LinkOutcome::Dropped),
    ];
    for (ends, full) in ends {
        each_seed(|seed| {
            let world = World::between(seed, WhatAmI::Peer, WAIT_US, |config| {
                let mut policy = crate::engine::resolve_policy(config);
                if let Wait::Spent(keeps) = ends {
                    policy
                        .select_tx_expiry_keeps_session(keeps)
                        .expect("the test build's domain holds every value");
                }
                policy
            });
            let slow = world.peers[0].1;
            world.sim.withhold_room(slow);
            let waited = Rc::new(Cell::new(false));
            let waits = Rc::clone(&waited);
            #[cfg(feature = "threads")]
            let session = EngineHold::downgrade(&world.engine);
            world.sim.beside_withheld_room(move || {
                waits.set(true);
                if ends == Wait::Reset {
                    leave_stream_beside(slow, Leaves::Reset);
                }
                #[cfg(feature = "threads")]
                {
                    let engine = session.upgrade().expect("the test holds the session");
                    match ends {
                        Wait::Reset => {
                            while engine.faces_up() > 1 {
                                let _ = wz_capi_port::SessionDrive::read(&*engine, false);
                            }
                        }
                        Wait::Closed => wz_capi_port::SessionDrive::close(&*engine),
                        Wait::Spent(_) => {}
                    }
                }
            });
            let noted = (0..FILLS).find_map(|_| {
                let report = crate::tests::Reported::with_room(3);
                let options = remote_get().with_link_report(&report);
                let _ = super::get::ask(&world.engine, KEY, &options, None);
                waited.get().then(|| report.entries())
            });
            let noted = noted.expect("CONTROL: a request waits for the full link");
            let of = |byte| {
                let of_it = noted.iter().find(|entry| entry.1 == config_zid(byte));
                of_it.map(|entry| entry.2)
            };
            assert_eq!(
                (of(0xc1), of(0xc2), noted.len()),
                (Some(full), Some(LinkOutcome::Sent), 2),
                "seed {seed:#x}, {ends:?}"
            );
        });
    }
}

/// The report of a get that may be dropped, whose request found one peer's link full to the end of
/// its wait, names that link as one that dropped it, whether or not the session's queue tells its
/// caller of a drop, and the other peer's as one that took it. The CONTROL is a queue that tells it.
/// Turned red by a request dropped untold that is noted as one its link took
/// (`GetSend::send_to`).
#[cfg(all(feature = "link-report", not(wz_in_place)))]
#[test]
fn a_dropped_gets_report_names_the_full_link_whether_or_not_its_drop_is_told() {
    use wz_session_core::link_report::LinkOutcome;
    use wz_session_core::session_init_params::HeldDrop;
    for held_drop in [HeldDrop::WaitThenTell, HeldDrop::WaitForRoom] {
        each_seed(|seed| {
            let world = World::queued(
                seed,
                WhatAmI::Peer,
                |config| crate::engine::resolve_policy(config),
                |queue| TxQueueConf { held_drop, ..queue },
            );
            world.sim.withhold_room(world.peers[0].1);
            let waited = Rc::new(Cell::new(false));
            let waits = Rc::clone(&waited);
            world.sim.beside_withheld_room(move || waits.set(true));
            let noted = (0..FILLS).find_map(|_| {
                let report = crate::tests::Reported::with_room(3);
                let options = remote_get()
                    .with_congestion_control(CongestionControl::Drop)
                    .with_link_report(&report);
                let _ = super::get::ask(&world.engine, KEY, &options, None);
                waited.get().then(|| report.entries())
            });
            let noted = noted.expect("CONTROL: a request waits for the full link");
            let of = |byte| {
                let of_it = noted.iter().find(|entry| entry.1 == config_zid(byte));
                of_it.map(|entry| entry.2)
            };
            assert_eq!(
                (of(0xc1), of(0xc2), noted.len()),
                (Some(LinkOutcome::Dropped), Some(LinkOutcome::Sent), 2),
                "seed {seed:#x}, {held_drop:?}"
            );
        });
    }
}

/// A get whose program closes the session from another thread while the request waits for a peer's
/// link is refused as closed, whether the other peer was asked before or both links are full: the
/// close tells the callback nothing, so a call answered `Ok` would leave the get's end untold. The
/// CONTROL is the same wait with the session left open, whose link has room again. Turned red by an
/// answer that counts the peers asked before the close.
#[cfg(all(feature = "threads", not(wz_in_place)))]
#[test]
fn a_get_whose_session_is_closed_in_its_wait_is_refused_as_closed() {
    each_seed(|seed| {
        for &asks in EACH {
            for (stalled, closes) in [(&[0][..], false), (&[0], true), (&[0, 1], true)] {
                let case = format!("seed {seed:#x}, {asks:?}, full {stalled:?}, closes {closes}");
                let world = World::new(seed, true);
                world.fill_unwaited(stalled);
                let slow = world.peers[0].1;
                let session = EngineHold::downgrade(&world.engine);
                let waited = Rc::new(Cell::new(false));
                let waits = Rc::clone(&waited);
                world.sim.beside_withheld_room(move || {
                    waits.set(true);
                    if closes {
                        let engine = session.upgrade().expect("the test holds the session");
                        wz_capi_port::SessionDrive::close(&*engine);
                    } else {
                        room_again(slow);
                    }
                });
                let (issued, told) = asks.ask(&world.engine);
                assert!(waited.get(), "CONTROL: {case}: it waits for the full link");
                if !closes {
                    assert_eq!(issued, Ok(2), "CONTROL: {case}");
                    continue;
                }
                assert_eq!(issued, Err(Refusal::Closed), "{case}");
                let told = told.lock().unwrap();
                assert!(told.ended, "{case}: its callback let go of");
                assert!(told.replies.is_empty(), "{case}: {:?}", told.replies);
            }
        }
    });
}

#[cfg(wz_asks_again)]
std::thread_local! {
    /// How each get [`of_a_column`] asked on this thread's world ended and with which legs, by its tag.
    static ENDED: std::cell::RefCell<Vec<(u64, wz_capi_port::GetOutcome, Vec<LegLeft>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The column of a new subscriber of `engine`'s, which its gets are asked for ([`of_a_column`]).
/// Taken before a scene fills a link: a declaration such a link has no room for ends the link in a
/// build that excludes a peer it could not tell (`declaration-refusal-excludes`).
#[cfg(wz_asks_again)]
pub(super) fn a_column(engine: &IpEngine) -> wz_capi_port::column::Column {
    use wz_capi_port::{ListenerAsk, SubscriberSink};

    let row = engine
        .declare_entity_on_wire(
            "demo/unasked/sub",
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(Locality::Any, SubscriberSink::shared(|_| {})),
        )
        .expect("the session declares the subscriber")
        .id;
    let (column, (life, _)) = (
        super::column::leaked_column(),
        super::column::counted_life(),
    );
    // SAFETY: the machine and the let-go are leaked.
    unsafe { engine.attach_column(row, column, life) }
        .expect("a subscriber of the session holds a column");
    column
}

/// Ask, tagged `tag` and over in `timeout_ms`, a get `column` owns, as a machine that asks again
/// does ([`GetsOwner::of_column`]).
#[cfg(wz_asks_again)]
pub(super) fn of_a_column(
    engine: &IpEngine,
    column: &wz_capi_port::column::Column,
    tag: u64,
    timeout_ms: u32,
) -> Result<usize, Refusal> {
    unsafe fn ends(
        _: *mut core::ffi::c_void,
        tag: u64,
        end: wz_capi_port::GetOutcome,
        mut left: LegsLeft<'_>,
    ) {
        let legs = core::iter::from_fn(|| left.call()).collect();
        ENDED.with(|ended| ended.borrow_mut().push((tag, end, legs)));
    }
    unsafe fn replies(_: *mut core::ffi::c_void, _: &ReplyRef<'_>) {}

    // SAFETY: neither function reads the owner, the column's place, which is leaked.
    let callback = unsafe { ReplyCallback::of_owner(replies, column.at().cast_mut(), tag, ends) };
    let options = remote_get();
    let mut query = options.ask();
    query.parts.timeout_ms = timeout_ms;
    query.owner = Some(GetsOwner::of_column(column.at(), timeout_ms));
    engine.issue_get(
        &GetOrder::plain(KEY, &WireKey::literal(), GetOf::Query(query)),
        None,
        callback,
    )
}

/// How the get tagged `tag` ended, if it did.
#[cfg(wz_asks_again)]
pub(super) fn ended(tag: u64) -> Option<wz_capi_port::GetOutcome> {
    ENDED.with(|ended| {
        let ended = ended.borrow();
        let mut of_it = ended.iter().filter(|(of, _, _)| *of == tag);
        let end = of_it.next().map(|(_, end, _)| *end);
        assert!(of_it.next().is_none(), "one end a get");
        end
    })
}

/// The legs the get tagged `tag` ended with, in the order it was told them.
#[cfg(wz_asks_again)]
pub(super) fn left(tag: u64) -> Vec<LegLeft> {
    ENDED.with(|ended| {
        let ended = ended.borrow();
        let of_it = ended.iter().find(|(of, _, _)| *of == tag);
        of_it.map_or_else(Vec::new, |(_, _, legs)| legs.clone())
    })
}

/// The node whose zid's first byte is `zid`, as a leg names it: in a build that asks a get of one node.
#[cfg(wz_asks_again)]
pub(super) fn named(zid: u8) -> Option<wz_session_core::session_zid::SessionZid> {
    config_zid(zid).filter(|_| cfg!(feature = "get-to-peer"))
}

/// A column's get stands while a peer's link has no room for its request, whether or not the other
/// peer answered it, and ends as one a peer was not asked by once a full link has room, with the leg of
/// each peer left out, by its identity, and of none that was asked; and no peer came by that. The
/// CONTROL is the same get of links with room, which ends answered with no leg left. Asked by the
/// program's own call and by a session its program drives. Turned red by a leg taken back with its
/// peer's name (`unasked::leave_unasked`), or as the first link has room
/// (`SessionTables::links_have_room`).
#[cfg(wz_asks_again)]
#[test]
fn a_columns_get_stands_until_a_peer_it_did_not_ask_has_room() {
    use wz_capi_port::{Comers, GetOutcome, NextNode};

    each_seed(|seed| {
        for driven in [false, true] {
            if driven && cfg!(not(feature = "app-transport")) {
                continue;
            }
            for stalled in [&[][..], &[0], &[0, 1]] {
                let case = format!("seed {seed:#x}, driven {driven}, full {stalled:?}");
                ENDED.with(|ended| ended.borrow_mut().clear());
                let world = World::new(seed, true);
                let column = a_column(&world.engine);
                world.stands_for(100);
                if !stalled.is_empty() {
                    world.stall(stalled);
                }
                #[cfg(feature = "app-transport")]
                if driven {
                    world.engine.driven_by_program();
                }
                let since = world.engine.nodes_came();
                // The peers asked, and one leg for those that were not.
                let legs = 2 - stalled.len() + usize::from(!stalled.is_empty());
                assert_eq!(
                    of_a_column(&world.engine, &column, 1, 600_000),
                    Ok(legs),
                    "{case}"
                );
                world.stands_for(1_000);
                assert_eq!(
                    world.engine.faces_up(),
                    2,
                    "CONTROL: {case}: the links stand"
                );
                if stalled.is_empty() {
                    assert_eq!(ended(1), Some(GetOutcome::Answered), "CONTROL: {case}");
                    assert_eq!(left(1), [], "CONTROL: {case}");
                    continue;
                }
                assert_eq!(ended(1), None, "{case}: it stands");
                for &n in stalled {
                    world.sim.give_room(world.peers[n].1);
                }
                world
                    .sim
                    .steps_with_time(&world.engine, 1, "the get to end", || ended(1).is_some());
                assert_eq!(ended(1), Some(GetOutcome::UNASKED), "{case}");
                let mut legs = left(1);
                let mut unasked: Vec<_> = stalled
                    .iter()
                    .map(|&n| LegLeft::Unasked(named([0xc1, 0xc2][n])))
                    .collect();
                let by_name = |leg: &LegLeft| format!("{leg:?}");
                legs.sort_by_key(by_name);
                unasked.sort_by_key(by_name);
                assert_eq!(legs, unasked, "{case}");
                let next = world.engine.node_after(since, Comers::Later);
                assert_eq!(next, NextNode::Awaited, "{case}: none came");
            }
        }
    });
}

/// A get a subscriber's column owns is asked of the clients that told of no queryable, which may tell of
/// one yet and answer it before they do, in a build that asks a get of the peers that may answer it
/// alone (`get-asks-answerers`) too. The CONTROL is the program's own get, which such a build asks of
/// none of them. Turned red by a client taken to have told all it declares
/// (`leave_out_the_silent`), whose history is then asked of the next node alone.
#[cfg(wz_asks_again)]
#[test]
fn a_columns_get_is_asked_of_clients_that_told_of_no_queryable() {
    use wz_capi_port::GetOutcome;

    each_seed(|seed| {
        ENDED.with(|ended| ended.borrow_mut().clear());
        let world = World::of(seed, WhatAmI::Client, true);
        let own = if cfg!(feature = "get-asks-answerers") {
            0
        } else {
            2
        };
        let (issued, _told) = Asks::Get.ask(&world.engine);
        assert_eq!(issued, Ok(own), "CONTROL: seed {seed:#x}");
        let column = a_column(&world.engine);
        assert_eq!(
            of_a_column(&world.engine, &column, 1, 600_000),
            Ok(2),
            "seed {seed:#x}"
        );
        world.stands_for(1_000);
        assert_eq!(ended(1), Some(GetOutcome::Answered), "seed {seed:#x}");
    });
}

/// A column's get whose peer's full link is lost ends as one that link was lost to, that peer none the
/// session reaches any more; and one whose link has no room to the end of its time ends out of time, that
/// peer the one leg left of it. Turned red by a loss that leaves the leg the get stands on
/// (`SessionTables::lose_face_legs`), which ends it by its time alone, by a leg with no deadline, or by a
/// peer never asked that nothing says of (`GetRow::short`).
#[cfg(wz_asks_again)]
#[test]
fn a_columns_get_ends_with_the_full_link_or_with_its_time() {
    use wz_capi_port::{GetOutcome, ShortOf};

    each_seed(|seed| {
        for lost in [true, false] {
            let case = format!("seed {seed:#x}, lost {lost}");
            ENDED.with(|ended| ended.borrow_mut().clear());
            let world = World::new(seed, true);
            let column = a_column(&world.engine);
            world.stands_for(100);
            world.stall(&[0]);
            assert_eq!(
                of_a_column(&world.engine, &column, 1, 1_000),
                Ok(2),
                "{case}"
            );
            world.stands_for(100);
            assert_eq!(
                world.engine.faces_up(),
                2,
                "CONTROL: {case}: the links stand"
            );
            assert_eq!(ended(1), None, "CONTROL: {case}: it stands");
            if lost {
                leave_stream_beside(world.peers[0].1, Leaves::Reset);
                world
                    .sim
                    .steps_until(&world.engine, 0, "the get to end", || ended(1).is_some());
                assert_eq!(ended(1), Some(GetOutcome::CUT), "{case}");
                assert_eq!(left(1), [], "{case}");
            } else {
                world
                    .sim
                    .steps_with_time(&world.engine, 10, "the get to end", || ended(1).is_some());
                let short = ShortOf::TIMED_OUT.with(ShortOf::UNASKED);
                assert_eq!(ended(1), Some(GetOutcome::Short(short)), "{case}");
                assert_eq!(left(1), [LegLeft::Full(named(0xc1))], "{case}");
            }
        }
    });
}

/// A column's get that ends by its time is told each peer it was asked of that sent no Final, by its
/// identity, and none that did, one beside or not. The CONTROL is the get both answer. Turned red by a leg
/// that goes with the get's row (`TakenGet::asked`), or by one taken for a link with no room
/// (`Session::tell_legs`).
#[cfg(wz_asks_again)]
#[test]
fn a_columns_get_is_told_each_peer_silent_to_its_time() {
    use wz_capi_port::GetOutcome;

    each_seed(|seed| {
        for silent in [&[][..], &[0], &[1], &[0, 1]] {
            let case = format!("seed {seed:#x}, silent {silent:?}");
            ENDED.with(|ended| ended.borrow_mut().clear());
            let world = World::new(seed, true);
            let column = a_column(&world.engine);
            for &n in silent {
                world.peers[n].0.send(Command::Silence);
            }
            world.stands_for(100);
            let asked = of_a_column(&world.engine, &column, 1, 1_000);
            assert_eq!(asked, Ok(2), "CONTROL: {case}");
            world
                .sim
                .steps_with_time(&world.engine, 10, "the get to end", || ended(1).is_some());
            let end = if silent.is_empty() {
                GetOutcome::Answered
            } else {
                GetOutcome::TIMED_OUT
            };
            assert_eq!(ended(1), Some(end), "{case}");
            let mut legs = left(1);
            legs.sort_by_key(|leg| format!("{leg:?}"));
            let left: Vec<_> = silent
                .iter()
                .map(|&n| LegLeft::Silent(named([0xc1, 0xc2][n])))
                .collect();
            assert_eq!(legs, left, "{case}");
        }
    });
}

/// A column's get left out of two full links stands on for the one that is left as the other is lost, and
/// one left out of that one alone hears of no loss: each ends once the link has room, the first told of
/// both. Turned red by a loss that ends every get that waits for a link's room
/// (`EngineState::lose_face_link`), or by a get that keeps the first thing it was cut for alone
/// (`GetRow::cut`).
#[cfg(wz_asks_again)]
#[test]
fn a_columns_get_hears_of_the_loss_of_a_link_it_was_left_out_of() {
    use wz_capi_port::{GetOutcome, ShortOf};

    each_seed(|seed| {
        let case = format!("seed {seed:#x}");
        ENDED.with(|ended| ended.borrow_mut().clear());
        let world = World::new(seed, true);
        let column = a_column(&world.engine);
        world.stall(&[1]);
        assert_eq!(
            of_a_column(&world.engine, &column, 2, 600_000),
            Ok(2),
            "{case}"
        );
        world.stall(&[0, 1]);
        assert_eq!(
            of_a_column(&world.engine, &column, 1, 600_000),
            Ok(1),
            "{case}"
        );
        world.stands_for(100);
        leave_stream_beside(world.peers[0].1, Leaves::Reset);
        world
            .sim
            .steps_with_time(&world.engine, 10, "the link to go", || {
                world.engine.faces_up() == 1
            });
        world.stands_for(100);
        assert_eq!((ended(1), ended(2)), (None, None), "{case}: they stand");
        world.sim.give_room(world.peers[1].1);
        world
            .sim
            .steps_with_time(&world.engine, 1, "the gets to end", || {
                ended(1).is_some() && ended(2).is_some()
            });
        let both = ShortOf::UNASKED.with(ShortOf::CUT);
        let ends = (GetOutcome::Short(both), GetOutcome::UNASKED);
        assert_eq!((ended(1), ended(2)), (Some(ends.0), Some(ends.1)), "{case}");
    });
}

/// A get one of whose peers' links ends as the request is sent, the end not read yet, is told that
/// the link was lost and not that it was full, once, behind the other's answer; one whose link
/// ended behind a full one was cut by the full one first, and is told that. Turned red by an ended
/// link read as a refusal, or by the later of two cuts told.
#[test]
fn a_get_whose_link_ends_under_its_request_is_told_of_the_first_cut_alone() {
    each_seed(|seed| {
        for &asks in EACH {
            for leaves in [Leaves::End, Leaves::Reset] {
                let case = format!("seed {seed:#x}, {asks:?}, {leaves:?}");
                let world = World::new(seed, true);
                leave_stream_beside(world.peers[0].1, leaves);
                let (issued, told) = asks.ask(&world.engine);
                assert!(matches!(issued, Ok(1 | 2)), "{case}: {issued:?}");
                assert_eq!(world.end(&told), (1, vec![b"Link lost".to_vec()]), "{case}");

                let world = World::new(seed, true);
                world.peers[1].0.send(Command::Silence);
                #[cfg(all(feature = "liveliness", feature = "liveliness-get"))]
                world.peers[1].0.send(Command::MuteInterests);
                world.sim.rest(&world.engine);
                world.stall(&[0]);
                let (issued, told) = asks.ask(&world.engine);
                assert_eq!(issued, Ok(1), "CONTROL: {case}: one full");
                leave_stream_beside(world.peers[1].1, leaves);
                assert_eq!(
                    world.end(&told),
                    (0, vec![b"Link full".to_vec()]),
                    "{case}: lost behind the full one"
                );
            }
        }
    });
}
