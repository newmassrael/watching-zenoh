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

use wz_capi_port::cancellation::{CancellationToken, TokenRef};
use wz_capi_port::lodge::Strong;
use wz_capi_port::{Refusal, ReplyCallback, SessionApi, SessionDrive, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::limit_binding::Quota;
use wz_session_core::locality::Locality;
use wz_session_core::query_options::{QueryOptions, QueryOptionsOf};
use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, SetClock, Sim, SimEngine, StandIn, STAND_IN_AT};
#[cfg(all(feature = "push", feature = "declaration-refusal-excludes"))]
use super::ROUTER_ZID;
use super::{CatchAll, Command};
use crate::{CloseUnsettled, CoopConfig, CoopLinks, EngineHold, Session};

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

/// What a get's callbacks saw, as they write it and its test reads it.
pub(super) type AskedLeg = Arc<Mutex<Leg>>;

/// Owned by the get's callback: the get is marked ended when the callback is dropped.
struct Ends(AskedLeg);

impl Ends {
    fn mint(leg: &AskedLeg) -> Self {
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

/// What a get's report noted of one send: its link's slot, its peer, and what became of it.
#[cfg(feature = "link-report")]
pub(crate) type Noted = (
    Option<wz_session_core::link_restriction::LinkSlot>,
    Option<wz_session_core::session_zid::SessionZid>,
    wz_session_core::link_report::LinkOutcome,
);

/// A caller's report of a get's sends link by link, with room for `room` entries, as a caller's
/// array would be, and the count of the sends past that room.
#[cfg(feature = "link-report")]
#[derive(Debug)]
pub(crate) struct Reported {
    room: usize,
    noted: Mutex<(Vec<Noted>, usize)>,
    reasons: Mutex<Vec<(usize, wz_session_core::link_report::LinkReason)>>,
}

#[cfg(feature = "link-report")]
impl Reported {
    pub(crate) fn with_room(room: usize) -> Self {
        Self {
            room,
            noted: Mutex::new((Vec::new(), 0)),
            reasons: Mutex::default(),
        }
    }

    /// Each reason told, by the entry it was told to, in the order it was.
    pub(super) fn reasons(&self) -> Vec<(usize, wz_session_core::link_report::LinkReason)> {
        self.reasons.lock().unwrap().clone()
    }

    /// The entries noted, in the order they were.
    pub(crate) fn entries(&self) -> Vec<Noted> {
        self.noted.lock().unwrap().0.clone()
    }

    /// The sends that found no room left.
    pub(super) fn past_room(&self) -> usize {
        self.noted.lock().unwrap().1
    }
}

#[cfg(feature = "link-report")]
impl wz_session_core::link_report::LinkReport for Reported {
    fn note(
        &self,
        slot: Option<wz_session_core::link_restriction::LinkSlot>,
        node: Option<&wz_session_core::session_zid::SessionZid>,
        outcome: wz_session_core::link_report::LinkOutcome,
    ) -> Option<usize> {
        let mut noted = self.noted.lock().unwrap();
        if noted.0.len() == self.room {
            noted.1 += 1;
            return None;
        }
        noted.0.push((slot, node.copied(), outcome));
        Some(noted.0.len() - 1)
    }

    fn settle(&self, entry: usize, outcome: wz_session_core::link_report::LinkOutcome) {
        if let Some(noted) = self.noted.lock().unwrap().0.get_mut(entry) {
            noted.2 = outcome;
        }
    }

    fn tell_reason(&self, entry: usize, reason: wz_session_core::link_report::LinkReason) {
        self.reasons.lock().unwrap().push((entry, reason));
    }
}

/// What a reply callback runs from inside itself before it records the reply.
pub(super) type Inside = Arc<dyn Fn() + Send + Sync>;

/// Ask a get on `keyexpr` with `opts` of `engine`, under `token` when there is one, its legs
/// recorded in what is returned.
pub(super) fn ask<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &Session<L, C>,
    keyexpr: &str,
    opts: &QueryOptionsOf<'_>,
    token: Option<TokenRef>,
) -> (Result<usize, Refusal>, AskedLeg) {
    ask_running(engine, keyexpr, opts, token, None)
}

/// A get under `token`, one count of it the get's.
pub(super) fn under(token: &Strong<CancellationToken>) -> Option<TokenRef> {
    Some(TokenRef::shared(token.clone()))
}

/// [`ask`], each reply callback reading `step`'s session from inside itself, where the session's
/// lock is free.
#[cfg(feature = "local-queryable")]
pub(super) fn ask_stepping<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &Session<L, C>,
    keyexpr: &str,
    opts: &QueryOptions,
    step: EngineHold<Session<L, C>>,
) -> (Result<usize, Refusal>, AskedLeg)
where
    EngineHold<Session<L, C>>: Send + Sync,
{
    let inside: Inside = Arc::new(move || {
        let _ = SessionDrive::read(&*step, false);
    });
    ask_running(engine, keyexpr, opts, None, Some(inside))
}

/// [`ask`], each reply callback running `inside` from inside itself first, when there is one.
pub(super) fn ask_running<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &Session<L, C>,
    keyexpr: &str,
    opts: &QueryOptionsOf<'_>,
    token: Option<TokenRef>,
    inside: Option<Inside>,
) -> (Result<usize, Refusal>, AskedLeg) {
    let leg = Arc::new(Mutex::new(Leg::default()));
    let ends = Ends::mint(&leg);
    let callback = ReplyCallback::shared(move |view: &ReplyRef<'_>| {
        if let Some(inside) = &inside {
            inside();
        }
        ends.0.lock().unwrap().replies.push((
            view.kind,
            view.keyexpr.to_owned(),
            view.payload.to_vec(),
        ));
    });
    let issued = engine.issue_get(
        &wz_capi_port::GetOrder::plain(
            keyexpr,
            &WireKey::literal(),
            wz_capi_port::GetOf::Query(opts.ask()),
        ),
        token,
        callback,
    );
    (issued, leg)
}

/// Have the world's stand-in carry out `command` and bring `engine`'s session to rest, so what
/// the command declared has reached it.
pub(super) fn settle<L: CoopLinks + 'static>(
    sim: &Sim,
    router: &StandIn,
    engine: &Session<L, SetClock>,
    command: Command,
) {
    router.send(command);
    sim.rest(engine);
}

/// A session of the world dialling its stand-in, which has carried out `command`.
fn opened(
    sim: &Sim,
    config: crate::tests::Stated,
    command: Command,
) -> (StandIn, EngineHold<SimEngine>) {
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(config);
    settle(sim, &router, &engine, command);
    (router, engine)
}

/// The policies a session of `config` opens under, telling no get that it was cut short.
pub(super) fn telling_no_cut(
    config: &crate::tests::Stated,
) -> wz_session_core::policy::SessionPolicy {
    let mut policy = crate::engine::resolve_policy(config);
    policy
        .select_get_tells_cut_short(wz_session_core::policy::GetTellsCutShort::Off)
        .expect("the test build admits both values");
    policy
}

/// The error replies among what `leg` was handed, and how many replies came before the first.
pub(super) fn errors_after(replies: &[(ReplyKind, String, Vec<u8>)]) -> (usize, Vec<&[u8]>) {
    let error = |reply: &&(ReplyKind, String, Vec<u8>)| reply.0 == ReplyKind::Err;
    let before = replies.iter().take_while(|reply| !error(reply)).count();
    let said = replies.iter().filter(error);
    (before, said.map(|(_, _, payload)| &payload[..]).collect())
}

/// Whether `leg` has ended.
fn ended(leg: &AskedLeg) -> bool {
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
unsafe fn read_inside(context: *mut core::ffi::c_void, reply: &ReplyRef<'_>) {
    // SAFETY: the context is a `ReadsInside` the test leaked, and the session it names outlives
    // every call of the leg, which the session makes.
    let inside = unsafe { &*context.cast::<ReadsInside>() };
    // SAFETY: as above.
    let _ = SessionDrive::read(unsafe { &*inside.engine }, false);
    inside.reads.fetch_add(1, Ordering::SeqCst);
    inside.replies.lock().unwrap().push((
        reply.kind,
        reply.keyexpr.to_owned(),
        reply.payload.to_vec(),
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
        let issued = engine.issue_get(
            &wz_capi_port::GetOrder::plain(
                "demo/g/a",
                &WireKey::literal(),
                wz_capi_port::GetOf::Query(remote_get().ask()),
            ),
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

/// A get's consolidation goes out as the protocol numbers it, 1 to 3, whichever original's defaults
/// the session runs. Turned red by an engine that writes the number of zenoh-pico's API enum, one
/// lower.
#[test]
fn a_gets_consolidation_goes_out_as_the_protocol_numbers_it() {
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::query_mode::ConsolidationMode;
    each_seed(|seed| {
        for (mode, byte) in [
            (ConsolidationMode::None, 1),
            (ConsolidationMode::Monotonic, 2),
            (ConsolidationMode::Latest, 3),
        ] {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_under(sim.config(), SessionPolicy::defaults());
            settle(&sim, &router, &engine, Command::Answer("demo/g/**", b"r"));
            let opts = remote_get().with_consolidation(mode);
            let (issued, leg) = ask(&engine, "demo/g/a", &opts, None);
            assert_eq!(issued, Ok(1), "one leg: the link's peer");
            sim.reads_until(&engine, "the get to end", || ended(&leg));
            assert_eq!(
                router.seen(|s| s.consolidations.clone()),
                vec![Some(byte)],
                "{mode:?}"
            );
        }
    });
}

/// A get that states no QoS is asked at the request default, which blocks, in either dialect, so its Request carries the QoS and the Final that ends it, sent at the query's QoS, is
/// held on a link with no room rather than dropped; a get that states `Drop` is asked at `Drop`,
/// which the wire leaves out. The CONTROL is the wire's default, which drops. Turned red by a get
/// asked at the wire's default when it states nothing, or by a stated `Drop` read as the unset
/// default (`QueryOptions::effective_qos`, `QueryAsk::to_owned_options`).
#[test]
fn a_get_is_asked_at_the_request_qos_unless_it_states_drop() {
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::sample::QosLevel;
    use wz_session_core::wire_dialect::WireDialect;
    assert_eq!(
        QosLevel::DEFAULT.congestion(),
        CongestionControl::Drop,
        "CONTROL: the wire's default drops"
    );
    each_seed(|seed| {
        for dialect in [WireDialect::Zenoh, WireDialect::Pico] {
            let sim = Sim::new(seed);
            let config = sim.config().spoken_in(dialect);
            let (router, engine) = opened(&sim, config, Command::Answer("demo/g/**", b"r"));
            for opts in [
                remote_get(),
                remote_get().with_congestion_control(CongestionControl::Drop),
            ] {
                let (issued, leg) = ask(&engine, "demo/g/a", &opts, None);
                assert_eq!(issued, Ok(1), "one leg: the link's peer");
                sim.reads_until(&engine, "the get to end", || ended(&leg));
            }
            assert_eq!(
                router.seen(|s| s.request_qos.clone()),
                vec![QosLevel::REQUEST, QosLevel::DEFAULT],
                "{dialect:?}: the default get, then the one that states Drop"
            );
        }
    });
}

/// A get's report names the one face the get was asked of by the face's peer, as a send its link
/// took, with nothing past its room; a report with no room counts the send past it and holds
/// nothing back. The CONTROL is each get's end, which says it was asked. Turned red by a face noted
/// by no peer or by another's, a send noted where the report had no room, or a get a full report
/// keeps from its link (`link_report::ReportedLegs::note_face`).
#[cfg(feature = "link-report")]
#[test]
fn a_gets_report_names_its_face_by_its_peer_and_counts_a_send_past_its_room() {
    use wz_session_core::link_report::LinkOutcome;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Answer("demo/g/**", b"r"));
        let reported = Reported::with_room(2);
        let opts: QueryOptionsOf<'_> = remote_get();
        let (issued, leg) = ask(&engine, "demo/g/a", &opts.with_link_report(&reported), None);
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        sim.reads_until(&engine, "CONTROL: the get to end", || ended(&leg));
        let entries = reported.entries();
        assert_eq!(entries.len(), 1, "one entry for the one face: {entries:?}");
        assert_eq!(
            (entries[0].1, entries[0].2),
            (super::config_zid(super::ROUTER_ZID), LinkOutcome::Sent),
            "the face named by its peer, its send taken"
        );
        assert_eq!(reported.past_room(), 0);

        let full = Reported::with_room(0);
        let opts: QueryOptionsOf<'_> = remote_get();
        let (issued, leg) = ask(&engine, "demo/g/b", &opts.with_link_report(&full), None);
        assert_eq!(issued, Ok(1), "a report with no room holds no send back");
        sim.reads_until(&engine, "CONTROL: the second get to end", || ended(&leg));
        assert!(full.entries().is_empty(), "nothing noted past the room");
        assert_eq!(full.past_room(), 1, "the send past the room is counted");
    });
}

/// A leg is noted before it is sent, by the peer of the face it is of, as a send its link has not
/// taken: dropped while the link is up, and at a place that holds no face as a send with no route,
/// named by no slot and no peer. Turned red by a leg noted as sent before it is, or by a place of
/// no link noted as one that may take it (`FaceWires::note_leg`).
#[cfg(feature = "link-report")]
#[test]
fn a_leg_is_noted_by_its_face_before_its_link_made_anything_of_it() {
    use wz_session_core::link_report::LinkOutcome;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Answer("demo/g/**", b"r"));
        let reported = Reported::with_room(2);
        engine.note_legs_by_place(wz_session_core::link_report::ReportRef::of(&reported));
        let entries = reported.entries();
        assert_eq!(entries.len(), 2, "the one face, then no face: {entries:?}");
        assert_eq!(
            (entries[0].1, entries[0].2),
            (super::config_zid(super::ROUTER_ZID), LinkOutcome::Dropped),
            "the face's link is up and was handed nothing"
        );
        assert_eq!(entries[1], (None, None, LinkOutcome::NoRoute));
        assert_eq!(reported.past_room(), 0);
    });
}

/// The engine's issue of a get reads its session's life first: a session held for its start
/// refuses it as not started and one whose close has begun as closed, and a query on a session its
/// program drives with no link up yet asks nobody and is counted, over at once. Each lets the get's
/// callback go within the call. The CONTROL is the open session, which asks the get and lets its
/// callback go at its end. Turned red by an issue that reads no life (`Session::issue_get` asking a
/// prepared or a closing session) or that asks a driven session with no link up.
#[test]
fn an_order_is_refused_by_the_life_of_its_session() {
    use crate::{AfterStart, OpenUntil};
    /// Counts its own drop: held by a callback, so the callback's drop is read off the count.
    struct Dropped(Arc<AtomicUsize>);
    impl Drop for Dropped {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    each_seed(|seed| {
        let drops = Arc::new(AtomicUsize::new(0));
        let callback = || {
            let dropped = Dropped(Arc::clone(&drops));
            ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                let _ = &dropped;
            })
        };
        let opts = remote_get();
        let query = opts.ask();
        let order = wz_capi_port::GetOrder {
            keyexpr: "demo/g/a",
            wire: &WireKey::literal(),
            of: wz_capi_port::GetOf::Query(query),
            links: wz_session_core::link_restriction::LinkRestriction::Any,
            filter: None,
        };

        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Answer("demo/g/**", b"r"));
        assert_eq!(
            engine.issue_get(&order, None, callback()),
            Ok(1),
            "CONTROL: seed {seed:#x}: the open session asks the get"
        );
        sim.reads_until(&engine, "the get to end", || {
            drops.load(Ordering::SeqCst) == 1
        });
        SessionDrive::close(&*engine);

        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let held = sim.assembled(sim.config());
        held.hold_links_to_start(AfterStart::Open(OpenUntil::DialBegun));
        assert_eq!(
            held.issue_get(&order, None, callback()),
            Err(Refusal::NotStarted),
            "seed {seed:#x}: the session held for its start"
        );
        assert_eq!(drops.load(Ordering::SeqCst), 2);
        held.mark_closing();
        assert_eq!(
            held.issue_get(&order, None, callback()),
            Err(Refusal::Closed),
            "seed {seed:#x}: the session whose close began"
        );
        assert_eq!(drops.load(Ordering::SeqCst), 3);
        SessionDrive::close(&*held);

        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let driven = sim.open_begun(sim.config().with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        }));
        assert_eq!(
            driven.issue_get(&order, None, callback()),
            Ok(0),
            "seed {seed:#x}: the driven session with no link up asks nobody"
        );
        assert_eq!(drops.load(Ordering::SeqCst), 4);
        assert_eq!(
            driven.take_writes_not_sent(),
            1,
            "seed {seed:#x}: counted once"
        );
        SessionDrive::close(&*driven);
    });
}

