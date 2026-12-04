// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The requesting end of a query: the session asks the router, its replies reach the leg's
//! callback outside the session's lock, and the leg ends when its Final comes, its deadline
//! passes, its token is cancelled or its link goes, each time as the drop of its callback.
//!
//! Each test runs in the simulated world (`tests::sim`) under each seed of its list: the router is
//! the world's stand-in, a deadline is the session's clock, which the test moves, and what a test
//! finds absent it finds once the session rests (`Sim::rest`). The helpers that ask a get are of
//! any engine, so the modules still on the host's links ask through them as well.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_port::cancellation::{register_fan, CancellableFan, CancellationToken, TokenRef};
use wz_capi_port::lodge::Strong;
use wz_capi_port::{Refusal, ReplyCallback, SessionDrive, SessionEngine, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::limit_binding::Quota;
use wz_session_core::locality::Locality;
use wz_session_core::query_options::QueryOptions;
use wz_session_core::reply_sink::{ReplyKind, ReplyView};
use wz_session_core::sink::SampleView;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, SetClock, Sim, SimEngine, StandIn, STAND_IN_AT};
use super::{CatchAll, Command};
use crate::{CoopConfig, CoopEngine, CoopLinks, EngineHold};

/// What the callbacks of a get's legs saw: each reply as its kind, key and payload, and whether
/// every callback has been dropped, which is when the get is over.
#[derive(Default)]
pub(super) struct Leg {
    pub(super) replies: Vec<(ReplyKind, String, Vec<u8>)>,
    pub(super) ended: bool,
    /// The callbacks made, one for the get however many legs it issued.
    pub(super) minted: usize,
    /// The callbacks made and not yet dropped.
    open: usize,
}

/// Owned by the get's callback: the get is marked ended when the callback is dropped.
struct Ends(Arc<Mutex<Leg>>);

impl Ends {
    fn mint(leg: &Arc<Mutex<Leg>>) -> Self {
        let mut seen = leg.lock().unwrap();
        seen.minted += 1;
        seen.open += 1;
        drop(seen);
        Self(leg.clone())
    }
}

impl Drop for Ends {
    fn drop(&mut self) {
        let mut leg = self.0.lock().unwrap();
        leg.open -= 1;
        leg.ended = leg.open == 0;
    }
}

/// Options for a get of the link's peer alone: the session's own queryables are not asked, so the
/// get has the one leg a test of the peer's part is about.
pub(super) fn remote_get() -> QueryOptions {
    let mut opts = QueryOptions::get();
    opts.allowed_destination = wz_session_core::locality::Locality::Remote;
    opts
}

/// What a reply callback runs from inside itself before it records the reply.
type Inside = Arc<dyn Fn() + Send + Sync>;

/// Ask a get on `keyexpr` with `opts` of `engine`, its legs recorded in what is returned, each
/// holding `registration` (the get's fan, which is its registration on its token) when there is
/// one, as a C get's callbacks hold theirs.
pub(super) fn ask<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &CoopEngine<L, C>,
    keyexpr: &str,
    opts: &QueryOptions,
    fan: Option<&CancellableFan>,
    registration: Option<Strong<CancellableFan>>,
) -> (Result<usize, Refusal>, Arc<Mutex<Leg>>) {
    ask_running(engine, keyexpr, opts, fan, registration, None)
}

/// [`ask`], each reply callback reading `step`'s session from inside itself, where the session's
/// lock is free.
#[cfg(feature = "local-queryable")]
pub(super) fn ask_stepping<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &CoopEngine<L, C>,
    keyexpr: &str,
    opts: &QueryOptions,
    step: EngineHold<CoopEngine<L, C>>,
) -> (Result<usize, Refusal>, Arc<Mutex<Leg>>)
where
    EngineHold<CoopEngine<L, C>>: Send + Sync,
{
    let inside: Inside = Arc::new(move || {
        let _ = SessionDrive::read(&*step, false);
    });
    ask_running(engine, keyexpr, opts, None, None, Some(inside))
}

/// [`ask`], each reply callback running `inside` from inside itself first, when there is one.
fn ask_running<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &CoopEngine<L, C>,
    keyexpr: &str,
    opts: &QueryOptions,
    fan: Option<&CancellableFan>,
    registration: Option<Strong<CancellableFan>>,
    inside: Option<Inside>,
) -> (Result<usize, Refusal>, Arc<Mutex<Leg>>) {
    let leg = Arc::new(Mutex::new(Leg::default()));
    let ends = Ends::mint(&leg);
    let callback = ReplyCallback::shared(move |view: &dyn ReplyView| {
        let _held = &registration;
        if let Some(inside) = &inside {
            inside();
        }
        ends.0.lock().unwrap().replies.push((
            view.kind(),
            view.keyexpr().to_owned(),
            view.payload().to_vec(),
        ));
    });
    let issued = engine.get(
        wz_capi_port::GetAsk {
            keyexpr,
            wire: &WireKey::literal(),
            of: wz_capi_port::GetOf::Query(opts),
        },
        fan,
        callback,
    );
    (issued, leg)
}

/// Have the world's stand-in carry out `command` and bring `engine`'s session to rest, so what
/// the command declared has reached it.
pub(super) fn settle<L: CoopLinks + 'static>(
    sim: &Sim,
    router: &StandIn,
    engine: &CoopEngine<L, SetClock>,
    command: Command,
) {
    router.send(command);
    sim.rest(engine);
}

/// A session of the world dialling its stand-in, which has carried out `command`.
fn opened(sim: &Sim, config: CoopConfig, command: Command) -> (StandIn, EngineHold<SimEngine>) {
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(config);
    settle(sim, &router, &engine, command);
    (router, engine)
}

/// Whether `leg` has ended.
fn ended(leg: &Arc<Mutex<Leg>>) -> bool {
    leg.lock().unwrap().ended
}

/// The microseconds of the session's clock since `since`.
fn since(sim: &Sim, since: u64) -> u64 {
    sim.clock().now_us() - since
}

/// What a raw leg whose call reads its session from inside itself holds, lent to it as a C program
/// lends its context: the session, each reply as its kind, key and payload, and its end.
struct ReadsInside {
    engine: *const SimEngine,
    replies: Mutex<Vec<(ReplyKind, String, Vec<u8>)>>,
    reads: AtomicUsize,
    ended: AtomicUsize,
}

/// The raw leg's call: a read of its session from inside the callback, then the reply kept.
unsafe fn read_inside(context: *mut core::ffi::c_void, reply: &dyn ReplyView) {
    // SAFETY: the context is a `ReadsInside` the test leaked, and the session it names outlives
    // every call of the leg, which the session makes.
    let inside = unsafe { &*context.cast::<ReadsInside>() };
    // SAFETY: as above.
    let _ = SessionDrive::read(unsafe { &*inside.engine }, false);
    inside.reads.fetch_add(1, Ordering::SeqCst);
    inside.replies.lock().unwrap().push((
        reply.kind(),
        reply.keyexpr().to_owned(),
        reply.payload().to_vec(),
    ));
}

/// The raw leg's end.
unsafe fn inside_ended(context: *mut core::ffi::c_void) {
    // SAFETY: the context is a `ReadsInside` the test leaked.
    unsafe { &*context.cast::<ReadsInside>() }
        .ended
        .fetch_add(1, Ordering::SeqCst);
}

/// The router's queryable answers, the reply reaches the leg's callback, and the Final ends the
/// leg. The callback runs with nothing of the session held: it reads the session again from inside
/// itself, through the context its raw leg is lent, as a C program's callback does. The CONTROL is
/// the leg before any read: nothing is delivered between two calls, and the leg is open.
#[test]
fn a_get_is_answered_and_ends_with_its_final() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Answer("demo/g/**", b"r"));
        // Leaked, as a leg's end may come after the test returns and its context must outlive it.
        let inside: &'static ReadsInside = Box::leak(Box::new(ReadsInside {
            engine: core::ptr::from_ref::<SimEngine>(&engine),
            replies: Mutex::default(),
            reads: AtomicUsize::new(0),
            ended: AtomicUsize::new(0),
        }));
        let context = core::ptr::from_ref(inside)
            .cast_mut()
            .cast::<core::ffi::c_void>();
        let issued = engine.get(
            wz_capi_port::GetAsk {
                keyexpr: "demo/g/a",
                wire: &WireKey::literal(),
                of: wz_capi_port::GetOf::Query(&remote_get()),
            },
            None, // SAFETY: the context is leaked, and the session it names outlives the leg's calls.
            unsafe { ReplyCallback::raw(read_inside, context, Some(inside_ended)) },
        );
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        assert!(
            inside.replies.lock().unwrap().is_empty() && inside.ended.load(Ordering::SeqCst) == 0,
            "CONTROL: nothing is delivered before a read"
        );
        sim.reads_until(&engine, "the leg to end", || {
            inside.ended.load(Ordering::SeqCst) == 1
        });
        assert_eq!(
            *inside.replies.lock().unwrap(),
            vec![(ReplyKind::Put, "demo/g/a".to_owned(), b"r".to_vec())]
        );
        assert_eq!(
            inside.reads.load(Ordering::SeqCst),
            1,
            "the callback read its session from inside itself"
        );
        assert_eq!(router.seen(|s| s.queries), 1);
    });
}

