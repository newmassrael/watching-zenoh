// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A reply its link has no room for, and the session no place to hold: it waits where it is made for the
//! room (`Session::reply_lacks_room`), as long as the link's peer goes on taking what it was sent, and is
//! refused once that stood still for a whole wait. One made in the callback of its query, on the thread
//! that reads the session's links, reads them on meanwhile and hands over nothing of what it reads.

use std::sync::{Arc, Mutex};

use wz_runtime_coop::ClockSource;
use wz_session_core::query_sink::ReplyError;
use wz_session_core::session_init_params::TxQueueConf;

use super::queryable::{declare, heard_of, reply_own};
use super::sim::{
    beside_the_next_withheld_room, each_seed, room_again, room_for_one_write, IpEngine, Sim,
    StandIn, STAND_IN_AT,
};
use super::{config_zid, CatchAll, Command, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

/// The sessions' wait for room.
const WAIT_US: u64 = 50_000;
/// The bytes of a reply past what the session holds of them, and of several batches.
const LONG: usize = 3_500;
/// The replies a callback makes: more than the session holds, and more than the link's batches.
const REPLIES: u8 = 12;
/// The query asked.
const RID: u32 = 21;

/// What each reply of a callback came to, and when, in the order they were made.
type Told = Arc<Mutex<Vec<(Result<(), ReplyError>, u64)>>>;

/// [`answering_with`] of [`REPLIES`] replies.
fn answering(sim: &Sim, dial: &[std::net::SocketAddr]) -> (EngineHold<IpEngine>, Told) {
    answering_with(REPLIES, sim, dial)
}

/// [`answering_to`] of the routers at `dial`, over TCP.
fn answering_with(
    replies: u8,
    sim: &Sim,
    dial: &[std::net::SocketAddr],
) -> (EngineHold<IpEngine>, Told) {
    let endpoints: Vec<_> = dial.iter().map(|at| format!("tcp/{at}")).collect();
    answering_to(replies, sim, &endpoints)
}

/// A session linked to the routers at `dial`, whose queryable answers each query with `replies`
/// replies of [`LONG`] bytes, each of its own number, inside its callback.
fn answering_to(replies: u8, sim: &Sim, dial: &[String]) -> (EngineHold<IpEngine>, Told) {
    answering_under(replies, sim, dial, |_| ())
}

/// [`answering_to`] of a session whose policies `select` changed.
fn answering_under(
    replies: u8,
    sim: &Sim,
    dial: &[String],
    select: impl FnOnce(&mut wz_session_core::policy::SessionPolicy),
) -> (EngineHold<IpEngine>, Told) {
    let several = dial.len() > 1;
    let config = {
        sim.config()
            .with(|config| CoopConfig {
                zid: config_zid(0xe1),
                whatami: if several {
                    wz_session_core::WhatAmI::Peer
                } else {
                    config.whatami
                },
                #[cfg(feature = "listen")]
                dial_set: if several {
                    crate::DialSet::Every
                } else {
                    config.dial_set
                },
                tx_queue: TxQueueConf {
                    wait_before_close_us: WAIT_US,
                    expiry_keeps_session: true,
                    ..config.tx_queue
                },
                ..config
            })
            .dial(dial.iter().cloned())
    };
    let mut policy = crate::engine::resolve_policy(&config);
    select(&mut policy);
    let engine = sim
        .open_ip_keyed(
            super::sim::SESSION_HOST,
            config,
            policy,
            crate::OpenKeyIds::none(),
        )
        .expect("the session opens");
    sim.steps_until(&engine, 0, "each link to be up", || {
        engine.faces_up() == dial.len()
    });
    let told = Told::default();
    let (into, clock) = (told.clone(), sim.clock());
    declare(&engine, "demo/long/**", move |engine, query, row| {
        for number in 0..replies {
            let came = reply_own(engine, query, row, &[number; LONG]);
            into.lock().unwrap().push((came, clock.now_us()));
        }
    });
    (engine, told)
}

/// Have the router ask, its link taking nothing, and step the session until its callback returned: the
/// clock as the callback began.
fn asked(sim: &Sim, engine: &EngineHold<IpEngine>, router: &StandIn, told: &Told) -> u64 {
    sim.steps_until(engine, 0, "the router to see the queryable", || {
        router.seen(|s| s.declares) >= 1
    });
    sim.rest(engine);
    sim.withhold_room(STAND_IN_AT);
    let began = sim.clock().now_us();
    router.send(Command::Query(RID, "demo/long/a"));
    sim.steps_until(engine, 0, "the callback to return", || {
        told.lock().unwrap().len() >= usize::from(REPLIES)
    });
    began
}

/// The messages the session counts lost by its links.
#[cfg(feature = "session-counts")]
fn lost(engine: &EngineHold<IpEngine>) -> u64 {
    wz_capi_port::SessionApi::session_counts(&**engine)
        .expect("an open session reads its counts")
        .messages_lost
}

/// The payloads the router was told for the query, in the order they came.
fn heard(router: &StandIn) -> Vec<Vec<u8>> {
    router.seen(|s| {
        let mine = s.replies.iter().filter(|(id, _)| *id == RID);
        mine.map(|(_, payload)| payload.clone()).collect()
    })
}

/// Give the router's link room for one write in each wait for its room.
fn takes_a_write_a_wait() {
    room_for_one_write(STAND_IN_AT);
    beside_the_next_withheld_room(takes_a_write_a_wait);
}

/// Replies a callback makes one after another on a link that has no room for them wait for it, whether
/// the link takes all it is given from the first wait on or one write in each: every one is told sent,
/// and the router hears each once, whole and in its order, the Final after them. The CONTROL is that a
/// wait was made. Turned red by a reply refused where the session has no place to hold it
/// (`Session::reply_lacks_room`), by one begun again from its first fragment on each pass, or by one
/// its link took counted lost all the same (`SendWait::says_no_leg`).
#[test]
fn replies_made_in_a_callback_wait_for_their_links_room() {
    let gives: [fn(); 2] = [|| room_again(STAND_IN_AT), takes_a_write_a_wait];
    for beside in gives {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let (engine, told) = answering(&sim, &[STAND_IN_AT]);
            let waited = std::rc::Rc::new(std::cell::Cell::new(false));
            let waits = waited.clone();
            sim.beside_withheld_room(move || {
                waits.set(true);
                beside();
            });
            asked(&sim, &engine, &router, &told);
            assert!(waited.get(), "CONTROL: a wait was made");
            sim.give_room(STAND_IN_AT);
            sim.rest(&engine);
            let told: Vec<_> = told.lock().unwrap().iter().map(|(came, _)| *came).collect();
            assert_eq!(told, [Ok(()); REPLIES as usize], "seed {seed:#x}");
            assert_eq!(engine.replies_unheld(), 0, "none was refused");
            #[cfg(feature = "session-counts")]
            assert_eq!(lost(&engine), 0, "a link took each, seed {seed:#x}");
            assert_eq!(heard_of(&router, RID), (usize::from(REPLIES), 0, 1));
            let sent = (0..REPLIES).map(|number| vec![number; LONG]);
            assert!(heard(&router).into_iter().eq(sent), "seed {seed:#x}");
        });
    }
}