/// A get on a session its program drives reads whether a link of it is up in the hold that takes
/// it: with none up it asks nobody and is counted under that one hold, in a session that tells no
/// cut get, as a told one's row takes holds of its own to end, and with the link up it is asked under
/// it. The CONTROL is the get asked of the link's peer, which ends. Turned red by a get
/// that takes the session to ask for its transport before its take (`Session::write_unlinked`
/// called ahead of the walk), or by one with no link up that is not counted.
#[test]
fn a_driven_get_reads_its_transport_in_the_hold_that_takes_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let config = sim.config().with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        });
        let policy = telling_no_cut(&config);
        let engine = sim.open_begun_under(config, policy);
        let takes = || engine.takes.core.load(Ordering::SeqCst);
        let before = takes();
        let (issued, _) = ask(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(
            (issued, takes() - before),
            (Ok(0), 1),
            "seed {seed:#x}: no link up, under one hold"
        );
        assert_eq!(engine.take_writes_not_sent(), 1, "seed {seed:#x}: counted");
        sim.steps_until(&engine, 0, "the link to come up", || engine.faces_up() == 1);
        router.send(Command::Answer("demo/g/**", b"r"));
        sim.rest(&engine);
        let before = takes();
        let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(
            (issued, takes() - before),
            (Ok(1), 1),
            "seed {seed:#x}: the link up, under one hold"
        );
        sim.steps_until(&engine, 0, "CONTROL: the get to end", || ended(&leg));
        assert_eq!(
            engine.take_writes_not_sent(),
            0,
            "seed {seed:#x}: none counted"
        );
        SessionDrive::close(&*engine);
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
        let (issued, first) = ask(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        sim.reads_until(&engine, "CONTROL: the first get to end", || ended(&first));
        let (issued, second) = ask(&engine, "demo/g/b", &remote_get(), None);
        assert_eq!(issued, Ok(1));
        sim.reads_until(&engine, "the second get to end", || ended(&second));
        // The first get takes the table's first row at its first generation, the second the same
        // row at the next: the index in the low byte and the generation just above, two bytes on
        // the wire.
        assert_eq!(
            router.seen(|s| s.request_ids.clone()),
            vec![1, (1 << 8) | 1]
        );
    });
}

/// A get of the link's peer alone reads the session's timestamp policy, holds its leg and finds that
/// no other link is up, nor any group, under one hold of the session, in a build that asks groups
/// as in one that does not. The CONTROL is the leg's end, which says the get was asked. Turned red
/// by the policy read under a hold of its own, before the walk of the faces, or by a hold taken
/// after the last leg only to find no face left, as the groups' walk in a hold after the links'.
#[test]
fn a_get_of_one_peer_holds_the_session_once_for_its_links() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Answer("demo/g/**", b"r"));
        let takes = || engine.takes.core.load(Ordering::SeqCst);
        let before = takes();
        let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), None);
        let held = takes() - before;
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        assert_eq!(
            held, 1,
            "one hold for the policy, the leg and the walk of the links and groups"
        );
        sim.reads_until(&engine, "CONTROL: the leg to end", || ended(&leg));
    });
}

/// A get its Final ends is taken out of the table in the hold that counted the Final, as zenoh-pico's
/// `_z_trigger_query_reply_final` takes its query: its hand-out takes the session no more, whether
/// it held nothing back or held its reply to its end, whose room is given back where it lies with
/// no hold. The CONTROL is each get's end. Turned red by an end that lets the session go before the
/// get is taken (`Session::end_held`), by a walk that takes it again only to find no get left, and
/// by a hold taken to give a held reply's room back.
#[test]
fn an_ended_get_is_handed_out_in_the_hold_that_retires_it() {
    use wz_session_core::query_mode::ConsolidationMode;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Answer("demo/g/**", b"r"));
        let walked = || engine.takes.ended_walk_holds.load(Ordering::SeqCst);
        for (mode, holds, held) in [
            (ConsolidationMode::None, 0, "nothing held"),
            (ConsolidationMode::Latest, 0, "its reply held"),
        ] {
            let before = walked();
            let opts = remote_get().with_consolidation(mode);
            let (issued, leg) = ask(&engine, "demo/g/a", &opts, None);
            assert_eq!(issued, Ok(1), "CONTROL: one leg, the link's peer");
            sim.reads_until(&engine, "CONTROL: the get to end", || ended(&leg));
            assert_eq!(walked() - before, holds, "{held}");
            assert_eq!(
                leg.lock().unwrap().replies.len(),
                1,
                "CONTROL: {held}, the get answered"
            );
        }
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
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                        count.fetch_add(1, Ordering::SeqCst);
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        settle(&sim, &router, &engine, Command::Answer("demo/g/**", b"r"));
        let before = engine.reply_dispatches();
        let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), None);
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
/// keys, one of them deeper than the others. Turned red by a held reply lost, handed twice, or
/// handed as anything but a Put of its payload.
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
        let (issued, leg) = ask(&engine, "demo/m/**", &opts, None);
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

/// A get that keeps the latest reply of each key is handed one of each however many keys answer it: a
/// peer that sends a reply on each of sixty and then each again leaves it sixty, as zenoh-pico's get
/// is left (`vendor/zenoh-pico/src/session/query.c` @
/// `if (msg->_commons._timestamp.time <= pen_rep->_tstamp.time) {`). Turned red by a hold of fewer
/// replies than the peer's keys, past which each came twice.
#[test]
fn a_latest_get_is_handed_one_reply_of_each_of_many_keys() {
    const KEYS: usize = 60;
    if wz_session_core::caps::MAX_PENDING_REPLIES < KEYS {
        return;
    }
    let keys: Vec<&'static str> = (0..KEYS)
        .map(|n| &*Box::leak(format!("demo/m/{n}").into_boxed_str()))
        .collect();
    let twice: &'static [&'static str] = Box::leak(keys.repeat(2).into_boxed_slice());
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let answer = Command::AnswerOnKeys("demo/m/**", twice, b"v");
        let (_router, engine) = opened(&sim, sim.config(), answer);
        let opts =
            remote_get().with_consolidation(wz_session_core::query_mode::ConsolidationMode::Latest);
        let (issued, leg) = ask(&engine, "demo/m/**", &opts, None);
        assert_eq!(issued, Ok(1));
        sim.reads_until(&engine, "the leg to end", || ended(&leg));
        let leg = leg.lock().unwrap();
        let handed: Vec<&str> = leg.replies.iter().map(|(_, key, _)| key.as_str()).collect();
        assert_eq!(handed, keys, "each key once, in the order they came");
    });
}

/// What a get held to its Final is handed by the read that ended it, one reply after another: a get
/// asked from inside the first of its three held replies hands out none of the other two, so no
/// reply is handed while the callback is inside another. The CONTROL is that other get, issued and
/// open. Turned red by an issue that hands out every get ended in the session and not the one its
/// own holds ended: the two replies left are then handed inside the first, on the asking thread,
/// which in a build with threads runs the callback beside the read.
#[test]
fn a_get_asked_meanwhile_hands_out_no_reply_of_a_get_the_read_ended() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(
            &sim,
            sim.config(),
            Command::AnswerOnKeys("demo/m/**", &["demo/m/a", "demo/m/b", "demo/m/c"], b"v"),
        );
        // The replies being handed now, and how many each found being handed, itself counted.
        let (handing, found) = (
            Arc::new(AtomicUsize::new(0)),
            Arc::new(Mutex::new(Vec::new())),
        );
        let other_get = Arc::new(Mutex::new(None));
        let inside: Inside = {
            let (handing, found) = (handing.clone(), found.clone());
            let (engine, other_get) = (engine.clone(), other_get.clone());
            Arc::new(move || {
                let first = {
                    let mut found = found.lock().unwrap();
                    found.push(handing.fetch_add(1, Ordering::SeqCst) + 1);
                    found.len() == 1
                };
                if first {
                    let asked = ask(&engine, "demo/g/a", &remote_get(), None);
                    *other_get.lock().unwrap() = Some(asked);
                }
                handing.fetch_sub(1, Ordering::SeqCst);
            })
        };
        let opts =
            remote_get().with_consolidation(wz_session_core::query_mode::ConsolidationMode::Latest);
        let (issued, leg) = ask_running(&engine, "demo/m/**", &opts, None, Some(inside));
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        sim.reads_until(&engine, "the leg to end", || ended(&leg));
        let (issued, other) = other_get.lock().unwrap().take().expect("the other get ran");
        assert_eq!(issued, Ok(1), "CONTROL: the other get is issued");
        assert!(!ended(&other), "CONTROL: and open");
        assert_eq!(
            *found.lock().unwrap(),
            vec![1; 3],
            "each held reply with no other being handed"
        );
        assert_eq!(leg.lock().unwrap().replies.len(), 3, "each reply once");
    });
}

/// A get whose deadline passes while its callback runs for a reply is told so once that call returned,
/// not beside it, then let go of: the calls of one get never overlap, whichever thread keeps the
/// session's time. The CONTROL is another get ended by the same hold, no call of which runs, told at
/// once. Turned red by a hand-out that calls a get a call of which runs
/// (`SessionTables::take_get`), or by an end left to a call that tells nothing
/// (`Session::get_call_ended`).
#[test]
fn a_get_timed_out_inside_its_callback_is_told_after_that_call() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Silence);
        let opts =
            remote_get().with_consolidation(wz_session_core::query_mode::ConsolidationMode::None);
        let (issued, idle) = ask(&engine, "demo/unanswered", &opts, None);
        assert_eq!(issued, Ok(1));
        let idle_told = Arc::new(Mutex::new(None));
        let inside: Inside = {
            let (engine, idle, idle_told) = (engine.clone(), idle.clone(), idle_told.clone());
            Arc::new(move || {
                if idle_told.lock().unwrap().is_none() {
                    engine.time_out_every_get();
                    let replies = idle.lock().unwrap().replies.len();
                    *idle_told.lock().unwrap() = Some((replies, ended(&idle)));
                }
            })
        };
        let (issued, leg) = ask_running(&engine, "demo/g/a", &opts, None, Some(inside));
        assert_eq!(issued, Ok(1));
        sim.rest(&engine);
        let rid = router
            .seen(|s| s.request_ids.last().copied())
            .expect("the stand-in holds the query");
        router.send(Command::ReplyBatch(rid, "demo/g/a", 1));
        sim.reads_until(&engine, "the get to end", || ended(&leg));
        assert_eq!(
            *idle_told.lock().unwrap(),
            Some((1, true)),
            "CONTROL: a get no call of which runs is told at once"
        );
        let leg = leg.lock().unwrap();
        assert_eq!(
            leg.replies.iter().map(|reply| reply.0).collect::<Vec<_>>(),
            [ReplyKind::Put, ReplyKind::Err],
            "seed {seed:#x}: its deadline after the reply's call, once"
        );
        assert_eq!(leg.replies[1].2, b"Timeout");
    });
}

/// A get that consolidates nothing hands its replies to its callback in the order its peer sent
/// them, each once, and ends once, after the last: three replies on three keys, each handed to its
/// get by the read itself. Turned red by a reply handed out of its order, lost or handed twice, or
/// by anything handed after the end.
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
        let (issued, leg) = ask(&engine, "demo/o/**", &opts, None);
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
            sim.config().under(limits),
            Command::Answer("demo/g/**", b"r"),
        );
        for (at, key) in ["demo/g/a", "demo/g/b", "demo/g/c"].into_iter().enumerate() {
            let (issued, leg) = ask(&engine, key, &remote_get(), None);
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

/// The request ids the peer of a session of `config` reads off `gets` gets asked one after another,
/// each answered once and ended before the next.
#[cfg(all(
    feature = "push",
    feature = "handshake-offer",
    feature = "negotiated-axes"
))]
pub(super) fn answered_ids(
    sim: &Sim,
    config: crate::tests::Stated,
    gets: usize,
) -> Vec<wz_session_core::wire_id::RequestId> {
    let (router, engine) = opened(sim, config, Command::Answer("demo/g/**", b"r"));
    for at in 0..gets {
        let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(issued, Ok(1), "get {at} is asked");
        sim.reads_until(&engine, "the get to end", || ended(&leg));
        assert_eq!(leg.lock().unwrap().replies.len(), 1, "get {at} is answered");
    }
    router.seen(|seen| seen.request_ids.clone())
}

/// The gets one row serves and three more: past the last its handle's 16-bit generation names.
const PAST_A_ROWS_NAMES: usize = (u16::MAX as usize) + 4;

/// Ask `PAST_A_ROWS_NAMES` gets one after another of a session of `config`, each answered once
/// before the next is asked.
fn each_get_is_answered_past_a_rows_names(sim: &Sim, config: crate::tests::Stated) {
    let (router, engine) = opened(sim, config, Command::Answer("demo/g/**", b"r"));
    for at in 0..PAST_A_ROWS_NAMES {
        let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(issued, Ok(1), "get {at} is asked");
        sim.reads_until(&engine, "the get to end", || ended(&leg));
        assert_eq!(leg.lock().unwrap().replies.len(), 1, "get {at} is answered");
    }
    assert_eq!(router.seen(|s| s.queries), PAST_A_ROWS_NAMES);
}

/// A session asks as many gets as its program does, however many its rows have served: each is
/// answered once, the last its row's handle names apart from its first and those after it as any
/// other. Turned red by a get told ended by an id its row served before.
#[test]
fn a_get_is_answered_past_the_last_name_of_its_row() {
    let sim = Sim::new(1);
    each_get_is_answered_past_a_rows_names(&sim, sim.config());
}

/// The same in a session whose table of gets has one row. Turned red by a row that serves no more
/// once its handle's names are spent.
#[test]
fn the_one_row_of_a_table_of_gets_is_answered_past_its_last_name() {
    let sim = Sim::new(1);
    let limits = super::entity_tables::lowered(|l| l.select_max_pending_queries(Quota::at_most(1)));
    each_get_is_answered_past_a_rows_names(&sim, sim.config().under(limits));
}

/// A query whose link agreed on request ids of `code`'s size ends at its deadline unanswered, and
/// `ids` more, one for each id of the size, are each ended by a Final of their own; the answer to the
/// first comes only then. No get is handed it, and its Final gives its id back.
fn a_late_answer_reaches_no_later_get(sim: &Sim, code: u8, ids: usize) {
    let router = sim.stand_in_with_ids(code);
    let engine = sim.open(sim.config());
    settle(sim, &router, &engine, Command::Silence);
    let asked = || {
        let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(issued, Ok(1));
        sim.rest(&engine);
        let rid = router
            .seen(|seen| seen.request_ids.last().copied())
            .expect("the stand-in holds the query");
        (leg, rid)
    };
    let answered = |late: Option<u32>| {
        let (leg, rid) = asked();
        if let Some(late) = late {
            router.send(Command::ReplyBatch(late, "demo/g/a", 1));
        }
        router.send(Command::EndReplies(rid));
        sim.reads_until(&engine, "the get to end", || ended(&leg));
        let replies = leg.lock().unwrap().replies.len();
        (replies, rid)
    };
    let (first, unanswered) = asked();
    engine.time_out_every_get();
    assert!(ended(&first), "CONTROL: its deadline ended it");
    for at in 1..ids {
        assert_ne!(answered(None).1, unanswered, "get {at}");
    }
    assert_eq!(
        answered(Some(unanswered)).0,
        0,
        "the value of a query that ended {ids} gets ago"
    );
    router.send(Command::EndReplies(unanswered));
    sim.rest(&engine);
    assert!(
        (0..ids).any(|_| answered(None).1 == unanswered),
        "its Final came, so its id is asked under again"
    );
}