/// A get's leg carries the request id of the get's row in the session's tables, and a get asked
/// in the row the first gave back carries the row's next generation. The CONTROL is the first get's
/// end. Turned red by a leg asked under an id its face counts itself, which numbers the two gets
/// by the link's serial, or by an id that leaves out the row's generation.
#[test]
fn a_gets_leg_carries_the_id_of_its_row() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Answer("demo/g/**", b"r"));
        let (issued, first) = ask(&engine, "demo/g/a", &remote_get(), None, None);
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        sim.reads_until(&engine, "CONTROL: the first get to end", || ended(&first));
        let (issued, second) = ask(&engine, "demo/g/b", &remote_get(), None, None);
        assert_eq!(issued, Ok(1));
        sim.reads_until(&engine, "the second get to end", || ended(&second));
        // The first get takes the table's first row at its first generation, the second the same
        // row at the next: the handle's word, its index in the low half and its generation above.
        assert_eq!(
            router.seen(|s| s.request_ids.clone()),
            vec![1, (1 << 16) | 1]
        );
    });
}

/// A get of the link's peer alone reads the session's timestamp policy, holds its leg and finds that
/// no other link is up under one hold of the session; a build that asks groups takes one more to
/// find that no group is asked. The CONTROL is the leg's end, which says the get was asked. Turned
/// red by the policy read under a hold of its own, before the walk of the faces, or by a hold taken
/// after the last leg only to find no face left.
#[test]
fn a_get_of_one_peer_holds_the_session_once_for_its_links() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Answer("demo/g/**", b"r"));
        let takes = || engine.takes.core.load(Ordering::SeqCst);
        let before = takes();
        let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), None, None);
        let held = takes() - before;
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        assert_eq!(
            held,
            1 + usize::from(cfg!(feature = "group")),
            "one hold for the policy, the leg and the walk of the links"
        );
        sim.reads_until(&engine, "CONTROL: the leg to end", || ended(&leg));
    });
}

/// A reply read where its frame lies is handed to the session's gets alone, by its kind, as a Push
/// is handed to the subscribers alone: the reply reaches its leg and its Final ends the get, each
/// through that one dispatch, and a subscriber on the reply's key is handed no sample of either.
/// Turned red by the kind's arm left out of the link's dispatch, which offers both to every plane.
#[test]
fn a_reply_is_handed_to_the_gets_alone_by_its_kind() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let samples = Arc::new(AtomicUsize::new(0));
        let count = samples.clone();
        engine
            .declare_entity_on_wire(
                "demo/g/**",
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::Subscriber {
                    allowed_origin: Locality::Any,
                    sink: SubscriberSink::shared(move |_sample: &dyn SampleView| {
                        count.fetch_add(1, Ordering::SeqCst);
                    }),
                },
            )
            .expect("the session declares the subscriber");
        settle(&sim, &router, &engine, Command::Answer("demo/g/**", b"r"));
        let before = engine.reply_dispatches();
        let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), None, None);
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        sim.reads_until(&engine, "the leg to end", || ended(&leg));
        assert_eq!(
            leg.lock().unwrap().replies,
            vec![(ReplyKind::Put, "demo/g/a".to_owned(), b"r".to_vec())]
        );
        assert_eq!(
            engine.reply_dispatches() - before,
            2,
            "the Response and its Final, each to the gets alone"
        );
        assert_eq!(samples.load(Ordering::SeqCst), 0, "no sample of a reply");
    });
}

/// A get that keeps the latest reply of each key holds its replies to its Final and hands each to
/// its callback after it, from the rows it held them in, before its end: one reply on each of three
/// keys, one of them deeper than the others. Turned red by a held reply put back in the round of
/// deliveries, which a build that reads a reply only where it lies has no place for, and whose gate
/// admits the room of one record where the Final releases three.
#[test]
fn a_latest_get_hands_each_key_it_held_after_its_final() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(
            &sim,
            sim.config(),
            Command::AnswerOnKeys(
                "demo/m/**",
                &["demo/m/a", "demo/m/b", "demo/m/b/c/deeper"],
                b"v",
            ),
        );
        let opts =
            remote_get().with_consolidation(wz_session_core::query_mode::ConsolidationMode::Latest);
        let (issued, leg) = ask(&engine, "demo/m/**", &opts, None, None);
        assert_eq!(issued, Ok(1));
        sim.reads_until(&engine, "the leg to end", || ended(&leg));
        let leg = leg.lock().unwrap();
        let mut keys: Vec<&str> = leg
            .replies
            .iter()
            .map(|(kind, key, payload)| {
                assert_eq!((*kind, payload.as_slice()), (ReplyKind::Put, &b"v"[..]));
                key.as_str()
            })
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["demo/m/a", "demo/m/b", "demo/m/b/c/deeper"]);
    });
}

/// A get that consolidates nothing hands its replies to its callback in the order its peer sent
/// them, each once, and ends once, after the last: three replies on three keys. Read without a
/// round of deliveries where the read hands each reply to its get itself, and through one
/// elsewhere. Turned red by a reply handed out of its order, lost or handed twice, or by anything
/// handed after the end.
#[test]
fn a_gets_replies_come_in_their_order_and_its_end_after_them_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(
            &sim,
            sim.config(),
            Command::AnswerOnKeys("demo/o/**", &["demo/o/1", "demo/o/2", "demo/o/3"], b"v"),
        );
        let opts =
            remote_get().with_consolidation(wz_session_core::query_mode::ConsolidationMode::None);
        let (issued, leg) = ask(&engine, "demo/o/**", &opts, None, None);
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        sim.reads_until(&engine, "the leg to end", || ended(&leg));
        let in_order = vec![
            (ReplyKind::Put, "demo/o/1".to_owned(), b"v".to_vec()),
            (ReplyKind::Put, "demo/o/2".to_owned(), b"v".to_vec()),
            (ReplyKind::Put, "demo/o/3".to_owned(), b"v".to_vec()),
        ];
        assert_eq!(leg.lock().unwrap().replies, in_order);
        // The session at rest past the end has handed the ended leg nothing more.
        sim.rest(&engine);
        assert_eq!(
            leg.lock().unwrap().replies,
            in_order,
            "nothing after the end"
        );
        assert_eq!(router.seen(|s| s.queries), 1);
    });
}

/// A run of gets, each answered and handed out before the next is asked, is each held in the one
/// row the session's table of gets has, its leg in the one share of the session's legs a holder
/// has: the leg of an answered get left the legs as it ended, so the delivery that hands the get
/// out forgets no leg of it. The CONTROL is the first get, held and answered. Turned red by a leg
/// that outlives its Final in the session's legs, which refuses the next get as one past a full
/// table where the face is the one holder of legs.
#[test]
fn a_run_of_answered_gets_each_finds_its_faces_one_row_free() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits =
            super::entity_tables::lowered(|l| l.select_max_pending_queries(Quota::at_most(1)));
        let (router, engine) = opened(
            &sim,
            CoopConfig {
                limits,
                ..sim.config()
            },
            Command::Answer("demo/g/**", b"r"),
        );
        for (at, key) in ["demo/g/a", "demo/g/b", "demo/g/c"].into_iter().enumerate() {
            let (issued, leg) = ask(&engine, key, &remote_get(), None, None);
            assert_eq!(issued, Ok(1), "get {at} is held in the one row");
            sim.reads_until(&engine, "the get to end", || ended(&leg));
            assert_eq!(
                leg.lock().unwrap().replies.len(),
                1,
                "get {at} was answered before its end"
            );
        }
        assert_eq!(router.seen(|s| s.queries), 3);
    });
}

/// A get nobody answers ends at its deadline with zenoh's timeout reply, swept by the step that
/// comes due, not one idle wait later. The clock moves 10 ms a step. The CONTROL is the leg
/// halfway: it is still open.
#[test]
fn a_get_nobody_answers_ends_at_its_deadline() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Silence);
        let mut opts = remote_get();
        opts.timeout_ms = 300;
        let asked = sim.clock().now_us();
        let (issued, leg) = ask(&engine, "demo/g/a", &opts, None, None);
        assert_eq!(issued, Ok(1));
        sim.steps_with_time(&engine, 10, "half the deadline", || {
            since(&sim, asked) >= 150_000
        });
        assert!(!ended(&leg), "CONTROL: open before its deadline");
        sim.steps_with_time(&engine, 10, "the deadline", || ended(&leg));
        let took = since(&sim, asked);
        assert!(took >= 300_000, "ended early: {took} us");
        let replies = leg.lock().unwrap().replies.clone();
        assert_eq!(replies.len(), 1, "{replies:?}");
        assert_eq!(replies[0].0, ReplyKind::Err);
        assert_eq!(replies[0].2, b"Timeout");
        assert_eq!(router.seen(|s| s.queries), 1, "the query went out");
    });
}