/// A callback answering a peer that takes nothing is held up for one wait, not for one a reply: the
/// reply that waited is refused with its wait spent, and each after it at once, until the link takes
/// something again. The session stays, and the query ends with an Err before its Final. Turned red by a
/// wait that has no end, or by one made for each reply (`Session::peer_rests`).
#[test]
fn a_callback_waits_once_for_a_peer_that_takes_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let (engine, told) = answering(&sim, &[STAND_IN_AT]);
        let began = asked(&sim, &engine, &router, &told);
        let told = told.lock().unwrap().clone();
        let refused: Vec<_> = told.iter().filter(|(came, _)| came.is_err()).collect();
        let (first, last) = (refused[0], refused[refused.len() - 1]);
        assert_eq!(first.0, Err(ReplyError::NoRoom));
        assert!(refused.len() > 1, "CONTROL: more than one was refused");
        let waited = first.1 - began;
        assert!((WAIT_US..=2 * WAIT_US).contains(&waited), "{waited} us");
        assert_eq!(first.1, last.1, "the rest wait for nothing, seed {seed:#x}");
        assert_eq!(engine.faces_up(), 1, "the link stays up");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        let (went, errs, finals) = heard_of(&router, RID);
        assert_eq!((went, errs, finals), (told.len() - refused.len(), 1, 1));
        #[cfg(feature = "session-counts")]
        assert_eq!(lost(&engine), refused.len() as u64, "each, seed {seed:#x}");
    });
}

/// A session whose policy says so holds no callback up for a slow peer: the reply its link has no room
/// for is refused at once, and each after it, no wait for room made and no time spent, and the query ends
/// with an Err before its Final once the link has room. The CONTROL is that the session's policy is on
/// where nothing states it, whose wait the tests beside this one hold. Turned red by a wait made whatever
/// the policy says (`Session::reply_waits`).
#[test]
fn a_session_told_so_refuses_a_callbacks_reply_at_once() {
    use wz_session_core::policy::{CallbackReplyWaits, SessionPolicy};
    assert!(SessionPolicy::defaults().callback_reply_waits(), "CONTROL");
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let dial = [format!("tcp/{STAND_IN_AT}")];
        let (engine, told) = answering_under(REPLIES, &sim, &dial, |policy| {
            policy
                .select_callback_reply_waits(CallbackReplyWaits::Off)
                .expect("the build's domain holds it");
        });
        let waited = std::rc::Rc::new(std::cell::Cell::new(false));
        let waits = waited.clone();
        sim.beside_withheld_room(move || waits.set(true));
        let began = asked(&sim, &engine, &router, &told);
        assert!(!waited.get(), "no wait was made, seed {seed:#x}");
        let told = told.lock().unwrap().clone();
        let refused = told.iter().filter(|(came, _)| came.is_err()).count();
        assert!(refused > 0, "seed {seed:#x}");
        assert!(told.iter().all(|(_, at_us)| *at_us == began), "{told:?}");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        let answered = (told.len() - refused, 1, 1);
        assert_eq!(heard_of(&router, RID), answered, "seed {seed:#x}");
    });
}

/// A cache that answers a query with [`Self::VALUES`] values, oldest first, and goes on by itself from the
/// one its link had no room for, in the runs of a node that waits for the room.
#[cfg(feature = "replay-cache")]
struct Cache {
    session: std::sync::OnceLock<crate::engine::EngineHandle<IpEngine>>,
    node: std::sync::atomic::AtomicPtr<wz_capi_port::AfterAnswer>,
    /// The query it owes the values from `next` on.
    row: Mutex<Option<wz_capi_port::QueryRow>>,
    next: std::sync::atomic::AtomicUsize,
    /// How often its link had no room.
    stops: std::sync::atomic::AtomicUsize,
}

#[cfg(feature = "replay-cache")]
impl Cache {
    const KEY: &'static str = "demo/cache/a";
    const VALUES: usize = 600;