/// Turned red by an id asked under again while its answer may still come
/// (`SessionTables::reserve_get`): the 255th get after the one that timed out carries its id, and
/// is handed its value.
#[test]
fn a_late_answer_reaches_no_get_asked_under_eight_bit_ids_after_it() {
    each_seed(|seed| a_late_answer_reaches_no_later_get(&Sim::new(seed), 0, 0xFF));
}

/// The same of ids of sixteen bits, whose 65,280th get after it carries its id.
#[test]
fn a_late_answer_reaches_no_get_asked_under_sixteen_bit_ids_after_it() {
    a_late_answer_reaches_no_later_get(&Sim::new(1), 1, 0xFF00);
}

/// Over a link that agreed on request ids of eight bits, a get asked while 255 before it are owed
/// their Finals is refused as one past the session's pending gets is, though each of the 255 ended at
/// its deadline and holds no row; one Final, or the end of the link, has a get asked again. Turned red
/// by an id asked under while it is owed a Final, or by a refusal named otherwise than a full table's.
#[test]
fn a_get_past_the_eight_bit_ids_owed_a_final_is_refused_as_past_the_limit() {
    const IDS: usize = 0xFF;
    each_seed(|seed| {
        for link_goes in [false, true] {
            let sim = Sim::new(seed);
            let router = sim.stand_in_with_ids(0);
            let engine = sim.open(sim.config().with(|config| CoopConfig {
                redial_ms: core::num::NonZeroU64::new(50),
                ..config
            }));
            settle(&sim, &router, &engine, Command::Silence);
            let issued = || ask(&engine, "demo/g/a", &remote_get(), None).0;
            for at in 0..IDS {
                assert_eq!(issued(), Ok(1), "CONTROL: get {at}");
                sim.rest(&engine);
                engine.time_out_every_get();
            }
            assert_eq!(issued(), Err(Refusal::TableFull));
            let owed = router.seen(|seen| seen.request_ids.clone());
            assert_eq!(owed.len(), IDS, "the refused one was sent nothing");
            if link_goes {
                router.send(Command::Close);
                drop(router);
                let _router = sim.stand_in_with_ids(0);
                sim.reads_until(&engine, "the next link", || issued() == Ok(1));
            } else {
                router.send(Command::EndReplies(owed[0]));
                sim.rest(&engine);
                assert_eq!(issued(), Ok(1), "a Final came");
            }
        }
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
        let (issued, leg) = ask(&engine, "demo/g/a", &opts, None);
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

/// A node that holds a query tells its timeout once its own deadline for the query passed, which
/// comes no earlier than the get's, and the get its deadline ended takes that telling as no reply:
/// one get, one timeout. The get is asked between two milliseconds of the session's clock, and the
/// stand-in that holds its query tells the query's timeout at the get's deadline to the
/// microsecond, with no Final after it, as a node whose Final is still to come. The CONTROL is the
/// get a microsecond before that instant: open and handed nothing. Turned red by a deadline that
/// ends past the instant its timeout does (`leg_deadline_us` rounding up to the millisecond): the
/// get takes the node's timeout as a reply, then tells its own.
#[test]
fn a_get_tells_one_timeout_where_a_node_tells_its_own_at_the_deadline() {
    const TIMEOUT_MS: u32 = 300;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Silence);
        sim.advance_us(1_500 - sim.clock().now_us() % 1_000);
        let asked = sim.clock().now_us();
        assert_eq!(
            asked % 1_000,
            500,
            "CONTROL: asked between two milliseconds"
        );
        let mut opts = remote_get();
        opts.timeout_ms = TIMEOUT_MS;
        let (issued, leg) = ask(&engine, "demo/g/held", &opts, None);
        assert_eq!(issued, Ok(1));
        sim.rest(&engine);
        let rid = router
            .seen(|s| s.request_ids.last().copied())
            .expect("the stand-in holds the query");
        let deadline = asked + u64::from(TIMEOUT_MS) * 1_000;
        sim.advance_us(deadline - 1 - sim.clock().now_us());
        sim.rest(&engine);
        assert!(
            !ended(&leg) && leg.lock().unwrap().replies.is_empty(),
            "CONTROL: open and handed nothing a microsecond before its deadline"
        );
        sim.advance_us(1);
        router.send(Command::TellTimeout(rid));
        sim.rest(&engine);
        sim.advance_ms(10);
        sim.rest(&engine);
        assert!(ended(&leg), "the get outlived its deadline");
        let replies = leg.lock().unwrap().replies.clone();
        assert_eq!(replies.len(), 1, "one timeout: {replies:?}");
        assert_eq!(replies[0].0, ReplyKind::Err);
        assert_eq!(replies[0].2, b"Timeout");
    });
}

/// The get of [`a_get_tells_one_timeout_where_a_node_tells_its_own_at_the_deadline`] where its
/// deadline passes after the step that reads the telling read the clock: one frame carries the
/// tellings of two queries, and the callback of the first moves the clock to the second's deadline.
/// The CONTROL is the second get a microsecond before that instant, open and handed nothing, and
/// the first's one reply, from whose callback the clock moved. Turned red by an error admitted by
/// the step's own reading of the clock (`DirectSink::end_due_gets`): the get takes the node's
/// timeout as a reply, then tells its own.
#[test]
fn a_get_tells_one_timeout_where_its_deadline_passes_within_the_step_that_reads_the_nodes() {
    const TIMEOUT_MS: u32 = 300;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Silence);
        let mut opts = remote_get();
        opts.timeout_ms = 60_000;
        let inside: Inside = {
            let clock = sim.clock();
            Arc::new(move || {
                clock.0.fetch_add(1, Ordering::SeqCst);
            })
        };
        let (issued, first) = ask_running(&engine, "demo/g/first", &opts, None, Some(inside));
        assert_eq!(issued, Ok(1));
        opts.timeout_ms = TIMEOUT_MS;
        let asked = sim.clock().now_us();
        let (issued, second) = ask(&engine, "demo/g/second", &opts, None);
        assert_eq!(issued, Ok(1));
        sim.rest(&engine);
        let held = router.seen(|s| s.request_ids.clone());
        let [.., one, two] = held[..] else {
            panic!("the stand-in holds both queries: {held:?}");
        };
        sim.advance_us(asked + u64::from(TIMEOUT_MS) * 1_000 - 1 - sim.clock().now_us());
        sim.rest(&engine);
        assert!(
            !ended(&second) && second.lock().unwrap().replies.is_empty(),
            "CONTROL: open and handed nothing a microsecond before its deadline"
        );
        router.send(Command::TellTimeouts(one, two));
        sim.rest(&engine);
        sim.advance_ms(10);
        sim.rest(&engine);
        assert_eq!(
            first.lock().unwrap().replies.len(),
            1,
            "CONTROL: the first get heard its node"
        );
        assert!(ended(&second), "the get outlived its deadline");
        let replies = second.lock().unwrap().replies.clone();
        assert_eq!(replies.len(), 1, "one timeout: {replies:?}");
        assert_eq!(replies[0].0, ReplyKind::Err);
        assert_eq!(replies[0].2, b"Timeout");
    });
}

/// A burst of replies read in one frame reads the session's clock only as the reads that hand it
/// out do: the deadline each reply is admitted by is read off the step's own reading. Turned red
/// by a reply that reads the clock for itself (`DirectSink::end_due_gets`). The CONTROLs: every
/// reply of the burst is handed out, and the burst holds more of them than its reads may read the
/// clock.
#[test]
fn a_reply_reads_no_clock() {
    const BURST: u8 = 32;
    // A read's wait, its quiet pass and its look at the face's life.
    const READINGS_A_READ: usize = 3;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Silence);
        let opts =
            remote_get().with_consolidation(wz_session_core::query_mode::ConsolidationMode::None);
        let (issued, leg) = ask(&engine, "demo/g/burst", &opts, None);
        assert_eq!(issued, Ok(1));
        sim.rest(&engine);
        let rid = router
            .seen(|s| s.request_ids.last().copied())
            .expect("the stand-in holds the query");
        let clock_before = engine.clock_reads();
        router.send(Command::ReplyBatch(rid, "demo/g/burst", BURST));
        let reads = sim.reads_until(&engine, "the burst", || {
            leg.lock().unwrap().replies.len() >= usize::from(BURST)
        });
        assert_eq!(
            leg.lock().unwrap().replies.len(),
            usize::from(BURST),
            "CONTROL: every reply of the burst was handed out once"
        );
        assert!(
            reads * READINGS_A_READ < usize::from(BURST),
            "CONTROL: {reads} reads for a burst of {BURST} replies"
        );
        let clocks = engine.clock_reads() - clock_before;
        assert!(
            clocks <= reads * READINGS_A_READ,
            "{clocks} readings of the session's clock for {reads} reads of {BURST} replies"
        );
    });
}

/// A get's end at its deadline is called by the read whose look swept the deadline, once that look
/// let the session's lock go: the timeout reply finds the session free. The CONTROL is the get
/// halfway, open and handed nothing. Turned red by a sweep that calls the end under the session's
/// lock, or leaves it to a hand-out after the read, which no form has: the get never ends.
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
        let (issued, leg) = ask_running(&engine, "demo/g/timer", &opts, None, Some(inside));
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

/// A get of a session whose `get-tells-cut-short` is off, as zenoh-pico's is, ends at its deadline
/// with the drop of its callback alone: no reply, the timeout's included. The CONTROL is the leg
/// halfway, still open, and the query, which went out; the same get under the default is
/// `a_get_nobody_answers_ends_at_its_deadline`. Turned red by the hand-out telling an ended get's
/// timeout without reading the session's policy, or by its beginning a call for a timeout it does
/// not hand, which holds the retired row and its callback for good.
#[test]
fn a_get_told_silently_ends_at_its_deadline_with_no_reply() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let config = sim.config();
        let policy = telling_no_cut(&config);
        let engine = sim.open_under(config, policy);
        settle(&sim, &router, &engine, Command::Silence);
        let mut opts = remote_get();
        opts.timeout_ms = 300;
        let asked = sim.clock().now_us();
        let (issued, leg) = ask(&engine, "demo/g/silent", &opts, None);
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

/// A read's wait ends at a get's deadline to the microsecond: asked off a millisecond of the
/// session's clock, the wait the read asks is the deadline less the clock, not rounded up to the
/// next millisecond on its way to the links. The CONTROL is the leg held. Turned red by a bound
/// carried in milliseconds between the session's dues and the faces' wait (`wait_until`).
#[test]
fn a_reads_wait_ends_at_a_gets_deadline_to_the_microsecond() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(
            &sim,
            sim.config().with(|config| CoopConfig {
                idle_wait_ms: 2_000,
                ..config
            }),
            Command::Silence,
        );
        let off_a_millisecond = 1_000 - sim.clock().now_us() % 1_000 + 300;
        sim.advance_us(off_a_millisecond);
        let asked_us = sim.clock().now_us();
        assert_eq!(asked_us % 1_000, 300, "CONTROL: asked off a millisecond");
        let mut get = remote_get();
        get.timeout_ms = 50;
        let (issued, leg) = ask(&engine, "demo/g/exact", &get, None);
        assert_eq!(issued, Ok(1), "CONTROL: the leg held");
        let deadline_us = asked_us + 50_000;
        sim.take_waits();
        let now_us = sim.clock().now_us();
        let _ = SessionDrive::read(&*engine, false);
        let waits = sim.take_waits();
        assert_eq!(
            waits.first().copied(),
            Some(deadline_us - now_us),
            "the read waits to the deadline: {waits:?}"
        );
        assert!(!ended(&leg), "open before its deadline");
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
            sim.config().with(|config| CoopConfig {
                idle_wait_ms: 2_000,
                ..config
            }),
            Command::Silence,
        );
        assert_eq!(
            engine.get_wait_ms(),
            None,
            "CONTROL: no get bounds a read's wait"
        );
        let mut later = remote_get();
        later.timeout_ms = 4_000;
        let (issued, later_leg) = ask(&engine, "demo/g/later", &later, None);
        assert_eq!(issued, Ok(1));
        let mut sooner = remote_get();
        sooner.timeout_ms = 200;
        let (issued, leg) = ask(&engine, "demo/g/sooner", &sooner, None);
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
            waits.first().is_some_and(|&first| first <= 201_000),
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
/// left owed. Turned red by a leg held as a write of the face's tables (`registry::GetColumn`),
/// which owes the bookkeeping at the face's next look, once a get.
#[test]
fn a_run_of_answered_gets_runs_no_bookkeeping() {
    const GETS: usize = 20;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Answer("demo/g/**", b"r"));
        let (issued, first) = ask(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(issued, Ok(1), "CONTROL: one leg, the link's peer");
        sim.reads_until(&engine, "the first get to end", || ended(&first));
        sim.rest(&engine);
        let before = engine.services();
        for n in 0..GETS {
            let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), None);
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
        let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), under(&token));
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
        let (issued, cancelled) = ask(&engine, "demo/g/a", &remote_get(), under(&token));
        assert_eq!(issued, Ok(1));
        token.cancel();
        assert!(
            ended(&cancelled),
            "cancel returns once the callback is dropped"
        );
        // The answer the router sent to the cancelled get is read with the later get's.
        let (issued, later) = ask(&engine, "demo/g/b", &remote_get(), None);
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

/// One token cancels each get registered on it, each link naming its own get's row, and no get of
/// another token: two gets under one token both end with its cancel, and a third under another
/// token stands until that token's. The CONTROL is the third get, open after the first cancel.
/// Turned red by a link that names a row other than its own get's (`Session::issue_order`),
/// which leaves one of the token's gets open or ends the other token's.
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
            let (issued, leg) = ask(&engine, key, &remote_get(), under(on));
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

/// One token reaches the gets of two sessions, each link naming its get by its own session: the
/// cancel ends both gets, which lie in the same row of their sessions' tables. The CONTROL is a
/// get of the second session under no token, open after the cancel. Turned red by a link that
/// names a session other than the one its get was asked of (`Session::issue_order`), which leaves
/// one of the two gets open.
#[test]
fn a_token_over_two_sessions_ends_the_get_of_each() {
    each_seed(|seed| {
        let (here, there) = (Sim::new(seed), Sim::new(seed));
        let (_router, first) = opened(&here, here.config(), Command::Silence);
        let (_other_router, second) = opened(&there, there.config(), Command::Silence);
        let token = CancellationToken::new().expect("a token place is free");
        let (issued, of_first) = ask(&first, "demo/g/a", &remote_get(), under(&token));
        assert_eq!(issued, Ok(1));
        let (issued, of_second) = ask(&second, "demo/g/a", &remote_get(), under(&token));
        assert_eq!(issued, Ok(1));
        let (issued, untold) = ask(&second, "demo/g/b", &remote_get(), None);
        assert_eq!(issued, Ok(1));
        token.cancel();
        assert!(ended(&of_first), "the first session's get");
        assert!(ended(&of_second), "the second session's get");
        assert!(!ended(&untold), "CONTROL: a get under no token stands");
        assert_eq!(token.active(), 0);
    });
}