/// A get's end at its deadline is called by the read whose look swept the deadline, once that look
/// let the session's lock go: the timeout reply finds the session free. The CONTROL is the get
/// halfway, open and handed nothing. Turned red by a sweep that calls the end under the session's
/// lock, or leaves it to a hand-out after the read, which no form without the round has: the get
/// never ends.
#[test]
fn a_get_end_is_called_by_its_timer_with_no_lock() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let mut opts = remote_get();
        opts.timeout_ms = 300;
        let asked = sim.clock().now_us();
        // What each call of the get saw from inside it: whether the session was free.
        let seen: Arc<Mutex<Vec<bool>>> = Arc::default();
        let inside: Inside = {
            let seen = seen.clone();
            let session = EngineHold::downgrade(&engine);
            Arc::new(move || {
                if let Some(engine) = session.upgrade() {
                    seen.lock().unwrap().push(engine.session_is_free());
                }
            })
        };
        let (issued, leg) = ask_running(&engine, "demo/g/timer", &opts, None, None, Some(inside));
        assert_eq!(issued, Ok(1));
        sim.steps_with_time(&engine, 10, "half the deadline", || {
            since(&sim, asked) >= 150_000
        });
        assert!(
            !ended(&leg) && seen.lock().unwrap().is_empty(),
            "CONTROL: open and handed nothing before its deadline"
        );
        sim.steps_with_time(&engine, 10, "the deadline", || ended(&leg));
        let seen = seen.lock().unwrap().clone();
        assert_eq!(
            seen,
            [true],
            "one call, the timeout, with the session's lock let go of"
        );
        assert_eq!(leg.lock().unwrap().replies[0].0, ReplyKind::Err);
    });
}

/// A get told of its deadline silently, as zenoh-pico's get is, ends at its deadline with the drop
/// of its callback alone: no reply, the timeout's included. The CONTROL is the leg halfway, still
/// open, and the query, which went out; the get told by reply is
/// `a_get_nobody_answers_ends_at_its_deadline`. Turned red by the deliveries handing an ended
/// get's timeout without reading how its row says it is told, or by their beginning a call for a
/// timeout they do not hand, which holds the retired row and its callback for good.
#[test]
fn a_get_told_silently_ends_at_its_deadline_with_no_reply() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Silence);
        let mut opts =
            remote_get().with_deadline_told(wz_session_core::reply_sink::DeadlineTold::Silent);
        opts.timeout_ms = 300;
        let asked = sim.clock().now_us();
        let (issued, leg) = ask(&engine, "demo/g/silent", &opts, None, None);
        assert_eq!(issued, Ok(1));
        sim.steps_with_time(&engine, 10, "half the deadline", || {
            since(&sim, asked) >= 150_000
        });
        assert!(!ended(&leg), "CONTROL: open before its deadline");
        sim.steps_with_time(&engine, 10, "the deadline", || ended(&leg));
        let took = since(&sim, asked);
        assert!(took >= 300_000, "ended early: {took} us");
        let replies = leg.lock().unwrap().replies.clone();
        assert!(replies.is_empty(), "{replies:?}");
        assert_eq!(router.seen(|s| s.queries), 1, "the query went out");
    });
}

/// A get asked between two reads of a session whose reads wait long ends at its deadline, and a
/// later get asked before it bounds the wait after it: the legs held lower the ledger a read's
/// wait reads, and the service that sweeps the first settles it to the deadline left. The read
/// after the gets asks a wait no longer than the earlier deadline, the get is still open 1 ms
/// before it and ends at it. The CONTROL is the wait before any get, which no deadline bounds.
/// Turned red by a leg held without lowering the ledger, by a read whose wait does not read it
/// (the read asks the config's 2 s), or by a settling that keeps the deadline of the get swept.
#[test]
fn a_get_between_long_reads_ends_at_its_deadline() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(
            &sim,
            CoopConfig {
                idle_wait_ms: 2_000,
                ..sim.config()
            },
            Command::Silence,
        );
        assert_eq!(
            engine.get_wait_ms(),
            None,
            "CONTROL: no get bounds a read's wait"
        );
        let mut later = remote_get();
        later.timeout_ms = 4_000;
        let (issued, later_leg) = ask(&engine, "demo/g/later", &later, None, None);
        assert_eq!(issued, Ok(1));
        let mut sooner = remote_get();
        sooner.timeout_ms = 200;
        let (issued, leg) = ask(&engine, "demo/g/sooner", &sooner, None, None);
        assert_eq!(issued, Ok(1));
        let wait = engine.get_wait_ms().expect("the legs bound a read's wait");
        assert!(
            wait <= 201,
            "a read waits past the earlier leg's deadline: {wait} ms"
        );
        sim.take_waits();
        let _ = SessionDrive::read(&*engine, false);
        let waits = sim.take_waits();
        assert!(
            waits.first().is_some_and(|&first| first <= 201),
            "the read asked a wait past the earlier leg's deadline: {waits:?}"
        );
        sim.advance_ms(199);
        for _ in 0..8 {
            let _ = SessionDrive::read(&*engine, false);
        }
        assert!(!ended(&leg), "ended early, before its 200 ms");
        sim.advance_ms(1);
        sim.reads_until(&engine, "the earlier deadline", || ended(&leg));
        let replies = leg.lock().unwrap().replies.clone();
        assert_eq!(replies.len(), 1, "{replies:?}");
        assert_eq!(replies[0].2, b"Timeout");
        let left = engine
            .get_wait_ms()
            .expect("the later leg still bounds a read's wait");
        assert!(
            left > 1_000 && left <= 4_001,
            "the deadline left is not the later leg's: {left} ms"
        );
        assert!(!ended(&later_leg), "the later leg is open");
    });
}

/// A run of gets the stand-in answers, each asked and read to its end, runs the session's
/// bookkeeping at none of them: a leg held in the session's legs is the session's own ask, no
/// write of what the face's peer declared, and its deadline is far off on a clock that stands
/// still. CONTROL: each get is answered, after a first get and a rest that serve whatever the open
/// left owed. Turned red by a leg held as a write of the face's tables (`registry::leg_place`),
/// which owes the bookkeeping at the face's next look, once a get.
#[test]
fn a_run_of_answered_gets_runs_no_bookkeeping() {
    const GETS: usize = 20;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Answer("demo/g/**", b"r"));
        let (issued, first) = ask(&engine, "demo/g/a", &remote_get(), None, None);
        assert_eq!(issued, Ok(1), "CONTROL: one leg, the link's peer");
        sim.reads_until(&engine, "the first get to end", || ended(&first));
        sim.rest(&engine);
        let before = engine.services();
        for n in 0..GETS {
            let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), None, None);
            assert_eq!(issued, Ok(1), "get {n}: one leg");
            sim.reads_until(&engine, "the get to end", || ended(&leg));
            assert_eq!(
                leg.lock().unwrap().replies.len(),
                1,
                "CONTROL: get {n} answered"
            );
        }
        assert_eq!(
            engine.services() - before,
            0,
            "the bookkeeping ran for a get"
        );
    });
}

/// A cancelled token ends the get's leg at once, though nothing steps the session: `cancel`
/// returns only once the leg's callback is dropped.
#[test]
fn a_cancelled_get_ends_without_a_step() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let token = CancellationToken::new().expect("a token place is free");
        let fan = register_fan(&token)
            .expect("the test's heap")
            .expect("a fresh token registers");
        let (issued, leg) = ask(
            &engine,
            "demo/g/a",
            &remote_get(),
            Some(&fan),
            Some(fan.clone()),
        );
        drop(fan);
        assert_eq!(issued, Ok(1));
        assert!(!ended(&leg), "CONTROL: open before the cancel");
        token.cancel();
        let leg = leg.lock().unwrap();
        assert!(leg.ended, "cancel returns once the leg is over");
        assert!(leg.replies.is_empty(), "{:?}", leg.replies);
        assert_eq!(token.active(), 0);
    });
}

/// A get its token cancels before its peer's answer is read is handed nothing after the cancel
/// returns, though the answer comes after it: the cancel retires the get's row and forgets its
/// legs, so the reply and the Final read later reach no get, and the callback is dropped before
/// the cancel returns. A get asked after it is handed its own answer alone. Turned red by a
/// cancellation that keeps the get's row or its legs, so the reply read later reaches its callback,
/// or that hands a reply to a get other than the one it answers.
#[test]
fn a_get_cancelled_before_its_answer_is_handed_nothing_after_the_cancel() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Answer("demo/g/**", b"r"));
        let token = CancellationToken::new().expect("a token place is free");
        let fan = register_fan(&token)
            .expect("the test's heap")
            .expect("a fresh token registers");
        let (issued, cancelled) = ask(
            &engine,
            "demo/g/a",
            &remote_get(),
            Some(&fan),
            Some(fan.clone()),
        );
        drop(fan);
        assert_eq!(issued, Ok(1));
        token.cancel();
        assert!(
            ended(&cancelled),
            "cancel returns once the callback is dropped"
        );
        // The answer the router sent to the cancelled get is read with the later get's.
        let (issued, later) = ask(&engine, "demo/g/b", &remote_get(), None, None);
        assert_eq!(issued, Ok(1));
        sim.reads_until(&engine, "the later get to end", || ended(&later));
        assert!(
            cancelled.lock().unwrap().replies.is_empty(),
            "nothing after the cancel: {:?}",
            cancelled.lock().unwrap().replies
        );
        assert_eq!(
            later.lock().unwrap().replies,
            vec![(ReplyKind::Put, "demo/g/b".to_owned(), b"r".to_vec())],
            "the later get is handed its own answer alone"
        );
        assert_eq!(token.active(), 0);
    });
}

