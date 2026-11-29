// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The liveliness get: the session asks the router which tokens are alive, each answers as a
//! reply carrying the token's key, and the leg ends when the router's DeclFinal comes, its
//! deadline passes, its token is cancelled or its link goes, each time as the drop of its
//! callback.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_port::cancellation::{register_fan, CancellableFan, CancellationToken};
use wz_capi_port::lodge::Strong;
use wz_capi_port::{Refusal, ReplyCallback, SessionDrive, SessionEngine, WireKey};
use wz_session_core::reply_sink::{DeadlineTold, ReplyKind, ReplyView};

use super::get::settle;
use super::sim::{each_seed, Sim};
use super::{open, until, CatchAll, Command, Engine, Router};
use crate::{CoopEngine, CoopLinks};
use wz_runtime_coop::ClockSource;

/// What a leg's callback saw: each reply as its kind, key and payload, and whether the callback
/// has been dropped.
#[derive(Default)]
struct Leg {
    replies: Vec<(ReplyKind, String, Vec<u8>)>,
    ended: bool,
}

/// Owned by the snapshot's callback, so it is marked ended when the callback is dropped.
struct Ends(Arc<Mutex<Leg>>);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.lock().unwrap().ended = true;
    }
}

/// Ask which tokens are alive on `keyexpr`, its legs recorded in what is returned, each holding
/// `registration` (the get's fan, which is its registration on its token) when there is one, as a
/// C get's callbacks hold theirs. Its deadline is told by reply.
fn ask(
    engine: &Engine,
    keyexpr: &str,
    timeout_ms: u32,
    fan: Option<&CancellableFan>,
    registration: Option<Strong<CancellableFan>>,
) -> (Result<usize, Refusal>, Arc<Mutex<Leg>>) {
    ask_told(
        engine,
        keyexpr,
        timeout_ms,
        DeadlineTold::Reply,
        fan,
        registration,
    )
}

/// [`ask`], its deadline told as `told` says, of any engine: the simulated world's as well as one
/// on the host's links.
fn ask_told<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &CoopEngine<L, C>,
    keyexpr: &str,
    timeout_ms: u32,
    told: DeadlineTold,
    fan: Option<&CancellableFan>,
    registration: Option<Strong<CancellableFan>>,
) -> (Result<usize, Refusal>, Arc<Mutex<Leg>>) {
    let leg = Arc::new(Mutex::new(Leg::default()));
    let seen = leg.clone();
    let ends = Ends(seen);
    let callback = ReplyCallback::shared(move |view: &dyn ReplyView| {
        let _held = &registration;
        ends.0.lock().unwrap().replies.push((
            view.kind(),
            view.keyexpr().to_owned(),
            view.payload().to_vec(),
        ));
    });
    let issued = engine.liveliness_get_on_wire(
        wz_capi_port::LivelinessGetAsk {
            keyexpr,
            wire: &WireKey::literal(),
            timeout_ms,
            told,
        },
        fan,
        callback,
    );
    (issued, leg)
}

fn keys(leg: &Arc<Mutex<Leg>>) -> Vec<String> {
    let mut keys: Vec<String> = leg
        .lock()
        .unwrap()
        .replies
        .iter()
        .map(|(_, key, _)| key.clone())
        .collect();
    keys.sort();
    keys
}

/// The router holds three tokens and answers the snapshot with the two on the asked key, each
/// as a reply carrying the token's key and no payload, then its DeclFinal ends the leg. The
/// CONTROL is the third token, on a key the snapshot does not name, which must not come back; and
/// the leg before any step, which is open with nothing delivered.
#[test]
fn a_snapshot_lists_the_tokens_alive_and_ends_with_its_final() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    router.send(Command::HoldToken(10, "demo/snap/a"));
    router.send(Command::HoldToken(11, "demo/snap/b"));
    router.send(Command::HoldToken(12, "other/c"));
    until(&engine, "the router to hold its tokens", || {
        router.seen(|s| s.held == 3)
    });
    let (issued, leg) = ask(&engine, "demo/snap/**", 0, None, None);
    assert_eq!(issued, Ok(1), "one leg: the link's peer");
    {
        let leg = leg.lock().unwrap();
        assert!(
            leg.replies.is_empty() && !leg.ended,
            "CONTROL: nothing is delivered before a step"
        );
    }
    until(&engine, "the snapshot to end", || leg.lock().unwrap().ended);
    assert_eq!(keys(&leg), ["demo/snap/a", "demo/snap/b"]);
    assert!(
        leg.lock()
            .unwrap()
            .replies
            .iter()
            .all(|(kind, _, payload)| *kind != ReplyKind::Err && payload.is_empty()),
        "a token is a reply with no payload"
    );
}