    fn new() -> Arc<Self> {
        Arc::new(Self {
            session: std::sync::OnceLock::new(),
            node: std::sync::atomic::AtomicPtr::new(core::ptr::null_mut()),
            row: Mutex::new(None),
            next: std::sync::atomic::AtomicUsize::new(0),
            stops: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    /// The value `number`, of more bytes than a batch of the link takes.
    fn value(number: usize) -> Vec<u8> {
        (number as u64).to_le_bytes().repeat(200)
    }

    /// Answer the query `row` names as far as its link has room: whether the last value went.
    fn sends(&self, engine: &IpEngine, row: wz_capi_port::QueryRow) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        use wz_session_core::query_sink::{AnswerParts, ReplyFrom};
        for number in self.next.load(Relaxed)..Self::VALUES {
            let value = Self::value(number);
            let parts = AnswerParts::keyed(Self::KEY, &value);
            let from = ReplyFrom {
                goes_on: true,
                ..ReplyFrom::default()
            };
            if let Err(refused) = engine.reply_query(row, Self::KEY, &(&parts).into(), from) {
                assert_eq!(refused, ReplyError::NoRoom);
                self.stops.fetch_add(1, Relaxed);
                return false;
            }
            self.next.store(number + 1, Relaxed);
        }
        true
    }

    /// Have the node run once the link of the kept query `row` names has room.
    fn waits(&self, engine: &IpEngine, row: wz_capi_port::QueryRow) {
        let node = self.node.load(std::sync::atomic::Ordering::Relaxed);
        let node = core::ptr::NonNull::new(node).expect("the test's node");
        *self.row.lock().unwrap() = Some(row);
        // SAFETY: the test's node, which outlives its session.
        let kept = unsafe { wz_capi_port::SessionApi::after_answer(engine, row, node) };
        assert_eq!(kept, Ok(()));
    }

    unsafe extern "C" fn run(context: *mut core::ffi::c_void) {
        use wz_capi_port::SessionApi;
        // SAFETY: the cache of a test, which outlives its session, as its node does.
        let this = unsafe { &*context.cast::<Self>() };
        let engine = this.session.get().and_then(|session| session.upgrade());
        let row = this.row.lock().unwrap().take();
        let (Some(engine), Some(row)) = (engine, row) else {
            return;
        };
        let engine: &IpEngine = &engine;
        let mut over = false;
        SessionApi::answer_kept(engine, row, &mut || over = this.sends(engine, row));
        if over {
            SessionApi::release_query(engine, row);
        } else {
            this.waits(engine, row);
        }
    }
}

/// A cache that answers with far more values than its link takes, and goes on by itself from each its link
/// had no room for, is held up in no reply: its callback returns with the link full, no run of it waits
/// either, and the slow asker is told every value once and in order, the Final after them and no Err. The
/// CONTROLS are that the callback was stopped before its last value and that its runs were stopped too.
/// Turned red by a wait made for such a reply (`Session::reply_waits`), which its maker would make with its
/// memory's lock held, or by a value passed over for want of room.
#[cfg(feature = "replay-cache")]
#[test]
fn a_cache_that_goes_on_by_itself_waits_in_none_of_its_replies() {
    use std::sync::atomic::Ordering::Relaxed;
    each_seed(|seed| {
        let cache = Cache::new();
        let context = Arc::as_ptr(&cache).cast_mut().cast();
        let mut node =
            wz_capi_port::AfterAnswer::awaiting(Cache::run, context, wz_capi_port::Awaited::Room);
        cache.node.store(&raw mut node, Relaxed);
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let (engine, _) = answering_with(0, &sim, &[STAND_IN_AT]);
        let handed = cache.session.set(EngineHold::downgrade(&engine));
        assert!(handed.is_ok(), "the cache is of one session");
        let answers = cache.clone();
        declare(&engine, "demo/cache/**", move |engine, _query, row| {
            assert!(!answers.sends(engine, row), "CONTROL: its link filled");
            let kept = wz_capi_port::SessionApi::keep_query(&**engine, row);
            let row = kept.expect("room to keep the query");
            answers.waits(engine, row.expect("a query of a link"));
        });
        sim.steps_until(&engine, 0, "the router to see both queryables", || {
            router.seen(|s| s.declares) >= 2
        });
        sim.rest(&engine);
        let waited = std::rc::Rc::new(std::cell::Cell::new(false));
        let waits = waited.clone();
        sim.beside_withheld_room(move || waits.set(true));
        sim.withhold_room(STAND_IN_AT);
        let began = sim.clock().now_us();
        router.send(Command::Query(RID, Cache::KEY));
        sim.steps_until(&engine, 0, "the callback to return", || {
            cache.row.lock().unwrap().is_some()
        });
        assert_eq!(cache.stops.load(Relaxed), 1, "seed {seed:#x}");
        sim.steps_until(&engine, 0, "the whole answer", || {
            room_for_one_write(STAND_IN_AT);
            heard_of(&router, RID).2 == 1
        });
        assert!(!waited.get(), "no wait was made, seed {seed:#x}");
        assert_eq!(sim.clock().now_us(), began, "nor any time spent");
        assert!(cache.stops.load(Relaxed) > 1, "CONTROL: its runs stopped");
        assert_eq!(heard_of(&router, RID), (Cache::VALUES, 0, 1));
        let values = (0..Cache::VALUES).map(Cache::value);
        assert!(heard(&router).into_iter().eq(values), "seed {seed:#x}");
        #[cfg(feature = "session-counts")]
        assert_eq!(lost(&engine), 0, "a link took each, seed {seed:#x}");
    });
}

/// Where the session has another link and no thread but the one in the callback to read it, a reply
/// waits all the same and reads that link meanwhile: every reply is told sent, and what the other peer
/// asked during the wait is answered once the callback returned, never inside it. The CONTROLS are that
/// the other link is up and that a wait was made. Turned red by a reply refused at once beside another
/// link (`Session::leaves_reads`), or by a query of the other link's handed over inside the callback.
#[cfg(all(feature = "listen", wz_runtime_link_owes))]
#[test]
fn a_reply_waits_beside_another_link_and_reads_it() {
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let other = std::rc::Rc::new(sim.tcp_stand_in(beside, 0xc9, CatchAll::None));
        let (engine, told) = answering(&sim, &[STAND_IN_AT, beside]);
        assert_eq!(engine.faces_up(), 2, "CONTROL");
        let asks = other.clone();
        let made = std::rc::Rc::new(std::cell::Cell::new(None));
        let (waits, by_then) = (made.clone(), told.clone());
        sim.beside_withheld_room(move || {
            asks.send(Command::Query(RID, "demo/long/b"));
            asks.turn_alone();
            beside_the_next_withheld_room(move || {
                waits.set(Some(by_then.lock().unwrap().len()));
                room_again(STAND_IN_AT);
            });
        });
        asked(&sim, &engine, &router, &told);
        let inside = made.get().expect("CONTROL: a wait was made");
        assert!(inside < usize::from(REPLIES), "{inside}, seed {seed:#x}");
        sim.give_room(STAND_IN_AT);
        sim.steps_until(&engine, 0, "the other's answer", || {
            heard_of(&other, RID).2 == 1 && heard_of(&router, RID).2 == 1
        });
        let came: Vec<_> = told.lock().unwrap().iter().map(|(came, _)| *came).collect();
        assert_eq!(came, [Ok(()); 2 * REPLIES as usize], "seed {seed:#x}");
        for peer in [&router, &*other] {
            assert_eq!(heard_of(peer, RID), (usize::from(REPLIES), 0, 1));
        }
        assert_eq!(engine.faces_up(), 2, "both links stay");
    });
}

/// The bytes of input the session keeps beside the links' own buffers.
#[cfg(all(feature = "listen", wz_reads_on))]
const KEPT: usize = wz_session_core::caps::PICO_UNICAST_BATCH_BYTES;