/// One token cancels each get registered on it, each fan naming its own get's row, and no get of
/// another token: two gets under one token both end with its cancel, and a third under another
/// token stands until that token's. The CONTROL is the third get, open after the first cancel.
/// Turned red by a fan that names a row other than its own get's
/// (`CoopEngine::attach_after_issue`), which leaves one of the token's gets open or ends the other
/// token's.
#[test]
fn a_token_ends_each_get_its_fans_name_and_no_other() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let token = CancellationToken::new().expect("a token place is free");
        let other = CancellationToken::new().expect("a token place is free");
        let mut asked = Vec::new();
        for (key, on) in [
            ("demo/g/a", &token),
            ("demo/g/b", &token),
            ("demo/g/c", &other),
        ] {
            let fan = register_fan(on)
                .expect("the test's heap")
                .expect("a fresh token registers");
            let (issued, leg) = ask(&engine, key, &remote_get(), Some(&fan), Some(fan.clone()));
            drop(fan);
            assert_eq!(issued, Ok(1));
            asked.push(leg);
        }
        token.cancel();
        assert!(
            ended(&asked[0]) && ended(&asked[1]),
            "both gets of the token ended with its cancel"
        );
        assert!(!ended(&asked[2]), "CONTROL: the other token's get stands");
        assert_eq!(token.active(), 0);
        other.cancel();
        assert!(ended(&asked[2]), "its own token ends it");
    });
}

/// [`ask`] with a C program's closure that names `token` (`ReplyCallback::cancelled_by`), as
/// the pico door asks a get of no told end: the caller keeps no fan, and the engine registers the
/// get's own, in its row, on the token.
fn ask_under_token<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &CoopEngine<L, C>,
    keyexpr: &str,
    opts: &QueryOptions,
    token: &Strong<CancellationToken>,
) -> (Result<usize, Refusal>, Arc<Mutex<Leg>>) {
    use std::ffi::c_void;
    /// # Safety
    /// `context` is the closure's `Ends`, standing until its drop.
    unsafe fn record(_call: wz_capi_port::CCall, context: *mut c_void, view: &dyn ReplyView) {
        // SAFETY: the caller's.
        let ends = unsafe { &*context.cast::<Ends>() };
        ends.0.lock().unwrap().replies.push((
            view.kind(),
            view.keyexpr().to_owned(),
            view.payload().to_vec(),
        ));
    }
    unsafe extern "C" fn called(_argument: *const c_void, _context: *mut c_void) {}
    unsafe extern "C" fn dropped(context: *mut c_void) {
        // SAFETY: the context is the box made below, dropped once, by the closure's drop.
        drop(unsafe { Box::from_raw(context.cast::<Ends>()) });
    }
    let leg = Arc::new(Mutex::new(Leg::default()));
    let context = Box::into_raw(Box::new(Ends::mint(&leg))).cast::<c_void>();
    // SAFETY: `record` reads the context as the `Ends` it is, from any thread, and `dropped`
    // lets it go once, after the last call.
    let callback = unsafe { ReplyCallback::c(record, Some(called), context, Some(dropped), None) };
    let Ok(callback) = callback.cancelled_by(TokenRef::shared(token.clone())) else {
        panic!("a C program's closure carries its token");
    };
    let issued = engine.get(
        wz_capi_port::GetAsk {
            keyexpr,
            wire: &WireKey::literal(),
            of: wz_capi_port::GetOf::Query(opts),
        },
        None,
        callback,
    );
    (issued, leg)
}

/// A get whose callback names a token cancelled already is refused as cancelled within the call,
/// its callback dropped once and no query sent, as zenoh-pico's `_z_query` answers
/// `Z_ERR_CANCELLED` with no Query on the wire. The CONTROL is a get of no token asked after
/// it, answered with its own reply, the one query the peer saw. Turned red by an engine that
/// asks the legs of a get it could not register (the peer sees two queries), that answers
/// another refusal, or that keeps the refused get's callback.
#[test]
fn a_get_under_a_cancelled_token_is_refused_cancelled_with_nothing_asked() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Answer("demo/g/**", b"r"));
        let asked_before = router.seen(|seen| seen.queries);
        let token = CancellationToken::new().expect("a token place is free");
        token.cancel();
        let (issued, refused) = ask_under_token(&engine, "demo/g/a", &remote_get(), &token);
        assert_eq!(issued, Err(Refusal::Cancelled));
        assert!(
            ended(&refused),
            "the refused get's callback is dropped within the call"
        );
        assert_eq!(refused.lock().unwrap().minted, 1);
        let (issued, later) = ask(&engine, "demo/g/b", &remote_get(), None, None);
        assert_eq!(issued, Ok(1));
        sim.reads_until(&engine, "the later get to end", || ended(&later));
        assert_eq!(
            later.lock().unwrap().replies,
            vec![(ReplyKind::Put, "demo/g/b".to_owned(), b"r".to_vec())],
            "CONTROL: the later get is answered"
        );
        assert_eq!(
            router.seen(|seen| seen.queries) - asked_before,
            1,
            "the peer saw the later get's query alone"
        );
        assert!(refused.lock().unwrap().replies.is_empty());
        assert_eq!(token.active(), 0);
    });
}

/// A get whose callback names a token is registered on it by the engine, its fan in the get's
/// row, so the token's cancel ends it with no step, and returns only once its callback is
/// dropped: nothing is handed after. Turned red by an engine that drops the callback's token
/// (the get stands past the cancel, or the token counts no fan while the get stands).
#[test]
fn a_get_under_a_token_is_ended_by_its_cancel_through_the_fan_in_its_row() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let token = CancellationToken::new().expect("a token place is free");
        let (issued, leg) = ask_under_token(&engine, "demo/g/a", &remote_get(), &token);
        assert_eq!(issued, Ok(1));
        assert_eq!(
            token.active(),
            1,
            "the get's fan is registered while it stands"
        );
        assert!(!ended(&leg), "CONTROL: open before the cancel");
        token.cancel();
        let leg = leg.lock().unwrap();
        assert!(leg.ended, "cancel returns once the callback is dropped");
        assert!(leg.replies.is_empty(), "{:?}", leg.replies);
        assert_eq!(token.active(), 0);
    });
}

/// A get under a token that its answer ended takes its fan off the token as its row is retired,
/// before the row leaves its slot: the token counts it until the row is let go of, and a later
/// get under the same token, whose row may take the same slot, is the one its cancel ends. Turned
/// red by a retirement that leaves the fan listed where the row lay (the later cancel walks a
/// list through the slot the later get's row took and never ends, or reaches what is no longer
/// a fan).
#[test]
fn a_get_under_a_token_ended_by_its_answer_leaves_the_token_its_later_gets_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Answer("demo/g/**", b"r"));
        let token = CancellationToken::new().expect("a token place is free");
        let (issued, answered) = ask_under_token(&engine, "demo/g/a", &remote_get(), &token);
        assert_eq!(issued, Ok(1));
        sim.reads_until(&engine, "the answered get to end", || ended(&answered));
        assert_eq!(
            answered.lock().unwrap().replies,
            vec![(ReplyKind::Put, "demo/g/a".to_owned(), b"r".to_vec())]
        );
        assert_eq!(
            token.active(),
            0,
            "the fan went with the answered get's row"
        );
        let (issued, later) = ask_under_token(&engine, "demo/g/b", &remote_get(), &token);
        assert_eq!(issued, Ok(1));
        assert_eq!(
            token.active(),
            1,
            "CONTROL: the later get's fan is registered"
        );
        token.cancel();
        assert!(ended(&later), "the cancel ended the later get");
        assert!(later.lock().unwrap().replies.is_empty());
        assert_eq!(token.active(), 0);
    });
}

/// The gets one owner asked ([`ReplyCallback::of_owner`]): the tag each handed back at its end.
#[derive(Default)]
struct Owner {
    ended: Mutex<Vec<u64>>,
}

/// An owner's get's call: the test reads no reply of it.
unsafe fn owner_reply(_owner: *mut core::ffi::c_void, _reply: &dyn ReplyView) {}

/// An owner's get's end: its tag kept on the owner.
unsafe fn owner_end(owner: *mut core::ffi::c_void, tag: u64) {
    // SAFETY: the owner is an `Owner` the test leaked.
    unsafe { &*owner.cast::<Owner>() }
        .ended
        .lock()
        .unwrap()
        .push(tag);
}

/// Ask a get on `keyexpr` of `owner`'s, tagged `tag`.
fn ask_of<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &CoopEngine<L, C>,
    keyexpr: &str,
    owner: &'static Owner,
    tag: u64,
) -> Result<usize, Refusal> {
    let owner = core::ptr::from_ref(owner)
        .cast_mut()
        .cast::<core::ffi::c_void>();
    // SAFETY: the owner stands for the process, and neither function holds a lock the engine does.
    let callback = unsafe { ReplyCallback::of_owner(owner_reply, owner, tag, owner_end) };
    engine.get(
        wz_capi_port::GetAsk {
            keyexpr,
            wire: &WireKey::literal(),
            of: wz_capi_port::GetOf::Query(&remote_get()),
        },
        None,
        callback,
    )
}