/// A get asked under a token cancelled already is refused as cancelled within the call,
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
        let (issued, refused) = ask(&engine, "demo/g/a", &remote_get(), under(&token));
        assert_eq!(issued, Err(Refusal::Cancelled));
        assert!(
            ended(&refused),
            "the refused get's callback is dropped within the call"
        );
        assert_eq!(refused.lock().unwrap().minted, 1);
        let (issued, later) = ask(&engine, "demo/g/b", &remote_get(), None);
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

/// A get asked under a token is registered on it by the engine, its link in the get's row, so the
/// token's cancel ends it with no step, and returns only once its callback is dropped: nothing is
/// handed after. Turned red by an engine that drops the get's token (the get stands past the
/// cancel, or the token counts no link while the get stands).
#[test]
fn a_get_under_a_token_is_ended_by_its_cancel_through_the_fan_in_its_row() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let token = CancellationToken::new().expect("a token place is free");
        let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), under(&token));
        assert_eq!(issued, Ok(1));
        assert_eq!(
            token.active(),
            1,
            "the get's link is registered while it stands"
        );
        assert!(!ended(&leg), "CONTROL: open before the cancel");
        token.cancel();
        let leg = leg.lock().unwrap();
        assert!(leg.ended, "cancel returns once the callback is dropped");
        assert!(leg.replies.is_empty(), "{:?}", leg.replies);
        assert_eq!(token.active(), 0);
    });
}

/// A get under a token that its answer ended takes its link off the token as its row is retired,
/// before the row leaves its slot: the token counts it until the row is let go of, and a later
/// get under the same token, whose row may take the same slot, is the one its cancel ends. Turned
/// red by a retirement that leaves the link listed where the row lay (the later cancel walks a
/// list through the slot the later get's row took and never ends, or reaches what is no longer
/// a link).
#[test]
fn a_get_under_a_token_ended_by_its_answer_leaves_the_token_its_later_gets_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Answer("demo/g/**", b"r"));
        let token = CancellationToken::new().expect("a token place is free");
        let (issued, answered) = ask(&engine, "demo/g/a", &remote_get(), under(&token));
        assert_eq!(issued, Ok(1));
        sim.reads_until(&engine, "the answered get to end", || ended(&answered));
        assert_eq!(
            answered.lock().unwrap().replies,
            vec![(ReplyKind::Put, "demo/g/a".to_owned(), b"r".to_vec())]
        );
        assert_eq!(
            token.active(),
            0,
            "the link went with the answered get's row"
        );
        let (issued, later) = ask(&engine, "demo/g/b", &remote_get(), under(&token));
        assert_eq!(issued, Ok(1));
        assert_eq!(
            token.active(),
            1,
            "CONTROL: the later get's link is registered"
        );
        token.cancel();
        assert!(ended(&later), "the cancel ended the later get");
        assert!(later.lock().unwrap().replies.is_empty());
        assert_eq!(token.active(), 0);
    });
}

/// A cancel told again for a get its token cancelled already, as a cancel that took the get's link
/// off its token as the row was retired tells it, ends nothing: not the get, twice, and not a later
/// get that took the same row, whose generation tells the two apart; the later get's own row word
/// ends it. The CONTROL is the later get's request id, the first's row at its next generation.
/// Turned red by an engine cancel that ends a row by its slot alone (the later get ends at the
/// stale cancel), or that ends a retired get again.
#[test]
fn a_cancel_told_again_ends_no_later_get_of_the_same_row() {
    use wz_capi_port::cancellation::{FanCanceller, FanKey};
    use wz_session_core::wire_id::request_word;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Silence);
        let token = CancellationToken::new().expect("a token place is free");
        let (issued, first) = ask(&engine, "demo/g/a", &remote_get(), under(&token));
        assert_eq!(issued, Ok(1));
        sim.rest(&engine);
        let first_word = request_word(
            router
                .seen(|s| s.request_ids.last().copied())
                .expect("the first get's query"),
        );
        token.cancel();
        token.cancel();
        assert!(ended(&first), "the first cancel ended the get");
        let (issued, later) = ask(&engine, "demo/g/b", &remote_get(), None);
        assert_eq!(issued, Ok(1));
        sim.rest(&engine);
        let later_word = request_word(
            router
                .seen(|s| s.request_ids.last().copied())
                .expect("the later get's query"),
        );
        assert_eq!(
            (later_word & 0xffff, later_word >> 16),
            (first_word & 0xffff, (first_word >> 16) + 1),
            "CONTROL: the later get took the first's row at its next generation"
        );
        let canceller: &dyn FanCanceller = &*engine;
        canceller.cancel_fan(FanKey::of_row(u64::from(first_word)));
        canceller.cancel_fan(FanKey::of_row(u64::from(first_word)));
        assert!(!ended(&later), "the later get of the same row stands");
        canceller.cancel_fan(FanKey::of_row(u64::from(later_word)));
        assert!(ended(&later), "its own row word ends it");
        assert!(later.lock().unwrap().replies.is_empty());
    });
}

/// The gets one owner asked ([`ReplyCallback::of_owner`]): the tag each handed back at its end.
#[derive(Default)]
struct Owner {
    ended: Mutex<Vec<u64>>,
}

/// An owner's get's call: the test reads no reply of it.
pub(super) unsafe fn owner_reply(_owner: *mut core::ffi::c_void, _reply: &ReplyRef<'_>) {}

/// An owner's get's end: its tag kept on the owner.
unsafe fn owner_end(
    owner: *mut core::ffi::c_void,
    tag: u64,
    _end: wz_capi_port::GetOutcome,
    _: wz_capi_port::LegsLeft<'_>,
) {
    // SAFETY: the owner is an `Owner` the test leaked.
    unsafe { &*owner.cast::<Owner>() }
        .ended
        .lock()
        .unwrap()
        .push(tag);
}

/// Ask a get on `keyexpr` of `owner`'s, tagged `tag`.
fn ask_of<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &Session<L, C>,
    keyexpr: &str,
    owner: &'static Owner,
    tag: u64,
) -> Result<usize, Refusal> {
    ask_of_under(engine, keyexpr, owner, tag, None)
}

/// [`ask_of`], under `token` too where there is one.
fn ask_of_under<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &Session<L, C>,
    keyexpr: &str,
    owner: &'static Owner,
    tag: u64,
    token: Option<TokenRef>,
) -> Result<usize, Refusal> {
    let name = wz_capi_port::GetsOwner::of_place(owner);
    ask_named_under(engine, keyexpr, owner, tag, name, &remote_get(), token)
}

/// [`ask_of`] under the owner's name `name`, as `options` state the get.
fn ask_named<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &Session<L, C>,
    keyexpr: &str,
    owner: &'static Owner,
    tag: u64,
    name: wz_capi_port::GetsOwner,
    options: &QueryOptions,
) -> Result<usize, Refusal> {
    ask_named_under(engine, keyexpr, owner, tag, name, options, None)
}

/// [`ask_named`], under `token` too where there is one.
fn ask_named_under<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &Session<L, C>,
    keyexpr: &str,
    owner: &'static Owner,
    tag: u64,
    name: wz_capi_port::GetsOwner,
    options: &QueryOptions,
    token: Option<TokenRef>,
) -> Result<usize, Refusal> {
    let owner = core::ptr::from_ref(owner)
        .cast_mut()
        .cast::<core::ffi::c_void>();
    // SAFETY: the owner stands for the process, and neither function holds a lock the engine does.
    let callback = unsafe { ReplyCallback::of_owner(owner_reply, owner, tag, owner_end) };
    let query = wz_session_core::query_parts::QueryAsk {
        owner: Some(name),
        ..options.ask()
    };
    engine.issue_get(
        &wz_capi_port::GetOrder::plain(
            keyexpr,
            &WireKey::literal(),
            wz_capi_port::GetOf::Query(query),
        ),
        token,
        callback,
    )
}

/// A querier asks no more gets at once than `QUERIER_MAX_PENDING_QUERIES` admits, whichever way its
/// ABI names it: the next is refused with nothing sent, and another querier, and an owner that is
/// no querier, ask as if it were not there. Each end of a get gives its place back: a cancel, and
/// a deadline. The CONTROL is the same gets under the limit as the build leaves it, all taken.
/// Turned red by an issue that counts no querier's gets (`SessionTables::standing_gets_of` in
/// `Session::issue_order`), one that counts every get of the session, or one that counts a get that
/// ended.
#[test]
fn a_querier_past_its_bound_is_refused_alone_until_a_get_of_it_ends() {
    use wz_capi_port::GetsOwner;
    use wz_session_core::limit_binding::Quota;
    const TIMEOUT_MS: u32 = 50;
    for bound in [Some(2), None] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let config = match bound {
                Some(most) => sim.config().under(super::entity_tables::lowered(|limits| {
                    limits.select_querier_max_pending_queries(Quota::at_most(most))
                })),
                None => sim.config(),
            };
            let (router, engine) = opened(&sim, config, Command::Silence);
            let owners: [&'static Owner; 3] = core::array::from_fn(|_| &*Box::leak(Box::default()));
            let [one, other, column] = owners;
            let asked = |owner, name| {
                ask_named(&engine, "demo/g/a", owner, 1, name, &remote_get()).map_err(|_| ())
            };
            let refused = if bound.is_some() { Err(()) } else { Ok(1) };
            for name in [GetsOwner::of_querier(one), GetsOwner::of_filter(9)] {
                assert_eq!([asked(one, name), asked(one, name)], [Ok(1); 2]);
                sim.rest(&engine);
                let sent = router.seen(|s| s.queries);
                assert_eq!(asked(one, name), refused, "the third of {name:?}");
                sim.rest(&engine);
                assert_eq!(
                    router.seen(|s| s.queries) - sent,
                    usize::from(bound.is_none()),
                    "a refused get asks nobody"
                );
                wz_capi_port::SessionApi::cancel_gets_of(&*engine, name, true);
                assert_eq!(asked(one, name), Ok(1), "a cancel gives the places back");
            }
            let place = GetsOwner::of_place(column);
            assert_eq!([(); 3].map(|()| asked(column, place)), [Ok(1); 3]);
            let other_name = GetsOwner::of_querier(other);
            let mut timed = remote_get();
            timed.timeout_ms = TIMEOUT_MS;
            for _ in 0..2 {
                let issued = ask_named(&engine, "demo/g/a", other, 2, other_name, &timed);
                assert_eq!(issued, Ok(1), "a querier of its own");
            }
            assert_eq!(asked(other, other_name), refused);
            sim.advance_ms(u64::from(TIMEOUT_MS) + 10);
            sim.rest(&engine);
            let timed_out = other
                .ended
                .lock()
                .unwrap()
                .iter()
                .filter(|tag| **tag == 2)
                .count();
            assert_eq!(timed_out, 2, "CONTROL: both met their deadline");
            assert_eq!(
                asked(other, other_name),
                Ok(1),
                "a deadline gives a place back"
            );
        });
    }
}

/// A querier's get that ends by its final gives its place back, with no deadline met and nothing
/// cancelled: at a bound of one, the second get is refused while the first stands and taken once the
/// final came. Turned red by a place that goes back at a deadline or a cancel alone.
#[test]
fn a_queriers_get_that_ends_by_its_final_gives_its_place_back() {
    use wz_capi_port::GetsOwner;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let config = sim.config().under(super::entity_tables::lowered(|limits| {
            limits.select_querier_max_pending_queries(Quota::at_most(1))
        }));
        let (_router, engine) = opened(&sim, config, Command::Answer("demo/g/**", b"r"));
        let one: &'static Owner = Box::leak(Box::default());
        let name = GetsOwner::of_querier(one);
        let ask =
            |tag| ask_named(&engine, "demo/g/a", one, tag, name, &remote_get()).map_err(|_| ());
        assert_eq!(ask(1), Ok(1));
        assert_eq!(ask(2), Err(()), "CONTROL: the first get stands");
        let ended = || one.ended.lock().unwrap().clone();
        assert_eq!(
            ended(),
            [2],
            "a refused get's callback is let go of at once"
        );
        sim.rest(&engine);
        assert_eq!(ended(), [2, 1], "the final ended the first");
        assert_eq!(ask(3), Ok(1), "a final gives the place back");
    });
}

/// The cancellation of one owner's gets ends each of them once, handing back its tag, and no get
/// of another owner: two gets of one owner both end with the walk, and a third of another owner
/// stands until its own owner's. The CONTROL is the third get, open after the first walk. Turned
/// red by a walk that picks no row by its owner (`GetsPicked::Owner`), which ends the other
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
        wz_capi_port::SessionApi::cancel_gets_of(
            &*engine,
            wz_capi_port::GetsOwner::of_place(first),
            true,
        );
        let mut ended = first.ended.lock().unwrap().clone();
        ended.sort_unstable();
        assert_eq!(ended, [1, 2], "each of the owner's gets ended once");
        assert!(
            second.ended.lock().unwrap().is_empty(),
            "CONTROL: the other owner's get stands"
        );
        wz_capi_port::SessionApi::cancel_gets_of(
            &*engine,
            wz_capi_port::GetsOwner::of_place(second),
            true,
        );
        assert_eq!(
            *second.ended.lock().unwrap(),
            [3],
            "its own owner's walk ends it"
        );
    });
}

/// An owner's get asked under a program's token too, as a querier's get with a token is, ends by
/// whichever cancels first, once, and the other then finds nothing of it. The CONTROL is the get
/// of the owner's the token does not hold, open after the token's cancel. Turned red by an owner's
/// get under a token whose row names no owner (`GetsPicked::Owner` passes it over), or by one its
/// token does not hold.
#[test]
fn an_owners_get_under_a_token_ends_by_either_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let owner: &'static Owner = Box::leak(Box::default());
        let (first, second) = (
            CancellationToken::new().expect("a token place is free"),
            CancellationToken::new().expect("a token place is free"),
        );
        let ended = || owner.ended.lock().unwrap().clone();
        for (key, tag, token) in [("demo/g/a", 1, &first), ("demo/g/b", 2, &second)] {
            assert_eq!(ask_of_under(&engine, key, owner, tag, under(token)), Ok(1));
        }
        first.cancel();
        assert_eq!(
            ended(),
            [1],
            "the token ended its get, and CONTROL: no other"
        );
        wz_capi_port::SessionApi::cancel_gets_of(
            &*engine,
            wz_capi_port::GetsOwner::of_place(owner),
            true,
        );
        assert_eq!(ended(), [1, 2], "the owner the other");
        assert_eq!(second.active(), 0, "whose link left its token");
        second.cancel();
        assert_eq!(ended(), [1, 2], "each once");
    });
}

/// A cancellation ends each get it picks in a take of the session of its own and finds the next get
/// in that same take: a token's one get in one take, and an owner's two gets in two, with no take
/// after the last only to find no get left. The CONTROL is each get's end. Turned red by a walk of
/// the gets to end that takes the session once more after the last (`Session::retire_gets_by`).
#[test]
fn a_cancellation_takes_the_session_once_for_each_get_it_ends() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let takes = || engine.takes.core.load(Ordering::SeqCst);
        let token = CancellationToken::new().expect("a token place is free");
        let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), under(&token));
        assert_eq!(issued, Ok(1));
        let before = takes();
        token.cancel();
        assert!(ended(&leg), "CONTROL: the token's get ended");
        assert_eq!(takes() - before, 1, "one take for the token's one get");
        let owner: &'static Owner = Box::leak(Box::default());
        for (key, tag) in [("demo/g/b", 1), ("demo/g/c", 2)] {
            assert_eq!(ask_of(&engine, key, owner, tag), Ok(1));
        }
        let before = takes();
        wz_capi_port::SessionApi::cancel_gets_of(
            &*engine,
            wz_capi_port::GetsOwner::of_place(owner),
            true,
        );
        assert_eq!(
            owner.ended.lock().unwrap().len(),
            2,
            "CONTROL: both of the owner's gets ended"
        );
        assert_eq!(takes() - before, 2, "one take for each of the owner's gets");
    });
}