/// The values the other peer puts while a reply waits, each of its own number: four dozen of them are more
/// than a link's buffer holds, and no more than it and what is kept beside it do.
#[cfg(all(feature = "listen", wz_reads_on))]
const VALUE: usize = KEPT / 64;

/// The `number`th of the values [`VALUE`] bytes long.
#[cfg(all(feature = "listen", wz_reads_on))]
fn value(number: usize) -> &'static [u8] {
    static VALUES: std::sync::OnceLock<Vec<[u8; VALUE]>> = std::sync::OnceLock::new();
    let values = VALUES.get_or_init(|| {
        let made = |number: u16| {
            let mut value = [0; VALUE];
            value[..2].copy_from_slice(&number.to_le_bytes());
            value
        };
        (0..1_024).map(made).collect()
    });
    &values[number]
}

/// The numbers of the values the session's subscriber on `demo/beside/**` heard, in order, and the
/// subscriber's row.
#[cfg(all(feature = "listen", wz_reads_on))]
fn values_heard(
    engine: &EngineHold<IpEngine>,
) -> (Arc<Mutex<Vec<usize>>>, wz_capi_port::EntityRow) {
    use wz_capi_port::{ListenerAsk, SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    let heard = Arc::<Mutex<Vec<usize>>>::default();
    let into = heard.clone();
    let hears = SubscriberSink::shared(move |sample: &wz_session_core::sink::SampleRef<'_>| {
        let value = sample.payload.to_vec();
        assert_eq!(value.len(), VALUE);
        let number = u16::from_le_bytes([value[0], value[1]]);
        into.lock().unwrap().push(usize::from(number));
    });
    let declared = engine
        .declare_entity_on_wire(
            "demo/beside/**",
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(Locality::Any, hears),
        )
        .expect("the session declares the subscriber");
    (heard, declared.id)
}

/// What the other peer puts while a reply waits, more than its link's buffer holds, is read off its
/// link all the same, over a stream and as datagrams, until the session has no room for more: none of it
/// is handed over inside the callback, and all of it once the callback returned, in the order it was put.
/// Where the peer closes its session behind what it put, the link ends once all of that was heard. The
/// CONTROLS are the wait, and that the peer put as much as the session had room for. Turned red by a link
/// that is left to its stack once its own buffer is full (`parked::KeptRequests::keep_input`), by one
/// whose stack is read before what was kept of it, or by one that ends with values yet to hand over.
#[cfg(all(feature = "listen", wz_reads_on))]
#[test]
fn what_another_link_brings_beside_a_waiting_reply_is_kept_in_order() {
    /// The values put before each look of the wait.
    const EACH: usize = 16;
    /// The values the peer puts before its Close: past a link's buffer, within what is kept beside it.
    const CLOSES_AT: usize = 40;
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    /// The other peer of a run, and how it goes on.
    #[derive(Clone)]
    struct Puts {
        by: std::rc::Rc<StandIn>,
        at: std::net::SocketAddr,
        closes: bool,
        made: std::rc::Rc<std::cell::Cell<usize>>,
        heard: Arc<Mutex<Vec<usize>>>,
    }
    fn put_more(puts: Puts) {
        assert!(puts.heard.lock().unwrap().is_empty(), "inside the callback");
        let made = puts.made.get();
        let closes = puts.closes && made >= CLOSES_AT;
        if closes {
            puts.by.send(Command::Close);
        }
        if closes || super::sim::unread_from(puts.at) > 0 {
            puts.by.turn_alone();
            beside_the_next_withheld_room(|| room_again(STAND_IN_AT));
            return;
        }
        for number in made..made + EACH {
            puts.by.push("demo/beside/a", value(number));
            puts.by.turn_alone();
        }
        puts.made.set(made + EACH);
        beside_the_next_withheld_room(move || put_more(puts));
    }
    for (stream, closes) in [(true, false), (true, true), (false, false)] {
        each_seed(|seed| {
            let of = format!("a stream {stream}, closes {closes}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let other = match stream {
                true => sim.tcp_stand_in(beside, 0xc9, CatchAll::None),
                false => sim.stand_in_as(beside, 0xc9, CatchAll::None),
            };
            let scheme = if stream { "tcp" } else { "udp" };
            let dial = [format!("tcp/{STAND_IN_AT}"), format!("{scheme}/{beside}")];
            let (engine, told) = answering_to(REPLIES, &sim, &dial);
            let puts = Puts {
                by: std::rc::Rc::new(other),
                at: beside,
                closes,
                made: std::rc::Rc::default(),
                heard: values_heard(&engine).0,
            };
            let of_puts = puts.clone();
            sim.beside_withheld_room(move || put_more(of_puts));
            asked(&sim, &engine, &router, &told);
            let made = puts.made.get();
            assert!(made > EACH, "CONTROL: {made} values, {of}");
            let came: Vec<_> = told.lock().unwrap().iter().map(|(came, _)| *came).collect();
            assert_eq!(came, [Ok(()); REPLIES as usize], "{of}");
            sim.give_room(STAND_IN_AT);
            sim.steps_until(&engine, 0, "every value to be heard", || {
                puts.heard.lock().unwrap().len() >= made && heard_of(&router, RID).2 == 1
            });
            let heard = puts.heard.lock().unwrap().clone();
            assert!(heard.into_iter().eq(0..made), "{of}");
            sim.rest(&engine);
            let up = if closes { 1 } else { 2 };
            assert_eq!(engine.faces_up(), up, "{of}");
        });
    }
}