/// The cancellation of one owner's gets ends each of them once, handing back its tag, and no get
/// of another owner: two gets of one owner both end with the walk, and a third of another owner
/// stands until its own owner's. The CONTROL is the third get, open after the first walk. Turned
/// red by a walk that picks no row by its owner (`ReplyRow::owned_by`), which ends the other
/// owner's get or leaves this one's open, or by an end that hands back another tag.
#[test]
fn cancel_gets_of_ends_that_owners_gets_and_no_other() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let first: &'static Owner = Box::leak(Box::default());
        let second: &'static Owner = Box::leak(Box::default());
        for (key, owner, tag) in [
            ("demo/g/a", first, 1),
            ("demo/g/b", first, 2),
            ("demo/g/c", second, 3),
        ] {
            assert_eq!(ask_of(&engine, key, owner, tag), Ok(1));
        }
        SessionEngine::cancel_gets_of(&*engine, core::ptr::from_ref(first).cast(), true);
        let mut ended = first.ended.lock().unwrap().clone();
        ended.sort_unstable();
        assert_eq!(ended, [1, 2], "each of the owner's gets ended once");
        assert!(
            second.ended.lock().unwrap().is_empty(),
            "CONTROL: the other owner's get stands"
        );
        SessionEngine::cancel_gets_of(&*engine, core::ptr::from_ref(second).cast(), true);
        assert_eq!(
            *second.ended.lock().unwrap(),
            [3],
            "its own owner's walk ends it"
        );
    });
}

/// A get's end a step hands out on its own thread, past the get's row: tells it began, waits for
/// its release, then marks the end over. Leaked by its test, the owner of its get.
#[cfg(feature = "threads")]
struct SlowEnd {
    entered: Mutex<std::sync::mpsc::Sender<()>>,
    release: Mutex<std::sync::mpsc::Receiver<()>>,
    over: std::sync::atomic::AtomicBool,
}

/// [`SlowEnd`]'s end.
#[cfg(feature = "threads")]
unsafe fn slow_end(owner: *mut core::ffi::c_void, _tag: u64) {
    // SAFETY: the owner is a `SlowEnd` the test leaked.
    let end = unsafe { &*owner.cast::<SlowEnd>() };
    let _ = end.entered.lock().unwrap().send(());
    let _ = end
        .release
        .lock()
        .unwrap()
        .recv_timeout(std::time::Duration::from_secs(5));
    end.over.store(true, Ordering::SeqCst);
}

/// Ask a get of the host's router stand-in, gone quiet, whose deadline ends it at once, owned by a
/// leaked [`SlowEnd`]; read the session on a thread of its own until a step hands the end out
/// there, then run `join` on a third thread and answer whether it waited for the end: not
/// returned while the end runs, and returned after it.
#[cfg(feature = "threads")]
fn joins_an_end_handed_out_on_another_thread(join: fn(&super::Engine, *const core::ffi::c_void)) {
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use std::time::Duration;

    let router = super::Router::start(CatchAll::None);
    let engine = super::open(&router);
    super::settle(&router, &engine, Command::Silence);
    let (entered, inside) = channel::<()>();
    let (release, released) = channel::<()>();
    let end: &'static SlowEnd = Box::leak(Box::new(SlowEnd {
        entered: Mutex::new(entered),
        release: Mutex::new(released),
        over: std::sync::atomic::AtomicBool::new(false),
    }));
    let owner = core::ptr::from_ref(end)
        .cast_mut()
        .cast::<core::ffi::c_void>();
    // SAFETY: the owner stands for the process, and neither function holds a lock the engine does.
    let callback = unsafe { ReplyCallback::of_owner(owner_reply, owner, 1, slow_end) };
    let mut opts = remote_get();
    opts.timeout_ms = 20;
    let issued = engine.get(
        wz_capi_port::GetAsk {
            keyexpr: "demo/g/slow",
            wire: &WireKey::literal(),
            of: wz_capi_port::GetOf::Query(&opts),
        },
        None,
        callback,
    );
    assert_eq!(issued, Ok(1));
    let stepping = {
        let engine = engine.clone();
        std::thread::spawn(move || {
            while !end.over.load(Ordering::SeqCst) {
                let _ = SessionDrive::read(&*engine, false);
            }
        })
    };
    inside
        .recv_timeout(Duration::from_secs(5))
        .expect("a step hands the get's end out");
    let (returned, joined) = channel::<bool>();
    let joining = {
        let engine = engine.clone();
        std::thread::spawn(move || {
            join(&engine, core::ptr::from_ref(end).cast());
            let _ = returned.send(end.over.load(Ordering::SeqCst));
        })
    };
    assert_eq!(
        joined.recv_timeout(Duration::from_millis(200)),
        Err(RecvTimeoutError::Timeout),
        "the join waits while the end runs past the get's row"
    );
    release.send(()).expect("the end waits for its release");
    assert!(
        joined
            .recv_timeout(Duration::from_secs(5))
            .expect("the end's return woke the join"),
        "the end was over before the join returned"
    );
    joining.join().expect("the join returns");
    stepping.join().expect("the step returns");
    SessionDrive::close(&*engine);
}

/// A cancellation of an owner's gets made on a thread no call runs on, while a step hands the end
/// of one of them out on another, past its row, returns after that end, as zenoh-pico's querier
/// undeclaration returns after its pending queries' drops: the row is gone, so only what the
/// hand-out owes holds the cancellation. Turned red by a hand-out that owes nothing for the end it
/// carries past the row (`hand_out_ended_gets`), or a cancellation that joins none
/// (`CoopEngine::cancel_gets_of` with no `join_owed`).
#[cfg(feature = "threads")]
#[test]
fn a_cancellation_of_an_owners_gets_waits_for_an_end_handed_out_on_another_thread() {
    joins_an_end_handed_out_on_another_thread(|engine, owner| {
        SessionEngine::cancel_gets_of(engine, owner, true)
    });
}

/// The close, made on a thread no call runs on while a step hands a get's end out on another past
/// its row, returns after that end, as it returns after every callback of the session. Turned red
/// by a close that joins nothing owed (`SessionDrive::close` with no `join_owed`).
#[cfg(feature = "threads")]
#[test]
fn a_close_waits_for_a_gets_end_handed_out_on_another_thread() {
    joins_an_end_handed_out_on_another_thread(|engine, _| SessionDrive::close(engine));
}

/// What a get's end of [`a_join_made_inside_a_gets_end_returns_at_once`] reaches: its engine,
/// and whether its joins returned.
#[cfg(feature = "threads")]
struct JoinsInside {
    engine: std::sync::atomic::AtomicPtr<super::Engine>,
    joined: std::sync::atomic::AtomicBool,
}

/// [`JoinsInside`]'s end: the engine's joins, made from inside the end its own hand-out owes.
#[cfg(feature = "threads")]
unsafe fn joins_inside(owner: *mut core::ffi::c_void, _tag: u64) {
    // SAFETY: the owner is a `JoinsInside` the test leaked, and its engine outlives the get.
    let inside = unsafe { &*owner.cast::<JoinsInside>() };
    // SAFETY: as above.
    let engine = unsafe { &*inside.engine.load(Ordering::SeqCst) };
    engine.join_let_gos();
    SessionEngine::cancel_gets_of(engine, owner.cast_const(), true);
    inside.joined.store(true, Ordering::SeqCst);
}

/// A join made from inside a delivery returns at once, as D1.6's join does, though the delivery
/// owes the very let-go it would wait for: a get's end, handed out past its row, calls the
/// engine's join of its let-goes and the cancellation of its owner's gets, and both return. Turned
/// red by a join that waits on a thread that delivers (`CoopEngine::join` without its
/// `joins`), which waits for itself.
#[cfg(feature = "threads")]
#[test]
fn a_join_made_inside_a_gets_end_returns_at_once() {
    use std::time::{Duration, Instant};

    let router = super::Router::start(CatchAll::None);
    let engine = super::open(&router);
    super::settle(&router, &engine, Command::Silence);
    let inside: &'static JoinsInside = Box::leak(Box::new(JoinsInside {
        engine: std::sync::atomic::AtomicPtr::new(
            core::ptr::from_ref::<super::Engine>(&engine).cast_mut(),
        ),
        joined: std::sync::atomic::AtomicBool::new(false),
    }));
    let owner = core::ptr::from_ref(inside)
        .cast_mut()
        .cast::<core::ffi::c_void>();
    // SAFETY: the owner stands for the process, and the end reaches the engine, which outlives it.
    let callback = unsafe { ReplyCallback::of_owner(owner_reply, owner, 1, joins_inside) };
    let mut opts = remote_get();
    opts.timeout_ms = 20;
    let issued = engine.get(
        wz_capi_port::GetAsk {
            keyexpr: "demo/g/inside",
            wire: &WireKey::literal(),
            of: wz_capi_port::GetOf::Query(&opts),
        },
        None,
        callback,
    );
    assert_eq!(issued, Ok(1));
    // Read on a thread of its own, so a join that waits for itself fails the test, not hangs it.
    let stepping = {
        let engine = engine.clone();
        std::thread::spawn(move || {
            while !inside.joined.load(Ordering::SeqCst) {
                let _ = SessionDrive::read(&*engine, false);
            }
        })
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while !inside.joined.load(Ordering::SeqCst) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        inside.joined.load(Ordering::SeqCst),
        "the joins made inside the end returned"
    );
    stepping.join().expect("the step returns");
    SessionDrive::close(&*engine);
}