/// The close ends the gets of every owner, each once, by the walk an owner's cancellation ends
/// its own by, and a cancellation after the close finds none of them left. The CONTROL is each
/// owner's get before the close, standing. Turned red by a close whose walk picks gets by an
/// owner (`GetsPicked::Each` in `Session::retire_gets_by`), or one made under the hold an
/// owner's cancellation takes, which finds nothing once the close let go of the session: either
/// leaves the gets standing and their tags unhanded.
#[test]
fn the_close_ends_every_owners_gets_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let first: &'static Owner = Box::leak(Box::default());
        let second: &'static Owner = Box::leak(Box::default());
        for (key, owner, tag) in [("demo/g/a", first, 1), ("demo/g/b", second, 2)] {
            assert_eq!(ask_of(&engine, key, owner, tag), Ok(1));
        }
        for owner in [first, second] {
            assert!(
                owner.ended.lock().unwrap().is_empty(),
                "CONTROL: each get stands before the close"
            );
        }
        SessionDrive::close(&*engine);
        assert_eq!(*first.ended.lock().unwrap(), [1], "the close ends it once");
        assert_eq!(*second.ended.lock().unwrap(), [2], "and the other owner's");
        wz_capi_port::SessionApi::cancel_gets_of(
            &*engine,
            wz_capi_port::GetsOwner::of_place(first),
            true,
        );
        assert_eq!(
            *first.ended.lock().unwrap(),
            [1],
            "a cancellation after the close ends nothing again"
        );
    });
}

/// A close that waits for the session's gets closes nothing while one stands and closes once it
/// ended; a get asked once a close marked the session closing, before the close let it go, is
/// refused under the hold every get begins in. The CONTROL is the get asked before the mark,
/// standing. Turned red by a reading of what the session owes that passes over a standing get
/// (`Session::owes_the_program`), or a get that reads the mark only before its hold
/// (`Session::issue_order`).
#[test]
fn a_close_that_waits_for_the_gets_closes_once_none_stands() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let owner: &'static Owner = Box::leak(Box::default());
        assert_eq!(
            ask_of(&engine, "demo/g/settled", owner, 1),
            Ok(1),
            "CONTROL: seed {seed:#x}: the get stands"
        );
        assert!(!engine.is_settled(), "the standing get is owed its end");
        assert_eq!(engine.close_if_settled(), Err(CloseUnsettled));
        assert!(!SessionDrive::is_closed(&*engine), "nothing closed");
        assert!(owner.ended.lock().unwrap().is_empty(), "the get stands on");
        wz_capi_port::SessionApi::cancel_gets_of(
            &*engine,
            wz_capi_port::GetsOwner::of_place(owner),
            true,
        );
        assert_eq!(
            *owner.ended.lock().unwrap(),
            [1],
            "the cancellation ended it"
        );
        assert!(engine.is_settled(), "nothing owed once it ended");
        engine.mark_closing();
        assert_eq!(
            ask_of(&engine, "demo/g/late", owner, 2),
            Err(Refusal::Closed),
            "a get after the mark, refused under its hold"
        );
        assert_eq!(engine.close_if_settled(), Ok(()));
        assert!(SessionDrive::is_closed(&*engine), "closed once settled");
    });
}

/// A close begun with nothing closed leaves the session closing: a get asked from then on is
/// refused as on a closed session, the get asked before it stands on and is still owed, and a
/// close that waits for the gets closes once none stands. The CONTROL is the phase before the
/// mark, open. Turned red by a mark that ends the standing get or closes the session
/// (`Session::begin_closing`), or a phase that reads a closing session open (`Session::phase`).
#[cfg(feature = "session-state")]
#[test]
fn a_close_begun_refuses_new_gets_and_lets_the_standing_one_end() {
    use crate::SessionPhase;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let owner: &'static Owner = Box::leak(Box::default());
        assert_eq!(
            engine.phase(),
            SessionPhase::Open,
            "CONTROL: seed {seed:#x}: open"
        );
        assert_eq!(ask_of(&engine, "demo/g/drained", owner, 1), Ok(1));
        engine.begin_closing();
        assert_eq!(engine.phase(), SessionPhase::Closing, "seed {seed:#x}");
        assert_eq!(
            ask_of(&engine, "demo/g/late", owner, 2),
            Err(Refusal::Closed),
            "a get after the mark is refused"
        );
        assert!(!engine.is_settled(), "the get asked before stands, owed");
        assert!(
            !owner.ended.lock().unwrap().contains(&1),
            "and is not ended"
        );
        assert_eq!(engine.close_if_settled(), Err(CloseUnsettled));
        assert_eq!(
            engine.phase(),
            SessionPhase::Closing,
            "a refused close leaves it closing"
        );
        wz_capi_port::SessionApi::cancel_gets_of(
            &*engine,
            wz_capi_port::GetsOwner::of_place(owner),
            true,
        );
        let ends = |tag| {
            owner
                .ended
                .lock()
                .unwrap()
                .iter()
                .filter(|t| **t == tag)
                .count()
        };
        assert_eq!(ends(1), 1, "it ended once");
        assert_eq!(engine.close_if_settled(), Ok(()));
        assert_eq!(engine.phase(), SessionPhase::Closed, "seed {seed:#x}");
    });
}

/// A close that waits for the session's threads, refused for a get that stands, leaves the session
/// closing with no deadline set, as a close that stops at what is still owed leaves it: a get asked
/// from then on is refused, and the one asked before stands on, not ended. Once it ended, a call of
/// the close sets the deadline, has nothing to wait for and closes. The CONTROL is the get standing
/// before the close. Turned red by a refusal that leaves the session open, or one that sets the
/// deadline (`Session::hold_close`).
#[cfg(feature = "held-close")]
#[test]
fn a_close_with_a_deadline_refused_for_a_standing_get_leaves_the_session_closing() {
    use crate::{CloseRefusing, CloseWithin, HoldCloseRefused, SessionPhase};
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let owner: &'static Owner = Box::leak(Box::default());
        assert_eq!(
            ask_of(&engine, "demo/g/held", owner, 1),
            Ok(1),
            "CONTROL: seed {seed:#x}: the get stands"
        );
        assert_eq!(
            engine
                .hold_close(CloseRefusing::Unsettled, CloseWithin::Ms(50))
                .err(),
            Some(HoldCloseRefused::Unsettled),
            "seed {seed:#x}"
        );
        assert_eq!(
            engine.phase(),
            SessionPhase::Closing,
            "seed {seed:#x}: left closing"
        );
        assert!(!engine.close_held(), "seed {seed:#x}: with no deadline set");
        assert_eq!(
            ask_of(&engine, "demo/g/late", owner, 2),
            Err(Refusal::Closed),
            "a get after the mark is refused"
        );
        assert!(
            !owner.ended.lock().unwrap().contains(&1),
            "the standing get is not ended"
        );
        wz_capi_port::SessionApi::cancel_gets_of(
            &*engine,
            wz_capi_port::GetsOwner::of_place(owner),
            true,
        );
        let held = engine
            .hold_close(CloseRefusing::Unsettled, CloseWithin::Ms(50))
            .expect("nothing owed once the get ended");
        assert!(engine.close_held(), "seed {seed:#x}: the deadline set");
        assert!(held.quiet(), "a sim session has no thread to wait for");
        SessionDrive::close(&*engine);
        drop(held);
        assert_eq!(engine.phase(), SessionPhase::Closed, "seed {seed:#x}");
    });
}

/// A get its program ends itself, by its token, by its owner or by the session's close, is told by
/// the drop of its callback alone, though no Final came: a program that stopped a get knows its
/// answer is cut. The CONTROL is each get open before. Turned red by `GetFate::cut_short` reading a
/// stop as one, or by a pick's take that tells the end it wrote over.
#[test]
fn a_get_its_program_ends_is_handed_no_error() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let token = CancellationToken::new().expect("a token place is free");
        let (_, cancelled) = ask(&engine, "demo/g/a", &remote_get(), under(&token));
        let (_, closed) = ask(&engine, "demo/g/b", &remote_get(), None);
        sim.rest(&engine);
        assert!(!ended(&cancelled) && !ended(&closed), "CONTROL: open");
        token.cancel();
        assert!(ended(&cancelled) && !ended(&closed));
        SessionDrive::close(&*engine);
        assert!(ended(&closed));
        for leg in [cancelled, closed] {
            assert!(leg.lock().unwrap().replies.is_empty());
        }
    });
}

/// A get whose link goes ends with it, long before its deadline: the peer that owed its Final is
/// gone, so the loss ends its leg on the get's row, and the read that read the loss hands the end
/// out. The session dials nothing more, so that loss ends the session too, and the get's end is
/// handed out all the same, by the same read, after the one error reply that says its link ended,
/// or alone in a session that tells no cut. The CONTROL is the session, ended by the loss.
/// Turned red by a hand-out that reaches an open session alone, which leaves the end to the
/// program's close, by a loss that leaves the face's legs standing, or by one that ends the get as
/// an answer does.
#[test]
fn a_get_ends_with_its_link() {
    each_seed(|seed| {
        for tells in [true, false] {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let config = sim.config();
            let policy = if tells {
                crate::engine::resolve_policy(&config)
            } else {
                telling_no_cut(&config)
            };
            let engine = sim.open_under(config, policy);
            settle(&sim, &router, &engine, Command::Silence);
            let before = router.seen(|s| s.queries);
            let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), None);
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
            let told: &[&[u8]] = if tells { &[b"Link lost"] } else { &[] };
            assert_eq!(
                errors_after(&leg.lock().unwrap().replies),
                (0, told.to_vec()),
                "tells: {tells}"
            );
        }
    });
}

/// A get its peer answered whole is told nothing of the link that ends behind the answer, though the
/// session has read neither: the replies and the Final are read before the Close they came ahead of.
/// The CONTROLs are the get, open while its answer and the Close wait to be read, and the session,
/// ended by the loss. Turned red by a loss that marks a get no leg of which it cut.
#[test]
fn a_get_answered_whole_is_told_nothing_of_the_close_behind_its_answer() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Answer("demo/g/**", b"r"));
        let before = router.seen(|s| s.queries);
        let (issued, leg) = ask(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(issued, Ok(1));
        sim.turns_to_rest();
        assert_eq!(router.seen(|s| s.queries), before + 1, "CONTROL: asked");
        router.send(Command::Close);
        sim.turns_to_rest();
        assert!(!ended(&leg), "CONTROL: neither is read yet");
        sim.reads_until(&engine, "the session to end with its link", || {
            SessionDrive::is_closed(&*engine)
        });
        assert!(ended(&leg));
        assert_eq!(
            errors_after(&leg.lock().unwrap().replies),
            (1, Vec::new()),
            "seed {seed:#x}: its reply, and no error"
        );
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
            sim.config().with(|config| CoopConfig {
                redial_ms: core::num::NonZeroU64::new(50),
                open_timeout_ms: 300,
                ..config
            }),
            Command::Silence,
        );
        let before = router.seen(|s| s.queries);
        let mut opts = remote_get();
        opts.timeout_ms = 10_000;
        let (issued, leg) = ask(&engine, "demo/g/a", &opts, None);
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
        assert_eq!(
            errors_after(&leg.lock().unwrap().replies),
            (0, vec![&b"Link lost"[..]])
        );
    });
}

/// A get whose callback runs longer than a step of the read may ends as its peers' Finals are read, each
/// of which arrived in the frame of a reply or in one after it: nothing else comes of either peer, and no
/// deadline is near. Turned red by a step that ends behind such a call with the rest of its frame unread
/// and the face due only for new input (`Session::answers_ended`).
#[cfg(all(
    feature = "listen",
    feature = "push",
    feature = "queryable",
    feature = "threads"
))]
#[test]
fn a_get_whose_calls_are_long_ends_as_its_last_final_is_read() {
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};

    let host = |n: u8| IpAddr::V4(Ipv4Addr::new(10, 0, 0, n));
    each_seed(|seed| {
        for in_one in [[true, true], [true, false], [false, true], [false, false]] {
            let case = format!("seed {seed:#x}, {in_one:?}");
            let sim = Sim::new(seed);
            let (listener, endpoint) = super::listen::world_listening(&sim, |config| {
                config.max_faces = 2;
                config.lease_ms = 60_000;
            });
            let at: SocketAddr = endpoint
                .strip_prefix("tcp/")
                .and_then(|at| at.parse().ok())
                .expect("the endpoint names its port");
            let peers = [(3, 0xc1), (5, 0xc2)]
                .map(|(n, zid)| sim.tcp_stand_in_dialling(host(n), at, zid, WhatAmI::Peer));
            sim.turns_until("the faces", || listener.faces_up() == 2);
            for peer in &peers {
                peer.send(Command::Silence);
            }
            sim.turns_to_rest();

            let mut opts = remote_get()
                .with_consolidation(wz_session_core::query_mode::ConsolidationMode::None);
            opts.timeout_ms = 60_000;
            let clock = sim.clock();
            let inside: Inside = Arc::new(move || clock.advance_ms(20));
            let (issued, leg) = ask_running(&listener, "demo/g/*", &opts, None, Some(inside));
            assert_eq!(issued, Ok(2), "{case}");
            sim.turns_to_rest();
            for ((peer, in_one), key) in peers.iter().zip(in_one).zip(["demo/g/a", "demo/g/b"]) {
                let rid = peer
                    .seen(|s| s.request_ids.last().copied())
                    .expect("the peer holds the query");
                if in_one {
                    peer.send(Command::ReplyAndEnd(rid, key));
                } else {
                    peer.send(Command::ReplyBatch(rid, key, 1));
                    peer.send(Command::EndReplies(rid));
                }
            }
            sim.turns_to_rest();
            assert_eq!(leg.lock().unwrap().replies.len(), 2, "{case}");
            assert!(ended(&leg), "{case}: every Final arrived");
        }
    });
}

/// A third node's value is heard within a round of the links while the calls of a get that two peers
/// flood each take longer than a step's may: one call of each peer's, the clock moving in the calls
/// alone. The get lasts past many looks at the session's own entries. Turned red by a step that hands
/// every answer of a batch however long their calls take (`left::CALLS_US`), and by a pass behind such
/// a look that passes over a link whose input its socket alone holds (`SessionWaits::ASIDE`).
#[cfg(all(
    feature = "listen",
    feature = "push",
    feature = "queryable",
    feature = "threads"
))]
#[test]
fn a_third_nodes_value_is_heard_within_a_round_of_a_flooded_gets_calls() {
    use super::listen::{put, world_client, world_listening};
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    use wz_session_core::query_mode::ConsolidationMode;

    const LASTS_MS: u64 = 12;
    const REPLIES: u8 = 200;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = world_listening(&sim, |config| {
            config.max_faces = 3;
            config.lease_ms = 60_000;
        });
        let late = Arc::new(Mutex::new(Vec::new()));
        let (into, clock) = (late.clone(), sim.clock());
        listener
            .declare_entity_on_wire(
                "demo/third",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        let put_us = sample.payload[..8].try_into().expect("the put's time");
                        into.lock()
                            .unwrap()
                            .push(clock.now_us() - u64::from_le_bytes(put_us));
                    }),
                ),
            )
            .expect("the listener declares the subscriber");
        let at: SocketAddr = endpoint
            .strip_prefix("tcp/")
            .and_then(|at| at.parse().ok())
            .expect("the endpoint names its port");
        let peers = [(3, 0xc1), (5, 0xc2)].map(|(n, zid)| {
            let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, n));
            sim.tcp_stand_in_dialling(host, at, zid, WhatAmI::Peer)
        });
        for peer in &peers {
            peer.send(Command::Silence);
        }
        let third = world_client(&sim, &endpoint, 7, 0xc3);
        sim.turns_until("the faces", || listener.faces_up() == 3);
        sim.turns_to_rest();

        let mut opts = remote_get().with_consolidation(ConsolidationMode::None);
        opts.timeout_ms = 60_000;
        let clock = sim.clock();
        let inside: Inside = Arc::new(move || clock.advance_ms(LASTS_MS));
        let (issued, leg) = ask_running(&listener, "demo/g/*", &opts, None, Some(inside));
        assert_eq!(issued, Ok(3), "seed {seed:#x}");
        sim.turns_to_rest();
        for (peer, key) in peers.iter().zip(["demo/g/a", "demo/g/b"]) {
            let rid = peer
                .seen(|s| s.request_ids.last().copied())
                .expect("the peer holds the query");
            peer.send(Command::ReplyBatch(rid, key, REPLIES));
            peer.send(Command::EndReplies(rid));
        }
        let mut puts = 0;
        while !ended(&leg) {
            put(&third, "demo/third", &sim.clock().now_us().to_le_bytes());
            puts += 1;
            assert!(puts < 10_000, "seed {seed:#x}: the get ends");
            sim.turn();
        }
        sim.turns_to_rest();
        assert_eq!(
            leg.lock().unwrap().replies.len(),
            2 * usize::from(REPLIES),
            "seed {seed:#x}: nothing lost"
        );
        let late = late.lock().unwrap();
        assert_eq!(late.len(), puts, "seed {seed:#x}: every value is heard");
        let worst = late.iter().max().copied().unwrap_or_default();
        assert!(
            worst <= 2 * LASTS_MS * 1_000,
            "seed {seed:#x}: a value is {worst} us late"
        );
    });
}