/// A wait for a reply's room ends within a look at what another link brings, that link's own buffer full
/// already and the session's store taking the rest: neither the room it waits for nor the end of its
/// bound comes before. The CONTROL is that the buffer was full. Turned red by a wait that listens to a
/// link for as long as its buffer has room alone (`LinkSupervisor::owing_waits`).
#[cfg(all(feature = "listen", wz_reads_on))]
#[test]
fn a_waiting_reply_wakes_for_a_link_whose_buffer_is_full() {
    /// The values that fill the link's buffer and go on into the store.
    const FILLS: usize = 32;
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let other = std::rc::Rc::new(sim.tcp_stand_in(beside, 0xc9, CatchAll::None));
        let (engine, told) = answering(&sim, &[STAND_IN_AT, beside]);
        let (heard, _row) = values_heard(&engine);
        let looked = std::rc::Rc::new(std::cell::Cell::new(None));
        let (puts, looks, clock) = (other.clone(), looked.clone(), sim.clock());
        sim.beside_withheld_room(move || {
            for number in 0..FILLS {
                puts.push("demo/beside/a", value(number));
                puts.turn_alone();
            }
            beside_the_next_withheld_room(move || {
                assert_eq!(super::sim::unread_from(beside), 0, "CONTROL: all read");
                let from_us = clock.now_us();
                puts.push("demo/beside/a", value(FILLS));
                puts.turn_alone();
                beside_the_next_withheld_room(move || {
                    let left = super::sim::unread_from(beside);
                    looks.set(Some((clock.now_us() - from_us, left)));
                    room_again(STAND_IN_AT);
                });
            });
        });
        asked(&sim, &engine, &router, &told);
        let (took_us, left) = looked.get().expect("CONTROL: three waits were made");
        assert!(took_us <= 1_000, "{took_us} us, seed {seed:#x}");
        assert_eq!(left, 0, "seed {seed:#x}");
        sim.give_room(STAND_IN_AT);
        sim.steps_until(&engine, 0, "every value to be heard", || {
            heard.lock().unwrap().len() > FILLS
        });
        assert!(heard.lock().unwrap().iter().copied().eq(0..=FILLS));
    });
}

/// A session closed, or the subscriber undeclared, while a reply waits in a callback with values of
/// another link's kept: none of them reaches the subscriber then. The close ends the wait, the replies
/// behind it refused, with no wait for room spent, and the callback returns to a session that is
/// closed; the subscriber's end leaves every reply told sent. The CONTROL is that values were put
/// before. Turned red by what was kept handed to a subscriber that is gone, or by a wait that goes on
/// past the end of its session.
#[cfg(all(feature = "listen", wz_reads_on))]
#[test]
fn an_end_beside_a_waiting_reply_hands_over_nothing_kept() {
    use wz_capi_port::SessionDrive;
    /// The values put before the end: past a link's buffer, within what is kept beside it.
    const PUT: usize = 48;
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    for closes in [true, false] {
        each_seed(|seed| {
            let of = format!("closes {closes}, seed {seed:#x}");
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let other = std::rc::Rc::new(sim.tcp_stand_in(beside, 0xc9, CatchAll::None));
            let (engine, told) = answering(&sim, &[STAND_IN_AT, beside]);
            let (heard, row) = values_heard(&engine);
            let ended_us = std::rc::Rc::new(std::cell::Cell::new(None));
            let (puts, ends, at_us, clock) =
                (other.clone(), engine.clone(), ended_us.clone(), sim.clock());
            sim.beside_withheld_room(move || {
                for number in 0..PUT {
                    puts.push("demo/beside/a", value(number));
                    puts.turn_alone();
                }
                beside_the_next_withheld_room(move || {
                    assert_eq!(super::sim::unread_from(beside), 0, "CONTROL: all read");
                    if closes {
                        SessionDrive::close(&*ends);
                    } else {
                        let _ = ends.undeclare_entity(row);
                        room_again(STAND_IN_AT);
                    }
                    // The close's own drain waits for the peer first.
                    at_us.set(Some(clock.now_us()));
                });
            });
            sim.steps_until(&engine, 0, "the router to see the queryable", || {
                router.seen(|s| s.declares) >= 1
            });
            sim.rest(&engine);
            sim.withhold_room(STAND_IN_AT);
            router.send(Command::Query(RID, "demo/long/a"));
            if closes {
                sim.steps_until_closed(&engine, "the close");
            } else {
                sim.steps_until(&engine, 0, "the callback to return", || {
                    told.lock().unwrap().len() >= usize::from(REPLIES)
                });
                sim.give_room(STAND_IN_AT);
                sim.rest(&engine);
            }
            let ended_us = ended_us.get().expect("CONTROL: a wait was made");
            let told = told.lock().unwrap().clone();
            assert_eq!(
                told.len(),
                usize::from(REPLIES),
                "the callback returned, {of}"
            );
            let (last, last_us) = told[told.len() - 1];
            assert_eq!(last.is_err(), closes, "{of}");
            if closes {
                assert!(
                    last_us - ended_us < WAIT_US,
                    "{last_us} from {ended_us}, {of}"
                );
            }
            assert!(heard.lock().unwrap().is_empty(), "{of}");
        });
    }
}

/// A queryable undeclared while a reply of its own callback waits is let go of with nothing taken from
/// under the callback: every reply is told sent and heard, the query ends once, and no query after it is
/// answered. The CONTROL is that a wait was made. Turned red by an undeclare that ends the query the
/// callback still answers, or that waits for the callback it is made in.
#[cfg(all(feature = "listen", wz_reads_on))]
#[test]
fn a_queryable_undeclared_beside_its_own_waiting_reply_answers_to_its_end() {
    use wz_capi_port::{ListenerAsk, QueryableSink, WireKey};
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let engine = sim.open_ip(sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]));
        sim.steps_until(&engine, 0, "the link to be up", || engine.faces_up() == 1);
        let told = Told::default();
        let (into, clock) = (told.clone(), sim.clock());
        let session = EngineHold::downgrade(&engine);
        let answers = QueryableSink::shared(move |query, row, _queryable| {
            let engine = session.upgrade().expect("the session answering its query");
            for number in 0..REPLIES {
                let came = reply_own(&engine, query, row, &[number; LONG]);
                into.lock().unwrap().push((came, clock.now_us()));
            }
        });
        let ask = ListenerAsk::queryable(
            wz_session_core::locality::Locality::Remote,
            false,
            false,
            answers,
        );
        let row = engine
            .declare_entity_on_wire("demo/long/**", WireKey::literal(), None, ask)
            .expect("the session declares the queryable")
            .id;
        let waited = std::rc::Rc::new(std::cell::Cell::new(false));
        let (ends, waits) = (engine.clone(), waited.clone());
        sim.beside_withheld_room(move || {
            waits.set(true);
            let _ = ends.undeclare_entity(row);
            room_again(STAND_IN_AT);
        });
        asked(&sim, &engine, &router, &told);
        assert!(waited.get(), "CONTROL: a wait was made");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        let came: Vec<_> = told.lock().unwrap().iter().map(|(came, _)| *came).collect();
        assert_eq!(came, [Ok(()); REPLIES as usize], "seed {seed:#x}");
        assert_eq!(heard_of(&router, RID), (usize::from(REPLIES), 0, 1));
        router.send(Command::Query(RID + 1, "demo/long/a"));
        sim.rest(&engine);
        assert_eq!(heard_of(&router, RID + 1), (0, 0, 1), "seed {seed:#x}");
        assert_eq!(told.lock().unwrap().len(), usize::from(REPLIES));
    });
}