/// A get whose link goes ends with it, long before its deadline: the peer that owed its Final is
/// gone, so the loss ends its leg on the get's row, and the read that read the loss hands the end
/// out. The session dials nothing more, so that loss ends the session too, and the get's end is
/// handed out all the same, by the same read. The CONTROL is the session, ended by the loss.
/// Turned red by a hand-out that reaches an open session alone, which leaves the end to the
/// program's close, or by a loss that leaves the face's legs standing.
#[test]
fn a_get_ends_with_its_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Silence);
        let before = router.seen(|s| s.queries);
        let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), None, None);
        assert_eq!(issued, Ok(1));
        sim.reads_until(&engine, "the query to reach the router", || {
            router.seen(|s| s.queries) == before + 1
        });
        assert!(!ended(&leg), "CONTROL: open while its link stands");
        router.send(Command::Close);
        sim.reads_until(&engine, "the leg to end with the link", || ended(&leg));
        assert!(
            SessionDrive::is_closed(&*engine),
            "CONTROL: with nothing to dial, the loss ended the session"
        );
        assert!(leg.lock().unwrap().replies.is_empty());
    });
}

/// A get whose link goes ends with it where the session outlives the loss and dials its router
/// again: the read that read the loss hands the end out with the session open. The CONTROL is the
/// session, open after the loss. Turned red by a loss that leaves the face's legs standing, where
/// the leg would wait for its 10 s deadline, which the clock, standing still, never reaches.
#[test]
fn a_get_ends_with_its_link_where_the_session_dials_again() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(
            &sim,
            CoopConfig {
                redial_ms: Some(50),
                open_timeout_ms: 300,
                ..sim.config()
            },
            Command::Silence,
        );
        let before = router.seen(|s| s.queries);
        let mut opts = remote_get();
        opts.timeout_ms = 10_000;
        let (issued, leg) = ask(&engine, "demo/g/a", &opts, None, None);
        assert_eq!(issued, Ok(1));
        sim.reads_until(&engine, "the query to reach the router", || {
            router.seen(|s| s.queries) == before + 1
        });
        router.send(Command::Close);
        drop(router);
        sim.reads_until(&engine, "the leg to end with the link", || ended(&leg));
        assert!(
            !SessionDrive::is_closed(&*engine),
            "CONTROL: the session outlives its link"
        );
        assert!(leg.lock().unwrap().replies.is_empty());
    });
}

/// A get cancelled before its deadline bounds a read's wait no longer, with no step between: the
/// index of the gets' deadlines reads the table its earliest key names when a read asks, so the
/// end it was not told of is read then. The CONTROL is the wait while the sooner get is open,
/// which its deadline bounds. Turned red by a wait read off a bound that an end does not raise
/// (the read wakes at a deadline no get holds), or by a root answered without its table read.
#[test]
fn a_get_cancelled_before_its_deadline_bounds_the_wait_no_longer() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let mut later = remote_get();
        later.timeout_ms = 4_000;
        let (issued, later_leg) = ask(&engine, "demo/g/later", &later, None, None);
        assert_eq!(issued, Ok(1));
        let token = CancellationToken::new().expect("a token place is free");
        let fan = register_fan(&token)
            .expect("the test's heap")
            .expect("a fresh token registers");
        let mut sooner = remote_get();
        sooner.timeout_ms = 200;
        let (issued, leg) = ask(
            &engine,
            "demo/g/sooner",
            &sooner,
            Some(&fan),
            Some(fan.clone()),
        );
        drop(fan);
        assert_eq!(issued, Ok(1));
        let wait = engine.get_wait_ms().expect("the legs bound a read's wait");
        assert!(
            wait <= 201,
            "CONTROL: the sooner get bounds the wait: {wait} ms"
        );
        token.cancel();
        assert!(ended(&leg), "cancel returns once the leg is over");
        let left = engine
            .get_wait_ms()
            .expect("the later get still bounds a read's wait");
        assert!(
            left > 1_000 && left <= 4_001,
            "the cancelled get's deadline still bounds the wait: {left} ms"
        );
        assert!(!ended(&later_leg), "the later get is open");
        assert_eq!(token.active(), 0);
    });
}

/// A raw leg's call: the tests of a get's cost read no reply.
pub(super) unsafe fn ignore_reply(_context: *mut core::ffi::c_void, _reply: &dyn ReplyView) {}

/// A raw leg's end: one more on the counter its context names.
pub(super) unsafe fn count_end(context: *mut core::ffi::c_void) {
    // SAFETY: the context is the test's counter, which outlives every leg it was minted for.
    unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
}

/// Where the tables take their memory on use, each table of the gets takes all its rows at its
/// first value and keeps them (`wz_session_core::on_use::FirstUse`): a get asked here, left open,
/// takes them, so the count of a get after it reads what every get takes, as a count elsewhere
/// reads it of the first. Its query has reached the router when this returns.
#[cfg(wz_on_use)]
fn take_the_gets_rows(sim: &Sim, router: &StandIn, engine: &EngineHold<SimEngine>) {
    let before = router.seen(|s| s.queries);
    let (issued, _first) = ask(engine, "demo/g/first", &remote_get(), None, None);
    assert_eq!(issued, Ok(1), "CONTROL: the first get is asked");
    sim.reads_until(engine, "the first get's query to reach the router", || {
        router.seen(|s| s.queries) == before + 1
    });
}

/// A get whose fan is registered on a token lying in its owner's place, as a querier's is, is
/// asked with no allocation: the fan is the token's registration and the engine tags the leg with
/// the fan's key, keeping no undo of it. Where the tables take their memory on use, the get keeps
/// the key its replies must match as an allocation of its own, counted against the session's key
/// budget as a block of the key arena is elsewhere (`HeapKey`), and that one allocation is all it
/// takes once the gets' tables have their rows (`take_the_gets_rows`). Cancelling the fan ends
/// the leg at once, though nothing steps the session, and lets go of the token. The CONTROL is the
/// leg open before the cancel. The world's send of the query is left out of the count
/// (`redial_heap::uncounted`).
#[test]
fn a_cancellable_get_allocates_nothing_and_its_fan_ends_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        #[cfg(wz_on_use)]
        take_the_gets_rows(&sim, &_router, &engine);
        let token = CancellationToken::new().expect("a token place is free");
        let fan = CancellableFan::new();
        // SAFETY: the fan does not move until its drop below, and the token outlives it.
        assert!(unsafe { fan.register(TokenRef::placed(&token)) });
        let ended = AtomicUsize::new(0);
        let context = core::ptr::from_ref(&ended)
            .cast_mut()
            .cast::<core::ffi::c_void>();
        let opts = remote_get();
        let mut issued = Ok(0);
        let allocations = super::redial_heap::counted(|| {
            issued = engine.get(
                wz_capi_port::GetAsk {
                    keyexpr: "demo/g/a",
                    wire: &WireKey::literal(),
                    of: wz_capi_port::GetOf::Query(&opts),
                },
                Some(&fan), // SAFETY: the counter outlives the get: the test reads its end below.
                unsafe { ReplyCallback::raw(ignore_reply, context, Some(count_end)) },
            );
        });
        assert_eq!(issued, Ok(1));
        assert_eq!(
            allocations,
            u64::from(cfg!(wz_on_use)),
            "a cancellable get is asked with no allocation but its kept key's"
        );
        assert_eq!(
            ended.load(Ordering::SeqCst),
            0,
            "CONTROL: open before the cancel"
        );
        fan.cancel();
        assert_eq!(ended.load(Ordering::SeqCst), 1, "the cancel ended the leg");
        drop(fan);
        assert_eq!(token.active(), 0);
    });
}

/// The legs of the get that accepts any key, ended: a counter of its own, as the leg may end after
/// its test returns.
static ANY_KEY_ENDS: AtomicUsize = AtomicUsize::new(0);

/// A get that accepts replies on any key, its parameters lent, is asked with no allocation: the
/// reply-keyexpr-any flag is written after the parameters where the query is written, so neither
/// is copied, and the get keeps no key, so where the tables take their memory on use it takes
/// nothing either once the gets' tables have their rows (`take_the_gets_rows`). The CONTROL is the
/// query reaching the router.
#[test]
fn a_get_that_accepts_any_key_allocates_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Silence);
        #[cfg(wz_on_use)]
        take_the_gets_rows(&sim, &router, &engine);
        let before = router.seen(|s| s.queries);
        let opts = remote_get().with_parameters_lent_anyke(b"_sn=7..", true);
        let context = core::ptr::from_ref(&ANY_KEY_ENDS)
            .cast_mut()
            .cast::<core::ffi::c_void>();
        let mut issued = Ok(0);
        let allocations = super::redial_heap::counted(|| {
            issued = engine.get(
                wz_capi_port::GetAsk {
                    keyexpr: "demo/g/a",
                    wire: &WireKey::literal(),
                    of: wz_capi_port::GetOf::Query(&opts),
                },
                None, // SAFETY: the counter is a static, which outlives every get.
                unsafe { ReplyCallback::raw(ignore_reply, context, Some(count_end)) },
            );
        });
        assert_eq!(issued, Ok(1));
        assert_eq!(allocations, 0, "an any-key get is asked with no allocation");
        sim.reads_until(&engine, "the query to reach the router", || {
            router.seen(|s| s.queries) == before + 1
        });
    });
}