/// As the test above, where the program's one thread steps the session: however many replies a frame
/// carries, a third node's value is heard within a round of the calls of a get two peers flood, and
/// the get is handed every reply. Turned red by a step that reads its link on past a call that took
/// long (`Session::step_ends`): 4.8 s for frames of ten replies or more.
#[cfg(all(
    feature = "listen",
    feature = "push",
    feature = "queryable",
    not(feature = "threads")
))]
#[test]
fn a_third_nodes_value_is_heard_within_a_round_on_one_thread() {
    use core::net::{Ipv4Addr, SocketAddr};
    use wz_session_core::query_mode::ConsolidationMode;

    const LASTS_MS: u64 = 12;
    const REPLIES: u8 = 200;
    const THIRD: &str = "demo/third";
    each_seed(|seed| {
        for per_frame in [1, 10, REPLIES] {
            let case = format!("seed {seed:#x}, {per_frame} a frame");
            let sim = Sim::new(seed);
            let hosts = [(3, 0xc1), (5, 0xc2), (7, 0xc3)]
                .map(|(n, zid)| (SocketAddr::from((Ipv4Addr::new(10, 0, 0, n), 7447)), zid));
            let peers = hosts.map(|(at, zid)| sim.tcp_stand_in(at, zid, CatchAll::None));
            let engine = sim.open_ip(
                sim.config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        lease_ms: 60_000,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        dial_set: crate::DialSet::Every,
                        ..asks
                    })
                    .dial(hosts.map(|(at, _)| format!("tcp/{at}"))),
            );
            sim.steps_until(&engine, 0, "the links", || engine.faces_up() == 3);
            let (heard, clock) = (Arc::new(Mutex::new(Vec::new())), sim.clock());
            let into = heard.clone();
            engine
                .declare_entity_on_wire(
                    THIRD,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_: &SampleRef<'_>| {
                            into.lock().unwrap().push(clock.now_us());
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
            for peer in &peers {
                peer.send(Command::Silence);
            }
            sim.rest(&engine);

            let mut opts = remote_get().with_consolidation(ConsolidationMode::None);
            opts.timeout_ms = 60_000;
            let clock = sim.clock();
            let inside: Inside = Arc::new(move || clock.advance_ms(LASTS_MS));
            let (issued, leg) = ask_running(&engine, "demo/g/*", &opts, None, Some(inside));
            assert_eq!(issued, Ok(3), "{case}");
            sim.rest(&engine);
            let rids = peers.each_ref().map(|peer| {
                peer.seen(|s| s.request_ids.last().copied())
                    .expect("the peer holds the query")
            });
            for (at, key) in ["demo/g/a", "demo/g/b"].into_iter().enumerate() {
                for _ in 0..REPLIES / per_frame {
                    peers[at].send(Command::ReplyBatch(rids[at], key, per_frame));
                }
                peers[at].send(Command::EndReplies(rids[at]));
            }
            peers[2].send(Command::EndReplies(rids[2]));
            let clock = sim.clock();
            let mut puts = Vec::new();
            let mut steps = 0;
            while !ended(&leg) || heard.lock().unwrap().len() < puts.len() {
                steps += 1;
                assert!(steps < 20_000, "{case}: the get ends and every value comes");
                if heard.lock().unwrap().len() == puts.len() {
                    peers[2].send(Command::Push(THIRD, b"v"));
                    puts.push(clock.now_us());
                }
                sim.turn();
                SessionDrive::step_once(&*engine, 0).expect("the session steps");
            }
            assert_eq!(
                leg.lock().unwrap().replies.len(),
                2 * usize::from(REPLIES),
                "{case}: nothing lost"
            );
            let heard = heard.lock().unwrap();
            let late = heard.iter().zip(&puts).map(|(at, put)| at - put);
            let worst = late.max().unwrap_or_default();
            assert!(
                worst <= 2 * LASTS_MS * 1_000,
                "{case}: a value is {worst} us late"
            );
        }
    });
}

/// A get asked of two peers that loses the link of one before that one's Final ends as the peers
/// left to it have answered, long before its deadline, however the link goes: closed by the peer,
/// its stream ended or reset, or silent for its lease. Where no other peer was asked, or the other
/// had answered whole, the loss ends the get; else the other's Final does, and not the loss. It is
/// told each reply that came and then, once, that its link ended, the lost peer's answer being cut
/// whatever the other's was. CONTROL: the get is open with its link standing. Turned red by a loss
/// that leaves the lost face's leg owed, by one that ends the leg of the other peer, or by a Final
/// of the other that ends the get as one answered whole.
#[cfg(all(
    feature = "listen",
    feature = "push",
    feature = "queryable",
    feature = "threads"
))]
#[test]
fn a_get_that_loses_one_of_its_links_ends_with_the_peers_left_to_it() {
    use super::sim::{leave_stream_beside, Leaves};
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};

    /// What the peer beside the one whose link goes does.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Other {
        NotAsked,
        AnsweredBefore,
        AnswersAfter,
    }
    const LEASE_MS: u64 = 600;
    const DEADLINE_MS: u32 = 60_000;
    let host = |n: u8| IpAddr::V4(Ipv4Addr::new(10, 0, 0, n));
    let answer = |peer: &StandIn, key: &'static str| {
        let rid = peer
            .seen(|s| s.request_ids.last().copied())
            .expect("the peer holds the query");
        peer.send(Command::ReplyBatch(rid, key, 1));
        rid
    };
    // `None` is a peer that hangs, its link standing.
    let goes = [
        Some(Leaves::Close),
        Some(Leaves::CloseThenEnd),
        Some(Leaves::End),
        Some(Leaves::Reset),
        None,
    ];
    each_seed(|seed| {
        for (leaves, other) in goes.into_iter().flat_map(|leaves| {
            [Other::NotAsked, Other::AnsweredBefore, Other::AnswersAfter]
                .map(|other| (leaves, other))
        }) {
            let case = format!("seed {seed:#x}, {leaves:?}, {other:?}");
            let sim = Sim::new(seed);
            let (listener, endpoint) = super::listen::world_listening(&sim, |config| {
                config.max_faces = 2;
                config.lease_ms = LEASE_MS;
            });
            let at: SocketAddr = endpoint
                .strip_prefix("tcp/")
                .and_then(|at| at.parse().ok())
                .expect("the endpoint names its port");
            let lost = sim.tcp_stand_in_dialling(host(3), at, 0xc1, WhatAmI::Peer);
            let beside = (other != Other::NotAsked)
                .then(|| sim.tcp_stand_in_dialling(host(5), at, 0xc2, WhatAmI::Peer));
            let faces = 1 + usize::from(beside.is_some());
            sim.turns_until("the faces", || listener.faces_up() == faces);
            lost.send(Command::Silence);
            if let Some(beside) = &beside {
                beside.send(Command::Silence);
            }
            sim.turns_to_rest();

            let mut opts = remote_get()
                .with_consolidation(wz_session_core::query_mode::ConsolidationMode::None);
            opts.timeout_ms = DEADLINE_MS;
            let (issued, leg) = ask(&listener, "demo/g/*", &opts, None);
            assert_eq!(issued, Ok(faces), "{case}");
            sim.turns_to_rest();
            answer(&lost, "demo/g/lost");
            let after = beside.as_ref().map(|beside| {
                let rid = answer(beside, "demo/g/beside");
                (beside, rid)
            });
            if let (Some((beside, rid)), Other::AnsweredBefore) = (after, other) {
                beside.send(Command::EndReplies(rid));
            }
            sim.turns_to_rest();
            assert!(!ended(&leg), "CONTROL: {case}: open while its link stands");

            let gone_at = sim.clock().now_us();
            match leaves {
                Some(leaves) => {
                    let end = sim
                        .dialled_from(host(3), at)
                        .expect("the peer's end of its stream");
                    leave_stream_beside(end, leaves);
                    sim.turns_until("the face to go", || listener.faces_up() < faces);
                }
                None => {
                    lost.freeze();
                    sim.turns_with_time(10, "the lease to run out", || listener.faces_up() < faces);
                }
            }
            sim.turns_to_rest();
            if let (Some((beside, rid)), Other::AnswersAfter) = (after, other) {
                assert!(!ended(&leg), "{case}: the other peer owes its Final still");
                beside.send(Command::EndReplies(rid));
                sim.turns_to_rest();
            }
            assert!(
                ended(&leg),
                "{case}: the get outlived the peers it was asked of"
            );
            let took_ms = since(&sim, gone_at) / 1_000;
            assert!(
                took_ms < u64::from(DEADLINE_MS) / 2,
                "{case}: the get ended {took_ms} ms after its link went"
            );
            let mut told = leg.lock().unwrap().replies.clone();
            assert_eq!(
                errors_after(&told),
                (faces, vec![&b"Link lost"[..]]),
                "{case}"
            );
            told.pop();
            told.sort_by(|a, b| a.1.cmp(&b.1));
            let expected: &[&str] = if beside.is_some() {
                &["demo/g/beside", "demo/g/lost"]
            } else {
                &["demo/g/lost"]
            };
            assert!(
                told.iter()
                    .map(|(_, key, _)| key.as_str())
                    .eq(expected.iter().copied()),
                "{case}: {told:?}"
            );
        }
    });
}

/// A get cancelled before its deadline bounds a read's wait no longer once that deadline passes:
/// the gets' due time is a lower bound an end leaves where it was, so the read may wake once at the
/// deadline no get holds, and the sweep that wake runs finds no get expired and settles the due
/// time on the later get. The CONTROL is the wait while the sooner get is open, which its deadline
/// bounds. Turned red by a sweep whose miss settles nothing (the wait stays at the passed
/// deadline), or by an end that drops the due time below the later get's (the read waits past it).
#[test]
fn a_get_cancelled_before_its_deadline_bounds_the_wait_no_longer() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let mut later = remote_get();
        later.timeout_ms = 4_000;
        let (issued, later_leg) = ask(&engine, "demo/g/later", &later, None);
        assert_eq!(issued, Ok(1));
        let token = CancellationToken::new().expect("a token place is free");
        let mut sooner = remote_get();
        sooner.timeout_ms = 200;
        let (issued, leg) = ask(&engine, "demo/g/sooner", &sooner, under(&token));
        assert_eq!(issued, Ok(1));
        let wait = engine.get_wait_ms().expect("the legs bound a read's wait");
        assert!(
            wait <= 201,
            "CONTROL: the sooner get bounds the wait: {wait} ms"
        );
        token.cancel();
        assert!(ended(&leg), "cancel returns once the leg is over");
        let early = engine
            .get_wait_ms()
            .expect("the later get still bounds a read's wait");
        assert!(
            early <= 4_001,
            "the wait left is past the later get's deadline: {early} ms"
        );
        sim.advance_ms(200);
        for _ in 0..8 {
            let _ = SessionDrive::read(&*engine, false);
        }
        let left = engine
            .get_wait_ms()
            .expect("the later get still bounds a read's wait");
        assert!(
            left > 1_000 && left <= 3_801,
            "the cancelled get's deadline still bounds the wait: {left} ms"
        );
        assert!(!ended(&later_leg), "the later get is open");
        assert_eq!(token.active(), 0);
    });
}

/// A raw leg's call: the tests of a get's cost read no reply.
pub(super) unsafe fn ignore_reply(_context: *mut core::ffi::c_void, _reply: &ReplyRef<'_>) {}

/// A raw leg's end: one more on the counter its context names.
pub(super) unsafe fn count_end(context: *mut core::ffi::c_void) {
    // SAFETY: the context is the test's counter, which outlives every leg it was minted for.
    unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
}

/// A get asked under a token lying in its owner's place, as a querier's is, is asked with no
/// allocation: its link, the token's registration, lies in the get's row, and the engine tags the
/// leg with the row's key, keeping no undo of it. Cancelling the token ends
/// the leg at once, though nothing steps the session, and lets go of the token. The CONTROL is the
/// leg open before the cancel. The world's send of the query is left out of the count
/// (`redial_heap::uncounted`).
#[test]
fn a_cancellable_get_allocates_nothing_and_its_fan_ends_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let token = CancellationToken::new().expect("a token place is free");
        let ended = AtomicUsize::new(0);
        let context = core::ptr::from_ref(&ended)
            .cast_mut()
            .cast::<core::ffi::c_void>();
        let opts = remote_get();
        let mut issued = Ok(0);
        let allocations = super::redial_heap::counted(|| {
            issued = engine.issue_get(
                &wz_capi_port::GetOrder::plain(
                    "demo/g/a",
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(opts.ask()),
                ),
                // SAFETY: the token outlives the get, whose link its cancel waits for below.
                Some(unsafe { TokenRef::placed(&token) }),
                // SAFETY: the counter outlives the get: the test reads its end below.
                unsafe { ReplyCallback::raw(ignore_reply, context, Some(count_end)) },
            );
        });
        assert_eq!(issued, Ok(1));
        assert_eq!(
            allocations, 0,
            "a cancellable get is asked with no allocation"
        );
        assert_eq!(
            ended.load(Ordering::SeqCst),
            0,
            "CONTROL: open before the cancel"
        );
        token.cancel();
        assert_eq!(ended.load(Ordering::SeqCst), 1, "the cancel ended the leg");
        assert_eq!(token.active(), 0);
    });
}

/// The legs of the get that accepts any key, ended: a counter of its own, as the leg may end after
/// its test returns.
static ANY_KEY_ENDS: AtomicUsize = AtomicUsize::new(0);

/// A get that accepts replies on any key, its parameters lent, is asked with no allocation: the
/// reply-keyexpr-any flag is written after the parameters where the query is written, so neither
/// is copied, and the get keeps no key. The CONTROL is the query reaching the router.
#[test]
fn a_get_that_accepts_any_key_allocates_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Silence);
        let before = router.seen(|s| s.queries);
        let opts = remote_get().with_parameters_lent_anyke(b"_sn=7..", true);
        let context = core::ptr::from_ref(&ANY_KEY_ENDS)
            .cast_mut()
            .cast::<core::ffi::c_void>();
        let mut issued = Ok(0);
        let allocations = super::redial_heap::counted(|| {
            issued = engine.issue_get(
                &wz_capi_port::GetOrder::plain(
                    "demo/g/a",
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(opts.ask()),
                ),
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
        let (router, engine) = opened(&sim, sim.config().under(limits), Command::Silence);
        let mut opts = remote_get();
        opts.timeout_ms = 300;
        let (issued, first) = ask(&engine, "demo/g/a", &opts, None);
        assert_eq!(issued, Ok(1), "CONTROL: the one row holds the first get");
        sim.reads_until(&engine, "the first query to reach the router", || {
            router.seen(|s| s.queries) == 1
        });

        let (refused, second) = ask(&engine, "demo/g/b", &remote_get(), None);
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
        let (issued, _next) = ask(&engine, "demo/g/c", &remote_get(), None);
        assert_eq!(issued, Ok(1), "the row the first gave back holds the next");
    });
}