/// Two sessions that each answer the other's get inside a callback, more than the streams between them
/// hold, each wait for the other to read: the wait of each reads its own link on, which is the room the
/// other waits for, so every reply of both is told sent and comes whole, with no wait spent. Answers
/// longer than what each may keep of the other's stand still, and end at the bound of a wait: some are
/// refused, both gets end, and the link stays. Alike whichever callback begins first. The CONTROL is that
/// both callbacks were under way at once.
/// Turned red by a wait that reads nothing of its link (`Session::read_on`), after which each waits for a
/// peer that waits for it.
#[cfg(all(feature = "listen", feature = "query", wz_reads_on))]
#[test]
fn two_sessions_that_answer_each_other_in_their_callbacks_make_each_others_room() {
    use super::get::{ask, remote_get};
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    /// The replies of each answer that a session takes off its link beside its own, and more than it does.
    const FIT: u8 = if KEPT < 16_384 { 1 } else { REPLIES };
    const PAST: u8 = 48;
    /// Of the two answers, a part shorter than one reply lies between the sessions at once.
    const WINDOW: usize = 1_024;
    /// More steps than both answers take.
    const STEPS: usize = 4_096;
    /// A session and whether its callback is under way.
    type End = (EngineHold<IpEngine>, Arc<AtomicBool>);
    /// What the threads of both sessions do beside a wait of one of them: one inside its callback waits
    /// too, reading on, and one outside steps, which is where its own callback begins.
    fn both_go_on(ends: [End; 2], waits: Rc<Cell<usize>>) {
        waits.set(waits.get() + 1);
        let (next, count) = (ends.clone(), waits.clone());
        beside_the_next_withheld_room(move || both_go_on(next, count));
        for (engine, inside) in &ends {
            if inside.load(Ordering::SeqCst) {
                engine.reads_on_beside();
            } else {
                super::sim::step_beside(engine);
            }
        }
    }
    let far = std::net::IpAddr::from([10, 0, 0, 3]);
    let answers = |replies: u8, far_first: bool| {
        move |seed: u64| {
            let sim = Sim::new(seed);
            let at = std::net::SocketAddr::new(super::sim::SESSION_HOST, 7447);
            let of = |zid, whatami| {
                super::client_config().with(|config| CoopConfig {
                    zid: config_zid(zid),
                    whatami,
                    tx_queue: TxQueueConf {
                        wait_before_close_us: WAIT_US,
                        expiry_keeps_session: true,
                        ..config.tx_queue
                    },
                    ..config
                })
            };
            let near_config = of(0xa1, wz_session_core::WhatAmI::Peer);
            let near = sim.open_ip_on(
                super::sim::SESSION_HOST,
                near_config.listen(vec![format!("tcp/{at}")]),
            );
            let far = {
                let _near_turned = sim.beside(&near);
                let config = of(0xc1, wz_session_core::WhatAmI::Client);
                sim.open_ip_on(far, config.dial(vec![format!("tcp/{at}")]))
            };
            let [near_inside, far_inside] = [(); 2].map(|()| Arc::<AtomicBool>::default());
            let both = Arc::<AtomicBool>::default();
            let refused = Arc::<AtomicUsize>::default();
            for (engine, key, own, other) in [
                (&near, "demo/near", &near_inside, &far_inside),
                (&far, "demo/far", &far_inside, &near_inside),
            ] {
                let (own, other, both) = (own.clone(), other.clone(), both.clone());
                let refused = refused.clone();
                declare(engine, key, move |engine, query, row| {
                    own.store(true, Ordering::SeqCst);
                    both.fetch_or(other.load(Ordering::SeqCst), Ordering::SeqCst);
                    for number in 0..replies {
                        if reply_own(engine, query, row, &[number; LONG]).is_err() {
                            refused.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                    own.store(false, Ordering::SeqCst);
                });
            }
            {
                let _far_turned = sim.beside(&far);
                sim.steps_until(&near, 0, "the sessions' link", || near.faces_up() == 1);
                sim.rest(&near);
            }
            sim.bound_streams(WINDOW);
            let waits = Rc::<Cell<usize>>::default();
            let (ends, counts) = (
                [(near.clone(), near_inside), (far.clone(), far_inside)],
                waits.clone(),
            );
            sim.beside_withheld_room(move || both_go_on(ends, counts));
            let began = sim.clock().now_us();
            let opts = remote_get()
                .with_consolidation(wz_session_core::query_mode::ConsolidationMode::None);
            let legs = [(&far, "demo/near"), (&near, "demo/far")].map(|(engine, key)| {
                let (asked, leg) = ask(&**engine, key, &opts, None);
                asked.expect("the get is sent");
                leg
            });
            // Each in its turn, and never handed to the world, whose turns come inside the socket wait of
            // the one stepped: that one could read nothing until the other's callback was over, where a
            // reader asleep on its socket wakes with the first byte that callback sends.
            let ended = || legs.iter().all(|leg| leg.lock().unwrap().ended);
            let mut turns = [&near, &far];
            turns.rotate_left(usize::from(far_first));
            for engine in turns.into_iter().cycle().take(STEPS) {
                if ended() {
                    break;
                }
                super::sim::step_beside(engine);
            }
            assert!(ended(), "both gets end, seed {seed:#x}");
            beside_the_next_withheld_room(|| ());
            assert!(waits.get() > 0, "CONTROL: a wait was made");
            assert!(both.load(Ordering::SeqCst), "CONTROL, seed {seed:#x}");
            let refused = refused.load(Ordering::SeqCst);
            let waited_us = sim.clock().now_us() - began;
            if replies > FIT {
                assert!(refused > 0, "seed {seed:#x}");
                assert!(waited_us <= 3 * WAIT_US, "{waited_us} us, seed {seed:#x}");
                assert_eq!(near.faces_up(), 1, "the link stays, seed {seed:#x}");
                return;
            }
            assert_eq!(refused, 0, "seed {seed:#x}");
            assert!(waited_us < WAIT_US, "{waited_us} us, seed {seed:#x}");
            for leg in &legs {
                assert_eq!(leg.lock().unwrap().replies.len(), usize::from(replies));
            }
        }
    };
    for far_first in [false, true] {
        each_seed(answers(FIT, far_first));
        each_seed(answers(PAST, far_first));
    }
}

/// Replies whose peer reads slowly wait in their callback for as long as it reads, past the lease and
/// past every wait for room: each is told sent, the link stays, and the peer has them whole. The
/// session's other link stays too, its peer told KeepAlives meanwhile and heard by those it sent. The
/// CONTROL is the time the callback took. Turned red by a wait bounded by the clock and not by what the
/// peer took (`Session::progress_left_us`), by a lease that ends the link its own reader could not read
/// meanwhile, or by a wait that leaves the other link silent (`Session::keep_links`).
#[cfg(wz_runtime_link_owes)]
#[test]
fn a_callback_waits_past_the_lease_for_a_peer_that_reads() {
    /// At this pace the peer takes a reply within the time the stand-in keeps a message's fragments,
    /// and what the callback answers in more than its lease.
    const US_A_BYTE: u64 = 100;
    const REPLIES: u8 = 32;
    use wz_session_core::qos::{CongestionControl, Priority};
    use wz_session_core::sample::QosLevel;
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    let dial: &[_] = if cfg!(all(feature = "listen", wz_reads_on)) {
        &[STAND_IN_AT, beside]
    } else {
        &[STAND_IN_AT]
    };
    each_seed(|seed| {
        for asked in [CongestionControl::Block, CongestionControl::Drop] {
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let _other = sim.tcp_stand_in(beside, 0xc9, CatchAll::None);
            let (engine, told) = answering_with(REPLIES, &sim, dial);
            sim.steps_until(&engine, 0, "the router to see the queryable", || {
                router.seen(|s| s.declares) >= 1
            });
            sim.rest(&engine);
            #[cfg(all(feature = "listen", wz_reads_on))]
            sim.record_writes_from(super::sim::SESSION_HOST);
            sim.fill_stack_of(STAND_IN_AT, Some(US_A_BYTE));
            let began = sim.clock().now_us();
            let qos = QosLevel::from_parts(Priority::Data, asked, false);
            router.send(Command::QueryOf(RID, "demo/long/a", qos));
            sim.steps_until(&engine, 0, "the callback to return", || {
                told.lock().unwrap().len() == usize::from(REPLIES)
            });
            let took_ms = (sim.clock().now_us() - began) / 1_000;
            assert!(took_ms > super::ROUTER_LEASE_MS, "CONTROL: {took_ms} ms");
            let came: Vec<_> = told.lock().unwrap().iter().map(|(came, _)| *came).collect();
            assert_eq!(came, [Ok(()); REPLIES as usize], "seed {seed:#x}");
            #[cfg(all(feature = "listen", wz_reads_on))]
            {
                let streams = sim.recorded_writes().len();
                assert!(streams > 0, "the other link heard nothing, seed {seed:#x}");
                sim.keeps_alive(streams - 1, began, super::client_config().lease_ms);
            }
            sim.read_full_stack_at(Some(1));
            sim.steps_with_time(&engine, 1, "the answer to be read", || {
                assert_eq!(engine.faces_up(), dial.len(), "each stays, seed {seed:#x}");
                heard_of(&router, RID).2 == 1
            });
            let came: Vec<_> = heard(&router)
                .iter()
                .map(|payload| (payload[0], payload.len()))
                .collect();
            let sent: Vec<_> = (0..REPLIES).map(|number| (number, LONG)).collect();
            let lost = (engine.answers_expired(), engine.replies_unheld());
            assert_eq!((came, lost), (sent, (0, 0)), "{asked:?}, seed {seed:#x}");
            assert_eq!(heard_of(&router, RID), (usize::from(REPLIES), 0, 1));
        }
    });
}

/// A reply the program makes outside a callback, its wait for room spent, is refused alone: those the
/// session holds of the same answer, each told as sent, reach the router once the link has room, the
/// Err that says the answer is short and its Final after them. The next reply waits for nothing, as the
/// peer took nothing since. The CONTROLS are the replies held and the wait made. Turned red by a
/// last ask that spends what the link is owed with the reply (`Session::reply_behind_owed`), by a form
/// that writes no plan and refuses the reply at once (`Session::reply_waits`), or by a refusal no
/// link counts (`Session::refused_reply_lost`).
#[test]
fn a_reply_whose_wait_is_spent_is_refused_alone() {
    use super::queryable::reply_kept;
    use wz_capi_port::QueryRow;
    /// More replies than any form's link takes before the session holds one.
    const MOST: usize = 64;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let (engine, _) = answering(&sim, &[STAND_IN_AT]);
        let kept: Arc<Mutex<Option<(QueryRow, usize)>>> = Arc::default();
        let into = kept.clone();
        declare(&engine, "demo/held/**", move |engine, query, row| {
            // How much the link takes itself is its form's.
            let mut made = 0;
            while !engine.owes_answers() && made < MOST {
                reply_own(engine, query, row, &[0x5a; 512]).expect("taken, or held for the link");
                made += 1;
            }
            let row = engine.keep_query(row).expect("room to keep the query");
            *into.lock().unwrap() = row.map(|row| (row, made));
        });
        sim.steps_until(&engine, 0, "the router to see each queryable", || {
            router.seen(|s| s.declares) >= 2
        });
        sim.rest(&engine);
        sim.withhold_room(STAND_IN_AT);
        router.send(Command::Query(RID, "demo/held/a"));
        sim.steps_until(&engine, 0, "the query to be kept", || {
            kept.lock().unwrap().is_some()
        });
        let (row, held) = kept.lock().unwrap().take().expect("the kept query");
        assert!(engine.owes_answers(), "CONTROL: held none of {held}");
        assert_eq!(heard_of(&router, RID), (0, 0, 0), "CONTROL: none left");
        for made in 1..=2 {
            let began = sim.clock().now_us();
            let spent = reply_kept(&engine, row, "demo/held/a", &[made; LONG]);
            assert_eq!(spent, Err(ReplyError::NoRoom), "seed {seed:#x}");
            let waited = sim.clock().now_us() - began;
            assert_eq!(
                waited >= WAIT_US / 2,
                made == 1,
                "{waited} us, reply {made}"
            );
        }
        assert_eq!(engine.answers_expired(), 0, "seed {seed:#x}");
        sim.give_room(STAND_IN_AT);
        sim.rest(&engine);
        engine.release_query(row);
        sim.rest(&engine);
        assert_eq!(heard_of(&router, RID), (held, 1, 1), "seed {seed:#x}");
        #[cfg(feature = "session-counts")]
        assert_eq!(lost(&engine), 2, "each refused, seed {seed:#x}");
    });
}