/// A snapshot asked of a closed session is refused as closed, its callback dropped in the call with
/// no reply: it is not answered as one that reached nobody.
#[test]
fn a_snapshot_on_a_closed_session_is_refused_as_closed() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    SessionDrive::close(&*engine);
    let (issued, leg) = ask(&engine, "demo/snap/**", 0, None, None);
    assert_eq!(issued, Err(Refusal::Closed));
    let leg = leg.lock().unwrap();
    assert!(
        leg.replies.is_empty() && leg.ended,
        "its callback was dropped in the call, with no reply"
    );
}

/// A snapshot of the link's peer alone holds the session once to find it open, once to hold its
/// leg and once to find no face left, and its asker's own leg ends in that last hold: none is
/// taken after the walk only to end it. The CONTROL is the snapshot's end, which says it was
/// asked. Turned red by the asker's leg ended in a hold of its own once the issue returned.
#[test]
fn a_snapshot_of_one_peer_ends_its_askers_leg_in_the_walks_last_hold() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    let takes = || engine.takes.core.load(Ordering::SeqCst);
    let before = takes();
    let (issued, leg) = ask(&engine, "demo/snap/**", 0, None, None);
    let held = takes() - before;
    assert_eq!(issued, Ok(1), "one leg: the link's peer");
    assert_eq!(
        held, 3,
        "the open session, the face's leg and the walk's end"
    );
    until(&engine, "CONTROL: the snapshot to end", || {
        leg.lock().unwrap().ended
    });
}

/// A snapshot its DeclFinal ends is handed out by the delivery of the read that read the DeclFinal:
/// no read returns with the ended snapshot still to hand out, and its token comes back before its
/// end. The CONTROL is the leg before the first read: open, with no end owed. Turned red by a
/// declaration's dispatch that leaves the engine's word of ended gets unset (`note_ended_gets` in
/// `CoopEngine::dispatch_records`): the end then waits for a later look at the face, which a face
/// that brings nothing more makes no sooner than its life or the snapshot's deadline is due.
#[cfg(all(feature = "std", not(wz_round)))]
#[test]
fn a_snapshot_its_final_ends_is_handed_out_by_the_read_that_read_the_final() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    router.send(Command::HoldToken(14, "demo/snap/a"));
    until(&engine, "the router to hold its token", || {
        router.seen(|s| s.held == 1)
    });
    let (issued, leg) = ask(&engine, "demo/snap/**", 0, None, None);
    assert_eq!(issued, Ok(1), "one leg: the link's peer");
    assert!(
        !leg.lock().unwrap().ended && !engine.owes_ended_get(),
        "CONTROL: the leg is open and no end is owed before a read"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while !leg.lock().unwrap().ended {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the snapshot to end"
        );
        let _ = SessionDrive::read(&*engine, false);
        assert!(
            !engine.owes_ended_get(),
            "the read that ended the snapshot left its end to a later look"
        );
    }
    assert_eq!(keys(&leg), ["demo/snap/a"]);
}

/// A snapshot of a key nothing is alive on ends with the DeclFinal alone: no reply, no timeout.
#[test]
fn a_snapshot_of_nothing_alive_ends_with_the_final_alone() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    router.send(Command::HoldToken(13, "other/held"));
    until(&engine, "the router to hold its token", || {
        router.seen(|s| s.held == 1)
    });
    let (issued, leg) = ask(&engine, "demo/nothing/**", 0, None, None);
    assert_eq!(issued, Ok(1));
    until(&engine, "the snapshot to end", || leg.lock().unwrap().ended);
    assert!(leg.lock().unwrap().replies.is_empty());
}

/// A snapshot the router never answers ends at its deadline with zenoh's timeout reply, swept by
/// the step that comes due. The CONTROL is the leg halfway, still open, and the Interest, which
/// did reach the router.
#[test]
fn a_snapshot_nobody_answers_ends_at_its_deadline() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    router.send(Command::MuteInterests);
    until(&engine, "the router to go quiet", || {
        router.seen(|s| s.settled)
    });
    let before = router.seen(|s| s.interests);
    let asked = Instant::now();
    let (issued, leg) = ask(&engine, "demo/snap/a", 300, None, None);
    assert_eq!(issued, Ok(1));
    while asked.elapsed() < Duration::from_millis(150) {
        let _ = SessionDrive::read(&*engine, false);
    }
    assert!(
        !leg.lock().unwrap().ended,
        "CONTROL: open before its deadline"
    );
    until(&engine, "the deadline", || leg.lock().unwrap().ended);
    let took = asked.elapsed();
    assert!(took >= Duration::from_millis(300), "ended early: {took:?}");
    let replies = leg.lock().unwrap().replies.clone();
    assert_eq!(replies.len(), 1, "{replies:?}");
    assert_eq!(replies[0].0, ReplyKind::Err);
    assert_eq!(replies[0].2, b"Timeout");
    assert_eq!(
        router.seen(|s| s.interests),
        before + 1,
        "the Interest went out"
    );
}