/// A get on a key longer than the session stores (`MAX_KEYEXPR_BYTES`) is refused by that key, its
/// callback dropped in the call and no query sent: the row that would judge its replies cannot keep
/// the key. The CONTROL is the get on a key one byte shorter, held and sent. Turned red by an issue
/// that answers the row's refusal as a get that reached nobody.
#[test]
fn a_get_on_a_key_past_the_sessions_bound_is_refused_and_sends_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits =
            super::entity_tables::lowered(|l| l.select_max_keyexpr_bytes(Quota::at_most(8)));
        let (router, engine) = opened(&sim, sim.config().under(limits), Command::Silence);
        let (issued, _held) = ask(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(issued, Ok(1), "CONTROL: a key at the bound");
        sim.reads_until(&engine, "the first query to reach the router", || {
            router.seen(|s| s.queries) == 1
        });

        let (refused, leg) = ask(&engine, "demo/g/ab", &remote_get(), None);
        assert_eq!(refused, Err(Refusal::KeyTooLong));
        assert!(ended(&leg), "its callback was dropped in the call");
        sim.rest(&engine);
        assert_eq!(router.seen(|s| s.queries), 1, "nothing was sent");
    });
}

/// A get asked of a closed session is refused as closed, its callback dropped in the call: it is
/// not answered as a get that reached nobody. The CONTROL is the same get asked while the session is open.
#[test]
fn a_get_on_a_closed_session_is_refused_as_closed() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let (issued, _) = ask(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(issued, Ok(1), "CONTROL: the open session asks");

        SessionDrive::close(&*engine);
        let (issued, leg) = ask(&engine, "demo/g/b", &remote_get(), None);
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
        unsent_refusal(Some(SendWireError::Codec(
            sce_forge_runtime::codec::CodecError::LengthOutOfRange
        ))),
        Refusal::ExceedsCapacity
    );
    assert_eq!(get_outcome(0, Some(unavailable)), Err(Refusal::Unavailable));
    assert_eq!(
        get_outcome(1, Some(unavailable)),
        Ok(1),
        "CONTROL: a leg that went out"
    );
    assert_eq!(
        get_outcome(0, None),
        Ok(0),
        "CONTROL: a get that asked nobody"
    );
}

/// A get whose one leg is its last, and whose request its link refused, ends at once: the leg took
/// the asker's own leg, so its forget ends the get, and the delivery after the issue hands the end
/// out before the get returns, its callback let go of with no reply, as zenoh-pico's get whose
/// send failed unregisters its query. The link's writer is lost (`Sim::lose_writes_to`) after
/// the first get: the second get's write is dropped, which refuses its request and closes the
/// session's gate. The row and the get's leg go back with the end, so a third get
/// past them is refused as the link's and not as one past a full table. The CONTROL is the first
/// get, issued on the whole link and open. Turned
/// red by an unsent last leg that ends no count (the get stands to its deadline: open at the
/// return), by an end not noted for the delivery after the issue (open at the return), and by a
/// leg left in the session's legs (the third get refused as `TableFull`).
#[test]
fn a_get_whose_last_leg_is_not_sent_ends_at_once_and_is_handed_out_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits =
            super::entity_tables::lowered(|l| l.select_max_pending_queries(Quota::at_most(2)));
        let (_router, engine) = opened(&sim, sim.config().under(limits), Command::Silence);
        let (issued, first) = ask(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(
            issued,
            Ok(1),
            "CONTROL: the first get's leg is held and written"
        );
        assert!(!ended(&first), "CONTROL: the first get is open");
        sim.lose_writes_to(STAND_IN_AT);
        let addressed = sim.addressed_to(STAND_IN_AT);

        let (refused, unsent) = ask(&engine, "demo/g/b", &remote_get(), None);
        assert_eq!(refused, Err(Refusal::Unavailable), "the get is told why");
        #[cfg(feature = "call-cause")]
        assert_eq!(
            super::entity_tables::noted(),
            Some(super::entity_tables::WRITER_GONE)
        );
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

        let (third, _) = ask(&engine, "demo/g/c", &remote_get(), None);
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

/// A get whose one leg is its last and whose request its link refused is refused, and told so: its
/// callback is told it was refused and handed nothing, though the forget of its last leg ended
/// the get answered and the issue hands out what its holds ended between that hold and the call's
/// return (`Takes::hands_out_mid_issue`). The CONTROL is the first get, issued on the whole
/// link and open; the link's writer is lost after it (`Sim::lose_writes_to`). Turned red by a refusal not marked in the hold whose forget ended the get
/// (`refuse_get_in` in `Session::issue_order`'s walk of the links, or in its hold of the legs
/// no link took): the hand-out tells the get answered.
#[test]
fn a_get_refused_after_its_last_leg_ended_it_is_told_refused_whatever_runs_between() {
    each_seed(|seed| {
        use wz_capi_port::GetOutcome;
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let (issued, first) = ask(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(issued, Ok(1), "CONTROL: the first get's leg is written");
        assert!(!ended(&first), "CONTROL: the first get is open");
        sim.lose_writes_to(STAND_IN_AT);

        engine
            .takes
            .hands_out_mid_issue
            .store(true, Ordering::SeqCst);
        let (refused, told) = ask_told(&engine, "demo/g/b", &remote_get(), None);
        engine
            .takes
            .hands_out_mid_issue
            .store(false, Ordering::SeqCst);
        assert_eq!(refused, Err(Refusal::Unavailable), "the get is told why");
        assert!(told.dropped(), "the get ended before it returned");
        assert_eq!(told.end(), Some(GetOutcome::Refused));
        assert_eq!(
            told.after_drop.load(Ordering::SeqCst),
            0,
            "told before the drop"
        );
    });
}

/// In a build that joins groups a query's links are not its last legs: the asker's own leg ends in
/// the hold after the walk of the groups, whether or not the session joined one, as it does for a
/// session whose group holds no member. A get whose one link refused its request is refused in
/// that hold, and told so: its callback is told it was refused and handed nothing, though the
/// issue hands out what its holds ended between that hold and the call's return
/// (`Takes::hands_out_mid_issue`). The CONTROL is the first get, issued on the whole link and
/// open; the link's writer is lost after it (`Sim::lose_writes_to`). Turned red by
/// the asker's end after the groups' walk not refusing a get the call answers an error for
/// (`Session::issue_order`): the hand-out tells the get answered.
#[cfg(feature = "group")]
#[test]
fn a_get_refused_after_the_groups_walk_is_told_refused_whatever_runs_between() {
    each_seed(|seed| {
        use wz_capi_port::GetOutcome;
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let (issued, first) = ask(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(issued, Ok(1), "CONTROL: the first get's leg is written");
        assert!(!ended(&first), "CONTROL: the first get is open");
        sim.lose_writes_to(STAND_IN_AT);

        engine
            .takes
            .hands_out_mid_issue
            .store(true, Ordering::SeqCst);
        let (refused, told) = ask_told(&engine, "demo/g/b", &remote_get(), None);
        engine
            .takes
            .hands_out_mid_issue
            .store(false, Ordering::SeqCst);
        assert_eq!(refused, Err(Refusal::Unavailable), "the get is told why");
        assert!(told.dropped(), "the get ended before it returned");
        assert_eq!(told.end(), Some(GetOutcome::Refused));
        assert_eq!(
            told.after_drop.load(Ordering::SeqCst),
            0,
            "told before the drop"
        );
    });
}

/// A get whose issue hands out what its holds ended between two of them
/// (`Takes::hands_out_mid_issue`) stands through them while its leg is owed: the call
/// answers one leg, the get is open at its return, and the stand-in's reply and Final end it
/// later. The CONTROL is the hand-out itself, which runs inside the issue. Turned red by an issue
/// that ends its row in a hold where a leg is still owed (`Session::issue_order`, the row's end read
/// before the plan's legs are owed): the hand-out retires the get before its answer comes.
#[cfg(feature = "std")]
#[test]
fn a_get_handed_out_between_its_issues_holds_stands_while_its_leg_is_owed() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Answer("demo/g/**", b"r"));
        let handed = Arc::new(AtomicUsize::new(0));
        let counts = Arc::clone(&handed);
        engine.takes.mid_issue.set(Box::new(move || {
            counts.fetch_add(1, Ordering::SeqCst);
        }));
        engine
            .takes
            .hands_out_mid_issue
            .store(true, Ordering::SeqCst);
        let (issued, seen) = ask(&engine, "demo/g/a", &remote_get(), None);
        engine
            .takes
            .hands_out_mid_issue
            .store(false, Ordering::SeqCst);
        assert_eq!(
            handed.load(Ordering::SeqCst),
            1,
            "CONTROL: the hand-out ran inside the issue"
        );
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        assert!(!ended(&seen), "the get stands while its leg is owed");
        sim.reads_until(&engine, "the get to end", || ended(&seen));
        assert_eq!(
            seen.lock().unwrap().replies,
            vec![(ReplyKind::Put, "demo/g/a".to_owned(), b"r".to_vec())]
        );
        assert_eq!(router.seen(|s| s.queries), 1);
    });
}

/// A get under a token, whose one leg its link refused, is refused and told so in the hold that
/// ends that leg, as a get of no token is: its callback is told it was refused and handed nothing.
/// The CONTROL is the first get, issued on the whole link and open; the link's writer is lost
/// after it (`Sim::lose_writes_to`). Turned red by a refusal not marked in the hold whose forget
/// ended the get (`refuse_get_in` in `Session::issue_order`): the hand-out after it
/// tells the get answered.
#[test]
fn a_get_under_a_token_whose_leg_is_refused_is_told_refused() {
    each_seed(|seed| {
        use wz_capi_port::GetOutcome;
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let (issued, first) = ask(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(issued, Ok(1), "CONTROL: the first get's leg is written");
        assert!(!ended(&first), "CONTROL: the first get is open");
        sim.lose_writes_to(STAND_IN_AT);

        let token = CancellationToken::new().expect("a token place is free");
        let (refused, told) = ask_told(&engine, "demo/g/b", &remote_get(), under(&token));
        assert_eq!(refused, Err(Refusal::Unavailable), "the get is told why");
        assert!(told.dropped(), "the get ended before it returned");
        assert_eq!(told.end(), Some(GetOutcome::Refused));
        assert_eq!(told.ends(), 1, "told its end once");
        assert_eq!(
            told.after_drop.load(Ordering::SeqCst),
            0,
            "told before the drop"
        );
    });
}

/// A session that sends to each of its peers passes over a face whose link ended under it, which
/// no read has let go of yet, as over a face that is not up: a get whose one face it is asks
/// nobody and ends before it returns, its callback told once that its link ended. A client's one
/// link is its session's, and its get is refused on it as `Unavailable`. A key declared then is
/// declared in a peer's session, held for the face's next link: a declaration a link refuses is told by that link's replay in its turn,
/// not undone. In a client's it is declared where the refused get took the face out of the view
/// (`declaration-refusal-excludes`), which tells it nothing; without that, its one link refuses
/// it and it fails whole as zenoh-pico's client's does (`replay::fails_whole`). The link's writer
/// is lost (`Sim::lose_writes_to`) after the first get: the next get's write is dropped, which
/// closes the face's gate, a client's get refused at that drop and a peer's answered as with the
/// link up. The CONTROL is the first get, issued on the whole link. Turned red by the get's leg answering an ended link's
/// refusal in a peer's session or passing over it in a client's, or by a key the ended link
/// refused undone in a peer's.
#[test]
fn a_peer_passes_over_a_face_whose_link_ended_and_a_client_is_refused() {
    for whatami in [WhatAmI::Client, WhatAmI::Peer] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (_router, engine) = opened(
                &sim,
                sim.config().with(|config| CoopConfig { whatami, ..config }),
                Command::Silence,
            );
            let (issued, _first) = ask(&engine, "demo/p/a", &remote_get(), None);
            assert_eq!(
                issued,
                Ok(1),
                "CONTROL: {whatami:?}: the first get's leg is held and written"
            );
            sim.lose_writes_to(STAND_IN_AT);
            let (cut, _) = ask(&engine, "demo/p/c", &remote_get(), None);
            let cut_answer = if whatami == WhatAmI::Client {
                Err(Refusal::Unavailable)
            } else {
                Ok(1)
            };
            assert_eq!(
                cut, cut_answer,
                "{whatami:?}: the get whose own write the lost writer dropped"
            );
            let (second, leg) = ask(&engine, "demo/p/b", &remote_get(), None);
            let key = engine.acquire_keyexpr("demo/p/key");
            if whatami == WhatAmI::Client {
                assert_eq!(second, Err(Refusal::Unavailable), "the client's get");
            } else {
                assert_eq!(second, Ok(0), "the peer's get asks nobody");
                assert!(ended(&leg), "and ends before it returns");
                assert_eq!(
                    errors_after(&leg.lock().unwrap().replies),
                    (0, vec![&b"Link lost"[..]]),
                    "told that its link ended"
                );
            }
            if whatami == WhatAmI::Client && !cfg!(feature = "declaration-refusal-excludes") {
                assert_eq!(
                    key.err(),
                    Some(Refusal::ExceedsCapacity),
                    "the client's key its one link refused fails whole"
                );
            } else {
                assert!(key.is_ok(), "{whatami:?}: the key is declared: {key:?}");
            }
        });
    }
}

/// A get's send that its link's end cut off is noted in its report as cut off, in a
/// peer's session, which passes over the face, and a client's, which is refused on it alike, while
/// a peer's get whose link ended within its call answers the program as with the link up and a
/// client's, whose one link took none of its request, is refused `Unavailable`. Three gets: the
/// first with the link whole (the CONTROL: its send taken, no reason); the second once the link's
/// writer is lost (`Sim::lose_writes_to`), whose request's own write in its call is dropped and
/// closes the face's gate; the third, whose leg finds the link's sends closed, noted where the get
/// is written in its hold and settled where it is written after it. Turned red by a leg noted or
/// settled as sent although its link ended within the call that sent it (`GetSend::send_to`
/// reading the link's sends only for a request it took nothing of), or by a cut-off send noted or
/// settled as any other (`GetSend::cut` left unread, or unwritten for a client's face).
#[cfg(feature = "link-report")]
#[test]
fn a_gets_send_its_links_end_cut_off_is_reported_aborted() {
    use wz_session_core::link_report::LinkOutcome;
    for whatami in [WhatAmI::Client, WhatAmI::Peer] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (_router, engine) = opened(
                &sim,
                sim.config().with(|config| CoopConfig { whatami, ..config }),
                Command::Silence,
            );
            let get = |key: &str, report: &Reported| {
                let opts: QueryOptionsOf<'_> = remote_get();
                ask(&engine, key, &opts.with_link_report(report), None).0
            };
            let told = |report: &Reported| {
                (
                    report.entries().iter().map(|e| e.2).collect::<Vec<_>>(),
                    report.reasons(),
                )
            };
            let whole = Reported::with_room(2);
            let answered = get("demo/c/a", &whole);
            assert_eq!(answered, Ok(1), "CONTROL: {whatami:?}: the get's leg");
            assert_eq!(
                told(&whole),
                (vec![LinkOutcome::Sent], vec![]),
                "CONTROL: {whatami:?}: the get's send on the whole link taken, no reason"
            );
            sim.lose_writes_to(STAND_IN_AT);
            let within = Reported::with_room(2);
            let within_answer = if whatami == WhatAmI::Client {
                Err(Refusal::Unavailable)
            } else {
                answered
            };
            assert_eq!(
                get("demo/c/b", &within),
                within_answer,
                "{whatami:?}: the get its link ended within: a client's refused, a peer's as up"
            );
            assert_eq!(
                told(&within),
                (vec![LinkOutcome::Aborted], vec![]),
                "{whatami:?}: the get's send, its link ended within its call"
            );
            let after = Reported::with_room(2);
            let _ = get("demo/c/c", &after);
            assert_eq!(
                told(&after),
                (vec![LinkOutcome::Aborted], vec![]),
                "{whatami:?}: the get's send, its link's sends closed before it"
            );
        });
    }
}