/// A reply the program makes outside a callback on a link that still owes its peer declarations, which
/// leave before it, is refused once its wait is spent, and lost on that link once. The CONTROL is that
/// the declarations were owed throughout: the router hears them once the link has room. Turned red by
/// the last pass over such a link, which hands it no reply to refuse (`OwnMsg::passed_over`).
#[cfg(all(wz_plans, feature = "session-counts"))]
#[test]
fn a_reply_refused_behind_declarations_owed_is_lost_once() {
    use super::queryable::reply_kept;
    use wz_capi_port::QueryRow;
    const DECLARED: usize = 3;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let (engine, _) = answering(&sim, &[STAND_IN_AT]);
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let into = kept.clone();
        declare(&engine, "demo/held/**", move |engine, _, row| {
            let row = engine.keep_query(row).expect("room to keep the query");
            into.lock().unwrap().extend(row);
        });
        sim.steps_until(&engine, 0, "the router to see each queryable", || {
            router.seen(|s| s.declares) >= 2
        });
        router.send(Command::Query(RID, "demo/held/a"));
        sim.steps_until(&engine, 0, "the query to be kept", || {
            !kept.lock().unwrap().is_empty()
        });
        sim.rest(&engine);
        let row = kept.lock().unwrap()[0];
        let before = router.seen(|s| s.declares);
        sim.withhold_room(STAND_IN_AT);
        for number in 0..DECLARED {
            declare(&engine, &format!("demo/beside/{number}"), |_, _, _| {});
        }
        assert_eq!(lost(&engine), 0, "CONTROL, seed {seed:#x}");
        let spent = reply_kept(&engine, row, "demo/held/a", &[0xa5; 512]);
        assert_eq!(spent, Err(ReplyError::NoRoom), "seed {seed:#x}");
        assert_eq!(router.seen(|s| s.declares), before, "CONTROL: owed");
        sim.give_room(STAND_IN_AT);
        engine.release_query(row);
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.declares), before + DECLARED, "CONTROL");
        assert_eq!(heard_of(&router, RID), (0, 1, 1), "seed {seed:#x}");
        assert_eq!(lost(&engine), 1, "seed {seed:#x}");
    });
}