/// A snapshot told of its deadline silently, as a zenoh-pico liveliness get is, ends at its
/// deadline with the drop of its callback alone: no reply, the timeout's included. The CONTROL is
/// the leg halfway, still open, and the Interest, which went out; the snapshot told by reply is
/// `a_snapshot_nobody_answers_ends_at_its_deadline`. Run in the simulated world, whose clock the
/// test moves, so the verdict reads no wall clock. Turned red by the snapshot's row begun without
/// the `told` it was asked with, or by the deliveries beginning a call for a timeout they do not
/// hand, which holds the retired row and its callback for good.
#[test]
fn a_snapshot_told_silently_ends_at_its_deadline_with_no_reply() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        settle(&sim, &router, &engine, Command::MuteInterests);
        let before = router.seen(|s| s.interests);
        let asked = sim.clock().now_us();
        let (issued, leg) = ask_told(
            &engine,
            "demo/snap/a",
            300,
            DeadlineTold::Silent,
            None,
            None,
        );
        assert_eq!(issued, Ok(1));
        sim.steps_with_time(&engine, 10, "half the deadline", || {
            sim.clock().now_us() - asked >= 150_000
        });
        assert!(
            !leg.lock().unwrap().ended,
            "CONTROL: open before its deadline"
        );
        sim.steps_with_time(&engine, 10, "the deadline", || leg.lock().unwrap().ended);
        let took = sim.clock().now_us() - asked;
        assert!(took >= 300_000, "ended early: {took} us");
        let replies = leg.lock().unwrap().replies.clone();
        assert!(replies.is_empty(), "{replies:?}");
        assert_eq!(
            router.seen(|s| s.interests),
            before + 1,
            "the Interest went out"
        );
    });
}

/// A session that has handed out every `u32` interest id asks no face: the snapshot is issued on
/// no leg, rather than on one whose Interest carries an id a standing Interest may hold. The
/// CONTROL is the same ask before the ids are spent, which issues its leg.
#[test]
fn a_snapshot_asks_no_face_once_the_interest_ids_are_spent() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    router.send(Command::MuteInterests);
    until(&engine, "the router to go quiet", || {
        router.seen(|s| s.settled)
    });
    let (issued, _open_leg) = ask(&engine, "demo/snap/a", 0, None, None);
    assert_eq!(issued, Ok(1), "CONTROL: one leg while ids remain");
    engine.spend_interest_ids();
    let (issued, leg) = ask(&engine, "demo/snap/b", 0, None, None);
    assert_eq!(issued, Ok(0), "no face is asked once the ids are spent");
    assert!(leg.lock().unwrap().replies.is_empty());
}

/// A cancelled token ends the snapshot's leg at once, though nothing steps the session: `cancel`
/// returns only once the leg's callback is dropped.
#[test]
fn a_cancelled_snapshot_ends_without_a_step() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    router.send(Command::MuteInterests);
    until(&engine, "the router to go quiet", || {
        router.seen(|s| s.settled)
    });
    let token = CancellationToken::new().expect("a token place is free");
    let fan = register_fan(&token)
        .expect("the test's heap")
        .expect("a fresh token registers");
    let (issued, leg) = ask(&engine, "demo/snap/a", 0, Some(&fan), Some(fan.clone()));
    drop(fan);
    assert_eq!(issued, Ok(1));
    assert!(
        !leg.lock().unwrap().ended,
        "CONTROL: open before the cancel"
    );
    token.cancel();
    let leg = leg.lock().unwrap();
    assert!(leg.ended, "cancel returns once the leg is over");
    assert!(leg.replies.is_empty(), "{:?}", leg.replies);
    assert_eq!(token.active(), 0);
}

/// A snapshot whose link goes ends with it, long before its deadline: the peer that owed its
/// DeclFinal is gone.
#[test]
fn a_snapshot_ends_with_its_link() {
    let router = Router::start(CatchAll::None);
    let engine = open(&router);
    router.send(Command::MuteInterests);
    until(&engine, "the router to go quiet", || {
        router.seen(|s| s.settled)
    });
    let before = router.seen(|s| s.interests);
    let (issued, leg) = ask(&engine, "demo/snap/a", 0, None, None);
    assert_eq!(issued, Ok(1));
    until(&engine, "the Interest to reach the router", || {
        router.seen(|s| s.interests) == before + 1
    });
    router.send(Command::Close);
    until(&engine, "the leg to end with the link", || {
        leg.lock().unwrap().ended
    });
    assert!(leg.lock().unwrap().replies.is_empty());
}