/// A get whose fan was cancelled before it is asked issues no leg: its callback is dropped in the
/// call, never called, and no query is sent. The CONTROL is a get asked after it with no fan, the
/// one query the router sees.
#[test]
fn a_get_whose_fan_was_cancelled_asks_nobody() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Silence);
        let cancelled = CancellableFan::new();
        cancelled.cancel();
        let (refused, leg) = ask(&engine, "demo/g/a", &remote_get(), Some(&cancelled), None);
        assert_eq!(refused, Ok(0));
        let seen = leg.lock().unwrap();
        assert!(
            seen.ended && seen.replies.is_empty(),
            "the callback was dropped in the call, with no reply"
        );
        drop(seen);
        let (issued, _leg) = ask(&engine, "demo/g/b", &remote_get(), None, None);
        assert_eq!(issued, Ok(1), "CONTROL: a get with no fan is asked");
        sim.reads_until(&engine, "the query to reach the router", || {
            router.seen(|s| s.queries) == 1
        });
    });
}

/// The session's table of pending gets holds `MAX_PENDING_QUERIES` of them: a get past it is
/// refused whole, its callback dropped in the call and no query sent, and the row the first gives
/// back at its deadline holds the next. The CONTROL is the first get, held and sent. What was sent
/// is read once the session rests, and the deadline comes as the clock moves 10 ms a step.
#[test]
fn a_get_past_its_table_is_refused_and_sends_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits =
            super::entity_tables::lowered(|l| l.select_max_pending_queries(Quota::at_most(1)));
        let (router, engine) = opened(
            &sim,
            CoopConfig {
                limits,
                ..sim.config()
            },
            Command::Silence,
        );
        let mut opts = remote_get();
        opts.timeout_ms = 300;
        let (issued, first) = ask(&engine, "demo/g/a", &opts, None, None);
        assert_eq!(issued, Ok(1), "CONTROL: the one row holds the first get");
        sim.reads_until(&engine, "the first query to reach the router", || {
            router.seen(|s| s.queries) == 1
        });

        let (refused, second) = ask(&engine, "demo/g/b", &remote_get(), None, None);
        assert_eq!(
            refused,
            Err(Refusal::TableFull),
            "refused whole, not answered as a get that reached nobody"
        );
        assert!(ended(&second), "its callback was dropped in the call");
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.queries), 1, "nothing was sent");

        sim.steps_with_time(&engine, 10, "the first get to end at its deadline", || {
            ended(&first)
        });
        let (issued, _next) = ask(&engine, "demo/g/c", &remote_get(), None, None);
        assert_eq!(issued, Ok(1), "the row the first gave back holds the next");
    });
}

/// A get asked of a closed session is refused as closed, its callback dropped in the call: it is
/// not answered as a get that reached nobody. The CONTROL is the same get asked while the session is open.
#[test]
fn a_get_on_a_closed_session_is_refused_as_closed() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let (issued, _) = ask(&engine, "demo/g/a", &remote_get(), None, None);
        assert_eq!(issued, Ok(1), "CONTROL: the open session asks");

        SessionDrive::close(&*engine);
        let (issued, leg) = ask(&engine, "demo/g/b", &remote_get(), None, None);
        assert_eq!(issued, Err(Refusal::Closed));
        assert!(ended(&leg), "its callback was dropped in the call");
    });
}

/// A get that issued no leg is refused when its legs' requests went out on no link, with why the
/// last did not, and not ended as one that reached nobody: a request past what the session sends
/// is the request's refusal, any other the link's. The CONTROL is a get that issued a leg, which is
/// its count whatever another leg came to, and one that asked nobody, which is over at once.
/// Turned red by a get whose unsent leg ends it as one that reached nobody.
#[test]
fn a_get_whose_request_went_out_on_no_link_is_refused_with_why() {
    use crate::engine::{get_outcome, unsent_refusal};
    use wz_session_core::send_wire_error::SendWireError;
    let unavailable = unsent_refusal(Some(SendWireError::TransportUnavailable));
    assert_eq!(unavailable, Refusal::Unavailable);
    assert_eq!(
        unsent_refusal(None),
        Refusal::Unavailable,
        "a place that held no link"
    );
    assert_eq!(
        unsent_refusal(Some(SendWireError::ExceedsReassemblyCap)),
        Refusal::ExceedsCapacity
    );
    assert_eq!(
        get_outcome(0, 0, Some(unavailable)),
        Err(Refusal::Unavailable)
    );
    assert_eq!(
        get_outcome(0, 1, Some(unavailable)),
        Err(Refusal::TableFull),
        "a leg no table held is refused first"
    );
    assert_eq!(
        get_outcome(1, 0, Some(unavailable)),
        Ok(1),
        "CONTROL: a leg that went out"
    );
    assert_eq!(
        get_outcome(0, 0, None),
        Ok(0),
        "CONTROL: a get that asked nobody"
    );
}

/// A get whose one leg is its last, and whose request its link refused, ends at once: the leg took
/// the asker's own leg, so its forget ends the get, and the delivery after the issue hands the end
/// out before the get returns, its callback let go of with no reply, as zenoh-pico's get whose
/// send failed unregisters its query. The link's writer is lost (`Sim::lose_writes_to`): the
/// first get's write is dropped, which closes the session's gate, and the second get's leg is held
/// and its request refused at it. The row and the get's leg go back with the end, so a third get
/// past them is refused as the link's and not as one past a full table. The CONTROL is the first
/// get, issued and open: the session learns of the lost writer only as that write drops. Turned
/// red by an unsent last leg that ends no count (the get stands to its deadline: open at the
/// return), by an end not noted for the delivery after the issue (open at the return), and by a
/// leg left in the session's legs (the third get refused as `TableFull`).
#[test]
fn a_get_whose_last_leg_is_not_sent_ends_at_once_and_is_handed_out_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits =
            super::entity_tables::lowered(|l| l.select_max_pending_queries(Quota::at_most(2)));
        let (_router, engine) = opened(
            &sim,
            CoopConfig {
                limits,
                ..sim.config()
            },
            Command::Silence,
        );
        sim.lose_writes_to(STAND_IN_AT);
        let addressed = sim.addressed_to(STAND_IN_AT);
        let (issued, first) = ask(&engine, "demo/g/a", &remote_get(), None, None);
        assert_eq!(
            issued,
            Ok(1),
            "CONTROL: the first get's leg is held and written"
        );
        assert!(!ended(&first), "CONTROL: the first get is open");

        let (refused, unsent) = ask(&engine, "demo/g/b", &remote_get(), None, None);
        assert_eq!(refused, Err(Refusal::Unavailable), "the get is told why");
        {
            let seen = unsent.lock().unwrap();
            assert_eq!(seen.minted, 1, "one callback for the get");
            assert!(seen.ended, "the get ended before it returned");
            assert!(
                seen.replies.is_empty(),
                "handed out with no reply: {:?}",
                seen.replies
            );
        }

        let (third, _) = ask(&engine, "demo/g/c", &remote_get(), None, None);
        assert_eq!(
            third,
            Err(Refusal::Unavailable),
            "the second get's row and its face's leg went back"
        );
        assert_eq!(
            sim.addressed_to(STAND_IN_AT),
            addressed,
            "no write reached the stand-in"
        );
        assert!(!ended(&first), "the first get is still open");
    });
}

/// A session that sends to each of its peers passes over a face whose link ended under it, which
/// no read has let go of yet, as over a face that is not up: a get whose one face it is asks
/// nobody and ends before it returns. A client's one link is its session's, and its get is
/// refused on it as `Unavailable`. A key declared then is declared in either session, held for
/// the face's next link: a declaration a link refuses is told by that link's replay in its turn,
/// not undone. The link's writer is lost (`Sim::lose_writes_to`): the first get's write is dropped,
/// which closes the face's gate. The CONTROL is that first get, issued. Turned red by the get's
/// leg answering an ended link's refusal in a peer's session or passing over it in a client's, or
/// by a key the ended link refused undone.
#[test]
fn a_peer_passes_over_a_face_whose_link_ended_and_a_client_is_refused() {
    for whatami in [WhatAmI::Client, WhatAmI::Peer] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (_router, engine) = opened(
                &sim,
                CoopConfig {
                    whatami,
                    ..sim.config()
                },
                Command::Silence,
            );
            sim.lose_writes_to(STAND_IN_AT);
            let (issued, _first) = ask(&engine, "demo/p/a", &remote_get(), None, None);
            assert_eq!(
                issued,
                Ok(1),
                "CONTROL: {whatami:?}: the first get's leg is held and written"
            );
            let (second, leg) = ask(&engine, "demo/p/b", &remote_get(), None, None);
            let key = engine.acquire_keyexpr("demo/p/key");
            if whatami == WhatAmI::Client {
                assert_eq!(second, Err(Refusal::Unavailable), "the client's get");
            } else {
                assert_eq!(second, Ok(0), "the peer's get asks nobody");
                assert!(ended(&leg), "and ends before it returns");
            }
            assert!(key.is_ok(), "{whatami:?}: the key is declared: {key:?}");
        });
    }
}