/// A get's leg whose send a link refuses takes that link's face out of the view at the refusal,
/// before the get returns, in every form of the session: sent under the session's lock
/// (`Replays::exclude_refused_now`) as written from a plan after it (`Session::leg_refused`),
/// so how the session takes its locks does not decide what a later operation finds. The link is a
/// datagram's, whose receive reads no end. Its
/// writer is lost (`Sim::lose_writes_to`) after the first get: the next get's write is dropped,
/// which closes the face's gate, and the get after it is refused at it, a client's as the link's
/// refusal and a peer's as a link that ended. The CONTROL is the first get, issued on the whole
/// link with no face out of the view. Turned red by a form whose refused leg leaves its face in the view.
#[cfg(feature = "declaration-refusal-excludes")]
#[test]
fn a_get_leg_a_link_refuses_takes_its_face_out_of_the_view_in_every_form() {
    for whatami in [WhatAmI::Client, WhatAmI::Peer] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (_router, engine) = opened(
                &sim,
                sim.config().with(|config| CoopConfig { whatami, ..config }),
                Command::Silence,
            );
            let (issued, _first) = ask(&engine, "demo/x/a", &remote_get(), None);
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
            sim.lose_writes_to(STAND_IN_AT);
            let _ = ask(&engine, "demo/x/c", &remote_get(), None);
            let _ = ask(&engine, "demo/x/b", &remote_get(), None);
            assert_eq!(
                engine.excluded_faces(),
                1,
                "{whatami:?}: the refusing link's face left the view at the refusal"
            );
        });
    }
}

/// A get's leg on a stream that ended ends alone, in every form of the session: the get is over
/// before it returns, a client's refused and a peer's asking nobody, and the link is left to its
/// receive, which hands the subscriber the put the peer sent before the end. The CONTROL is that
/// put, not read before the gets. Turned red by a form whose refused leg takes its face out of
/// the view (`GetSend::excludes`), which ends the link with the put unread, and by a leg that
/// waits on the ended link.
#[cfg(all(feature = "push", feature = "declaration-refusal-excludes"))]
#[test]
fn a_get_leg_on_an_ended_stream_ends_alone_in_every_form() {
    for whatami in [WhatAmI::Client, WhatAmI::Peer] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None);
            let engine = sim.open_ip(
                sim.config()
                    .with(|config| CoopConfig { whatami, ..config })
                    .dial(vec![format!("tcp/{STAND_IN_AT}")]),
            );
            let samples = Arc::new(AtomicUsize::new(0));
            let count = samples.clone();
            engine
                .declare_entity_on_wire(
                    "demo/x/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                            count.fetch_add(1, Ordering::SeqCst);
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
            sim.rest(&engine);
            router.push("demo/x/put", b"before the end");
            sim.turn();
            sim.end_stream_at(STAND_IN_AT);
            // The write that finds the stream ended.
            let _ = ask(&engine, "demo/x/a", &remote_get(), None);
            let (second, leg) = ask(&engine, "demo/x/b", &remote_get(), None);
            if whatami == WhatAmI::Client {
                assert_eq!(second, Err(Refusal::Unavailable), "the client's get");
            } else {
                assert_eq!(second, Ok(0), "the peer's get asks nobody");
            }
            assert!(ended(&leg), "{whatami:?}: the leg ended at once");
            assert_eq!(
                engine.excluded_faces(),
                0,
                "{whatami:?}: the ended stream's face is left to its receive"
            );
            assert_eq!(
                samples.load(Ordering::SeqCst),
                0,
                "CONTROL: {whatami:?}: the put is not read yet"
            );
            sim.reads_until(&engine, "the put sent before the end", || {
                samples.load(Ordering::SeqCst) == 1
            });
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
        let callback = ReplyCallback::shared(move |_: &ReplyRef<'_>| {
            let _held = &ends;
        });
        let refused = engine.issue_get(
            &wz_capi_port::GetOrder::plain(
                "demo/g/**",
                &WireKey::literal(),
                wz_capi_port::GetOf::tokens(0),
            ),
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

/// What a get whose callback is told its end saw ([`ReplyCallback::raw_told`]): the last end its
/// engine noted, as one past `GetOutcome::code` (`0` for none), how many ends were noted, whether
/// one came after the callback's drop, and the drops.
#[derive(Default)]
pub(super) struct Told {
    end: AtomicUsize,
    ends: AtomicUsize,
    pub(super) after_drop: AtomicUsize,
    dropped: AtomicUsize,
}

impl Told {
    pub(super) fn end(&self) -> Option<wz_capi_port::GetOutcome> {
        use wz_capi_port::GetOutcome;
        use GetOutcome::{Answered, Cancelled, Closed, Refused};
        [Answered, GetOutcome::TIMED_OUT, Cancelled, Closed, Refused]
            .into_iter()
            .find(|end| usize::from(end.code()) + 1 == self.end.load(Ordering::SeqCst))
    }

    pub(super) fn dropped(&self) -> bool {
        self.dropped.load(Ordering::SeqCst) == 1
    }

    /// How many ends the engine noted.
    pub(super) fn ends(&self) -> usize {
        self.ends.load(Ordering::SeqCst)
    }
}

unsafe fn told_reply(_context: *mut core::ffi::c_void, _reply: &ReplyRef<'_>) {}

unsafe fn told_end(context: *mut core::ffi::c_void, end: wz_capi_port::GetOutcome) {
    // SAFETY: the context is a `Told` the test leaked.
    let told = unsafe { &*context.cast::<Told>() };
    if told.dropped.load(Ordering::SeqCst) != 0 {
        told.after_drop.fetch_add(1, Ordering::SeqCst);
    }
    told.end
        .store(usize::from(end.code()) + 1, Ordering::SeqCst);
    told.ends.fetch_add(1, Ordering::SeqCst);
}

unsafe fn told_drop(context: *mut core::ffi::c_void) {
    // SAFETY: the context is a `Told` the test leaked.
    let told = unsafe { &*context.cast::<Told>() };
    told.dropped.fetch_add(1, Ordering::SeqCst);
}

/// Ask a get on `keyexpr` with `opts` whose callback is told its end, under `token`.
pub(super) fn ask_told<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &Session<L, C>,
    keyexpr: &str,
    opts: &QueryOptions,
    token: Option<TokenRef>,
) -> (Result<usize, Refusal>, &'static Told) {
    ask_told_of(
        engine,
        keyexpr,
        wz_capi_port::GetOf::Query(opts.ask()),
        token,
    )
}

/// [`ask_told`] of the get `of` states.
fn ask_told_of<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &Session<L, C>,
    keyexpr: &str,
    of: wz_capi_port::GetOf<'_>,
    token: Option<TokenRef>,
) -> (Result<usize, Refusal>, &'static Told) {
    let told: &'static Told = Box::leak(Box::default());
    let context = core::ptr::from_ref(told)
        .cast_mut()
        .cast::<core::ffi::c_void>();
    // SAFETY: the context is leaked, and none of the three functions holds a lock of the engine.
    let callback =
        unsafe { ReplyCallback::raw_told(told_reply, context, Some(told_drop), told_end) };
    let issued = engine.issue_get(
        &wz_capi_port::GetOrder::plain(keyexpr, &WireKey::literal(), of),
        token,
        callback,
    );
    (issued, told)
}

/// A get a session its program drives makes once its one link is gone asks nobody: the call answers
/// `Ok(0)` and its callback is told it was answered, as every get that reached nobody is, whatever
/// target it states and whichever node it names, and a snapshot of tokens as a query. The CONTROL is
/// the get asked while the link is up, which is not over as its call returns. Turned red by a get
/// the call takes let go of as one no engine took (`Session::issue_order`).
#[test]
fn a_get_on_a_driven_session_whose_link_is_gone_is_told_what_the_call_answers() {
    use wz_capi_port::{GetOf, GetOutcome};
    use wz_session_core::query_mode::QueryTarget;
    use wz_session_core::session_zid::SessionZid;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_begun(sim.config().with(|config| CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            ..config
        }));
        sim.steps_until(&engine, 0, "the link to come up", || engine.faces_up() == 1);
        let (issued, told) = ask_told(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(issued, Ok(1), "CONTROL: seed {seed:#x}");
        assert!(!told.dropped(), "CONTROL: seed {seed:#x}: still asked");
        router.send(Command::Close);
        drop(router);
        sim.steps_until(&engine, 0, "the link to be lost", || {
            engine.faces_up() == 0 && told.dropped()
        });
        assert!(!engine.has_transport(), "CONTROL: seed {seed:#x}");

        let nodes: &[Option<SessionZid>] = if cfg!(feature = "get-to-peer") {
            &[
                None,
                Some(SessionZid::from([super::ROUTER_ZID; 4])),
                Some(SessionZid::from([0x5a; 4])),
            ]
        } else {
            &[None]
        };
        for node in nodes {
            let check = |what: &str, (issued, told): (Result<usize, Refusal>, &Told)| {
                assert_eq!(
                    (issued, told.end(), told.ends(), told.dropped()),
                    (Ok(0), Some(GetOutcome::Answered), 1, true),
                    "seed {seed:#x}, {what}, to {node:?}"
                );
            };
            for target in [None, Some(QueryTarget::All), Some(QueryTarget::AllComplete)] {
                let mut opts = remote_get();
                opts.target = target;
                opts.target_peer = *node;
                check(
                    &format!("a get of {target:?}"),
                    ask_told(&engine, "demo/g/a", &opts, None),
                );
            }
            #[cfg(feature = "liveliness-get")]
            {
                let of = match node {
                    Some(node) => GetOf::Tokens {
                        timeout_ms: 0,
                        target_peer: Some(*node),
                    },
                    None => GetOf::tokens(0),
                };
                check("a snapshot", ask_told_of(&engine, "demo/g/a", of, None));
            }
        }
        #[cfg(not(feature = "liveliness-get"))]
        let _ = GetOf::tokens;
    });
}

/// The cooperative engine tells a get's callback how the get ended, once, before its drop: its
/// Final, its deadline, its token's cancel and the session's close each name their own end. The
/// CONTROL is each get before its end, told nothing. Turned red by the delivery retiring an
/// ended get without noting its end, or a cancellation or a close noting none or the other's
/// (`Session::retire_gets_by`, `cancel_get_in`).
#[test]
fn a_get_is_told_how_it_ended_before_its_callback_is_dropped() {
    each_seed(|seed| {
        use wz_capi_port::GetOutcome;
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, sim.config(), Command::Answer("demo/g/a", b"r"));
        assert!(wz_capi_port::SessionApi::tells_get_ends(&*engine));

        let (issued, answered) = ask_told(&engine, "demo/g/a", &remote_get(), None);
        assert_eq!(issued, Ok(1));
        assert_eq!(answered.end(), None, "CONTROL: told nothing before its end");
        sim.reads_until(&engine, "the answered get to end", || answered.dropped());
        assert_eq!(answered.end(), Some(GetOutcome::Answered));

        // From here no query is answered, nor its Final sent: each get stands until its end.
        settle(&sim, &router, &engine, Command::Silence);
        let mut opts = remote_get();
        opts.timeout_ms = 300;
        let (issued, timed_out) = ask_told(&engine, "demo/g/silent", &opts, None);
        assert_eq!(issued, Ok(1));
        sim.steps_with_time(&engine, 10, "the deadline", || timed_out.dropped());
        assert_eq!(timed_out.end(), Some(GetOutcome::TIMED_OUT));

        let token = CancellationToken::new().expect("a token place is free");
        let (issued, cancelled) = ask_told(&engine, "demo/g/silent", &remote_get(), under(&token));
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

        let (issued, closed) = ask_told(&engine, "demo/g/silent", &remote_get(), None);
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

/// Two gets end at one deadline and the callback of the one handed first closes the session: the
/// other is told its deadline all the same, by one error reply before its callback goes, as why a
/// get ended is settled as it ends and no close after it changes that. The CONTROL is the close
/// itself, after which the session is closed. Turned red by a close that marks a get that ended
/// before it as its own, whose program then reads a cut answer as one it cut itself.
#[test]
fn a_close_inside_an_ended_gets_callback_leaves_the_others_their_own_end() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let mut opts = remote_get();
        opts.timeout_ms = 300;
        let at = core::ptr::from_ref::<SimEngine>(&*engine) as usize;
        let gets = ["demo/g/a", "demo/g/b"].map(|key| {
            // SAFETY: the session outlives every call of its gets, which it makes on this thread.
            let closes: Inside =
                Arc::new(move || SessionDrive::close(unsafe { &*(at as *const SimEngine) }));
            let (issued, leg) = ask_running(&engine, key, &opts, None, Some(closes));
            assert_eq!(issued, Ok(1));
            leg
        });
        sim.rest(&engine);
        sim.advance_ms(u64::from(opts.timeout_ms) + 1);
        sim.reads_until(&engine, "the end of both", || gets.iter().all(ended));
        assert!(SessionDrive::is_closed(&*engine), "CONTROL: closed by one");
        for (leg, which) in gets.iter().zip(["first", "second"]) {
            assert_eq!(
                errors_after(&leg.lock().unwrap().replies),
                (0, vec![&b"Timeout"[..]]),
                "seed {seed:#x}: the {which} asked"
            );
        }
    });
}

/// A get whose token was cancelled before it was asked is refused as cancelled and told it was
/// cancelled, a get that reached nobody is told it was answered, and a get the closed engine
/// refused is told it was refused, its refusal being the call's answer. The CONTROLs are the get
/// that asked nobody, answered `Ok(0)`, and the refused get's callback, dropped in the call all
/// the same. Turned red by the issue dropping a callback its cancelled token never let stand
/// without noting it (`Session::issue_order`), by a get that reached nobody let go of with no
/// end noted (`Session::issue_order`), or by a refusal told as an end the get never had.
#[test]
fn a_get_cancelled_before_it_is_asked_is_told_so_and_a_refused_one_refused() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, sim.config(), Command::Silence);
        let token = CancellationToken::new().expect("a token place is free");
        token.cancel();
        let (issued, told) = ask_told(&engine, "demo/g/a", &remote_get(), under(&token));
        assert_eq!(issued, Err(Refusal::Cancelled));
        assert!(told.dropped());
        assert_eq!(told.end(), Some(wz_capi_port::GetOutcome::Cancelled));

        let mut alone = remote_get();
        alone.allowed_destination = wz_session_core::locality::Locality::SessionLocal;
        let (issued, nobody) = ask_told(&engine, "demo/g/n", &alone, None);
        assert_eq!(
            issued,
            Ok(0),
            "CONTROL: a get for the session alone asks nobody"
        );
        assert!(nobody.dropped(), "and ends before it returns");
        assert_eq!(nobody.end(), Some(wz_capi_port::GetOutcome::Answered));

        SessionDrive::close(&*engine);
        let (issued, refused) = ask_told(&engine, "demo/g/b", &remote_get(), None);
        assert_eq!(issued, Err(Refusal::Closed));
        assert!(
            refused.dropped(),
            "CONTROL: its callback was dropped in the call"
        );
        assert_eq!(
            refused.end(),
            Some(wz_capi_port::GetOutcome::Refused),
            "a refused get is told it was refused"
        );
    });
}