/// Replies the program makes outside a callback wait for as long as their peer reads, past the lease and
/// past every wait for room: each is told sent, the link stays, and the peer has them whole. Where the
/// thread that waits is the build's one, the session's other link hears its KeepAlives meanwhile. The
/// CONTROL is the time the replies took. Turned red by a reply refused at once, by a wait bounded by the
/// clock (`Session::progress_left_us`), or by one that leaves the other link silent
/// (`Session::keep_links`).
#[cfg(wz_runtime_link_owes)]
#[test]
fn replies_made_outside_a_callback_wait_for_a_peer_that_reads_slowly() {
    use super::queryable::reply_kept;
    use wz_capi_port::QueryRow;
    /// At this pace the peer takes a reply within the time the stand-in keeps a message's fragments,
    /// and the replies together in more than its lease.
    const US_A_BYTE: u64 = 100;
    const REPLIES: u8 = 32;
    let beside = std::net::SocketAddr::from(([10, 0, 0, 9], 7447));
    let dial: &[_] = if cfg!(all(feature = "listen", not(feature = "threads"))) {
        &[STAND_IN_AT, beside]
    } else {
        &[STAND_IN_AT]
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
        let _other = sim.tcp_stand_in(beside, 0xc9, CatchAll::None);
        let (engine, _) = answering(&sim, dial);
        let kept: Arc<Mutex<Option<QueryRow>>> = Arc::default();
        let into = kept.clone();
        declare(&engine, "demo/held/**", move |engine, _, row| {
            *into.lock().unwrap() = engine.keep_query(row).expect("room to keep the query");
        });
        sim.steps_until(&engine, 0, "the router to see each queryable", || {
            router.seen(|s| s.declares) >= 2
        });
        router.send(Command::Query(RID, "demo/held/a"));
        sim.steps_until(&engine, 0, "the query to be kept", || {
            kept.lock().unwrap().is_some()
        });
        sim.rest(&engine);
        #[cfg(all(feature = "listen", not(feature = "threads")))]
        sim.record_writes_from(super::sim::SESSION_HOST);
        sim.fill_stack_of(STAND_IN_AT, Some(US_A_BYTE));
        let row = kept.lock().unwrap().take().expect("the kept query");
        let began = sim.clock().now_us();
        for number in 0..REPLIES {
            let came = reply_kept(&engine, row, "demo/held/a", &[number; LONG]);
            assert_eq!(came, Ok(()), "reply {number}, seed {seed:#x}");
        }
        let took_ms = (sim.clock().now_us() - began) / 1_000;
        assert!(took_ms > super::ROUTER_LEASE_MS, "CONTROL: {took_ms} ms");
        #[cfg(all(feature = "listen", not(feature = "threads")))]
        {
            let streams = sim.recorded_writes().len();
            assert!(streams > 0, "the other link heard nothing, seed {seed:#x}");
            sim.keeps_alive(streams - 1, began, super::client_config().lease_ms);
        }
        engine.release_query(row);
        sim.read_full_stack_at(Some(1));
        sim.steps_with_time(&engine, 1, "the answer to be read", || {
            assert_eq!(engine.faces_up(), dial.len(), "seed {seed:#x}");
            heard_of(&router, RID).2 == 1
        });
        let came: Vec<_> = heard(&router)
            .iter()
            .map(|payload| (payload[0], payload.len()))
            .collect();
        let sent: Vec<_> = (0..REPLIES).map(|number| (number, LONG)).collect();
        let lost = (engine.answers_expired(), engine.replies_unheld());
        assert_eq!((came, lost), (sent, (0, 0)), "seed {seed:#x}");
        assert_eq!(heard_of(&router, RID), (usize::from(REPLIES), 0, 1));
    });
}