/// A get's leg whose send a link refuses takes that link's face out of the view at the refusal,
/// before the get returns, in every form of the session: sent under the session's lock
/// (`Core::exclude_refused_now`) as written from a plan after it (`CoopEngine::leg_refused`),
/// so how the session takes its locks does not decide what a later operation finds. The link's
/// writer is lost (`Sim::lose_writes_to`): the first get's write is dropped, which closes the
/// face's gate, and the second get's leg is refused at it, a client's as the link's refusal and
/// a peer's as a link that ended. The CONTROL is the first get, issued with no face out of the
/// view. Turned red by a form whose refused leg leaves its face in the view.
#[cfg(feature = "declaration-refusal-excludes")]
#[test]
fn a_get_leg_a_link_refuses_takes_its_face_out_of_the_view_in_every_form() {
    for whatami in [WhatAmI::Client, WhatAmI::Peer] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (_router, engine) = opened(
                &sim,
                CoopConfig {
                    whatami,
                    ..sim.config()
                },
                Command::Silence,
            );
            sim.lose_writes_to(STAND_IN_AT);
            let (issued, _first) = ask(&engine, "demo/x/a", &remote_get(), None, None);
            assert_eq!(
                issued,
                Ok(1),
                "CONTROL: {whatami:?}: the first get's leg is written"
            );
            assert_eq!(
                engine.excluded_faces(),
                0,
                "CONTROL: {whatami:?}: no face is out of the view"
            );
            let _ = ask(&engine, "demo/x/b", &remote_get(), None, None);
            assert_eq!(
                engine.excluded_faces(),
                1,
                "{whatami:?}: the refusing link's face left the view at the refusal"
            );
        });
    }
}

/// A get of either kind enters by the session's one get, its kind read as data: a build with no
/// liveliness get refuses the tokens' kind with `Refusal::NotBuilt`, its callback dropped once in
/// the call, and asks no query in its place. Turned red by a get of the tokens issued as a query,
/// or one whose callback outlives the refusal.
#[cfg(not(feature = "liveliness-get"))]
#[test]
fn a_tokens_get_of_a_build_without_them_is_refused_as_not_built() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Silence);
        let leg = Arc::new(Mutex::new(Leg::default()));
        let ends = Ends::mint(&leg);
        let callback = ReplyCallback::shared(move |_: &dyn ReplyView| {
            let _held = &ends;
        });
        let refused = engine.get(
            wz_capi_port::GetAsk {
                keyexpr: "demo/g/**",
                wire: &WireKey::literal(),
                of: wz_capi_port::GetOf::Tokens {
                    timeout_ms: 0,
                    told: wz_session_core::reply_sink::DeadlineTold::Silent,
                },
            },
            None,
            callback,
        );
        assert_eq!(refused, Err(Refusal::NotBuilt));
        assert!(ended(&leg), "its callback was dropped in the call");
        assert_eq!(leg.lock().unwrap().minted, 1, "one callback, dropped once");
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.queries),
            0,
            "no query was asked in its place"
        );
    });
}

/// What a get whose callback is told its end saw ([`ReplyCallback::raw_told`]): the end its
/// engine noted, as `GetOutcome as usize + 1` (`0` for none), whether that came before the
/// callback's drop, the drops, and the registration on its token the callback holds, let go of
/// with it as a C get's place lets go of its fan.
#[derive(Default)]
struct Told {
    end: AtomicUsize,
    after_drop: AtomicUsize,
    dropped: AtomicUsize,
    registration: Mutex<Option<Strong<CancellableFan>>>,
}

impl Told {
    fn end(&self) -> Option<wz_capi_port::GetOutcome> {
        use wz_capi_port::GetOutcome::{Answered, Cancelled, Closed, TimedOut};
        [Answered, TimedOut, Cancelled, Closed]
            .into_iter()
            .find(|end| *end as usize + 1 == self.end.load(Ordering::SeqCst))
    }

    fn dropped(&self) -> bool {
        self.dropped.load(Ordering::SeqCst) == 1
    }
}

unsafe fn told_reply(_context: *mut core::ffi::c_void, _reply: &dyn ReplyView) {}

unsafe fn told_end(context: *mut core::ffi::c_void, end: wz_capi_port::GetOutcome) {
    // SAFETY: the context is a `Told` the test leaked.
    let told = unsafe { &*context.cast::<Told>() };
    if told.dropped.load(Ordering::SeqCst) != 0 {
        told.after_drop.fetch_add(1, Ordering::SeqCst);
    }
    told.end.store(end as usize + 1, Ordering::SeqCst);
}

unsafe fn told_drop(context: *mut core::ffi::c_void) {
    // SAFETY: the context is a `Told` the test leaked.
    let told = unsafe { &*context.cast::<Told>() };
    drop(told.registration.lock().unwrap().take());
    told.dropped.fetch_add(1, Ordering::SeqCst);
}

/// Ask a get on `keyexpr` with `opts` whose callback is told its end, holding `registration`.
fn ask_told<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &CoopEngine<L, C>,
    keyexpr: &str,
    opts: &QueryOptions,
    fan: Option<&CancellableFan>,
    registration: Option<Strong<CancellableFan>>,
) -> (Result<usize, Refusal>, &'static Told) {
    let told: &'static Told = Box::leak(Box::default());
    *told.registration.lock().unwrap() = registration;
    let context = core::ptr::from_ref(told)
        .cast_mut()
        .cast::<core::ffi::c_void>();
    // SAFETY: the context is leaked, and none of the three functions holds a lock of the engine.
    let callback =
        unsafe { ReplyCallback::raw_told(told_reply, context, Some(told_drop), told_end) };
    let issued = engine.get(
        wz_capi_port::GetAsk {
            keyexpr,
            wire: &WireKey::literal(),
            of: wz_capi_port::GetOf::Query(opts),
        },
        fan,
        callback,
    );
    (issued, told)
}

/// The cooperative engine tells a get's callback how the get ended, once, before its drop: its
/// Final, its deadline, its token's cancel and the session's close each name their own end. The
/// CONTROL is each get before its end, told nothing. Turned red by the delivery retiring an
/// ended get without noting its end (`hand_out_ended_gets`), or a cancellation or a close noting
/// none or the other's (`cancel_get_in`, `cancel_next_get`).
#[test]
fn a_get_is_told_how_it_ended_before_its_callback_is_dropped() {
    each_seed(|seed| {
        use wz_capi_port::GetOutcome;
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Answer("demo/g/a", b"r"));
        assert!(SessionEngine::tells_get_ends(&*engine));

        let (issued, answered) = ask_told(&engine, "demo/g/a", &remote_get(), None, None);
        assert_eq!(issued, Ok(1));
        assert_eq!(answered.end(), None, "CONTROL: told nothing before its end");
        sim.reads_until(&engine, "the answered get to end", || answered.dropped());
        assert_eq!(answered.end(), Some(GetOutcome::Answered));

        // From here no query is answered, nor its Final sent: each get stands until its end.
        settle(&sim, &router, &engine, Command::Silence);
        let mut opts = remote_get();
        opts.timeout_ms = 300;
        let (issued, timed_out) = ask_told(&engine, "demo/g/silent", &opts, None, None);
        assert_eq!(issued, Ok(1));
        sim.steps_with_time(&engine, 10, "the deadline", || timed_out.dropped());
        assert_eq!(timed_out.end(), Some(GetOutcome::TimedOut));

        let token = CancellationToken::new().expect("a token place is free");
        let fan = register_fan(&token)
            .expect("the test's heap")
            .expect("a fresh token registers");
        let (issued, cancelled) = ask_told(
            &engine,
            "demo/g/silent",
            &remote_get(),
            Some(&fan),
            Some(fan.clone()),
        );
        drop(fan);
        assert_eq!(issued, Ok(1));
        assert_eq!(
            cancelled.end(),
            None,
            "CONTROL: told nothing before the cancel"
        );
        token.cancel();
        assert!(
            cancelled.dropped(),
            "cancel returns once the callback is dropped"
        );
        assert_eq!(cancelled.end(), Some(GetOutcome::Cancelled));

        let (issued, closed) = ask_told(&engine, "demo/g/silent", &remote_get(), None, None);
        assert_eq!(issued, Ok(1));
        SessionDrive::close(&*engine);
        assert!(
            closed.dropped(),
            "the close drops the callback of a get it ends"
        );
        assert_eq!(closed.end(), Some(GetOutcome::Closed));

        for told in [answered, timed_out, cancelled, closed] {
            assert_eq!(
                told.after_drop.load(Ordering::SeqCst),
                0,
                "told before the drop"
            );
        }
    });
}

/// A get whose fan was cancelled before it was asked is told it was cancelled, and a get the
/// engine refused is told nothing, its refusal being the call's answer. The CONTROL is the
/// refused get's callback, dropped in the call all the same. Turned red by the issue dropping a
/// callback its cancelled fan never placed without noting it (`ask_legs`), or by a refusal
/// noted as an end the get never had.
#[test]
fn a_get_cancelled_before_it_is_asked_is_told_so_and_a_refused_one_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let cancelled = CancellableFan::new();
        cancelled.cancel();
        let (issued, told) = ask_told(&engine, "demo/g/a", &remote_get(), Some(&cancelled), None);
        assert_eq!(issued, Ok(0));
        assert!(told.dropped());
        assert_eq!(told.end(), Some(wz_capi_port::GetOutcome::Cancelled));

        SessionDrive::close(&*engine);
        let (issued, refused) = ask_told(&engine, "demo/g/b", &remote_get(), None, None);
        assert_eq!(issued, Err(Refusal::Closed));
        assert!(
            refused.dropped(),
            "CONTROL: its callback was dropped in the call"
        );
        assert_eq!(refused.end(), None, "a refused get is told no end");
    });
}
