// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The keep-alives of a session sent beside its read (`CoopEngine::lease_turn`): a turn with no
//! read at all sends the KeepAlive of each tick the line was silent in, once, and a session whose
//! config leaves its keep-alives to the read, or that is closed, refuses the turn. And the windows
//! the session's senders pace for the thread that makes those turns (`CoopEngine::pace_batches`):
//! a burst made at one instant leaves in two datagrams, the first put and then the rest by the
//! thread's turn, where the same session's burst before it paced them was a datagram a put.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{SessionDrive, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;

use super::sim::{each_seed, Sim, SimEngine, StandIn, STAND_IN_AT};
use super::CatchAll;
use crate::{CoopConfig, LeaseBesideRead, LeaseTurnRefused};

/// The lease the session advertises, short so the ticks pass in a few moves of the clock.
const LEASE_MS: u64 = 600;

/// Turns of the keep-alives, each where the last said the next is owed, with no read between them:
/// a KeepAlive leaves for each silent tick, each turn reaches the face, and a second turn at the
/// same instant ends no tick again. The first tick may have spoken in the bring-up; the three after
/// it are silent. Turned red by a turn that leaves the keep-alive to the read, one that owes its
/// next turn past the tick, or one that answers a tick it did not end.
#[test]
fn a_lease_turn_sends_the_keep_alive_of_each_silent_tick_with_no_read() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(CoopConfig {
            lease_ms: LEASE_MS,
            lease_beside_read: Some(LeaseBesideRead),
            ..sim.config()
        });
        let mut turn = engine
            .lease_turn()
            .expect("a session that sends them beside its read");
        let (mut sent, mut left) = (0, 0);
        for _ in 0..4 {
            assert!(
                (1..=LEASE_MS).contains(&turn.next_in_ms),
                "the next turn is owed within the tick: {}",
                turn.next_in_ms
            );
            sim.advance_ms(turn.next_in_ms);
            let before = sim.addressed_to(STAND_IN_AT);
            turn = engine.lease_turn().expect("the session is open");
            left += sim.addressed_to(STAND_IN_AT) - before;
            sent += turn.sent;
            let again = engine.lease_turn().expect("the session is open");
            assert_eq!(again.sent, 0, "a tick is ended once");
        }
        assert!(sent >= 3, "{sent} KeepAlives for four ticks with no read");
        assert!(
            left >= sent,
            "{sent} KeepAlives sent, {left} datagrams left"
        );
        SessionDrive::close(&*engine);
        assert_eq!(engine.lease_turn(), Err(LeaseTurnRefused::Closed));
    });
}

/// A session whose config leaves its keep-alives to its read refuses a turn beside it, and sends
/// nothing. Turned red by a turn that sends what the session's contract does not.
#[test]
fn a_session_whose_read_sends_its_keep_alives_refuses_a_lease_turn() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(CoopConfig {
            lease_ms: LEASE_MS,
            ..sim.config()
        });
        sim.advance_ms(LEASE_MS);
        let before = sim.addressed_to(STAND_IN_AT);
        assert_eq!(engine.lease_turn(), Err(LeaseTurnRefused::InRead));
        assert_eq!(sim.addressed_to(STAND_IN_AT), before, "nothing was sent");
    });
}

/// The key the paced windows' tests put on.
const PACED: &str = "demo/paced";

/// The puts of a burst, more than one so a batch is told apart from a datagram of one put.
const BURST: u8 = 5;

/// A wake that counts its calls in `woken`, as the thread's wake rings it.
fn counting(woken: &Arc<AtomicUsize>) -> Arc<dyn Fn() + Send + Sync> {
    let woken = Arc::clone(woken);
    Arc::new(move || {
        woken.fetch_add(1, Ordering::SeqCst);
    })
}

/// Put each of `puts` on [`PACED`] at the session's one face, the clock standing still: how many
/// datagrams left for the stand-in meanwhile.
fn burst(sim: &Sim, engine: &SimEngine, puts: core::ops::Range<u8>) -> usize {
    let before = sim.addressed_to(STAND_IN_AT);
    for n in puts {
        engine
            .publish_on_wire_all(
                PACED,
                &WireKey::literal(),
                &[n],
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the link carries");
    }
    sim.addressed_to(STAND_IN_AT) - before
}

/// How many puts on [`PACED`] reached `router`.
fn reached(router: &StandIn) -> usize {
    router.seen(|s| s.samples.iter().filter(|(key, _)| key == PACED).count())
}

/// A session that sends its keep-alives beside its read and batches its queue, its link to the
/// stand-in up and the world at rest.
fn paced_session(sim: &Sim) -> crate::EngineHold<SimEngine> {
    let engine = sim.open(CoopConfig {
        lease_ms: LEASE_MS,
        lease_beside_read: Some(LeaseBesideRead),
        ..sim.config()
    });
    sim.rest(&engine);
    engine
}

/// A burst at one instant on a session whose windows are paced leaves in two datagrams: the first
/// put at once, its link quiet, and the rest together by the one turn their wake owes, rung once.
/// The same session's burst before it paced them is a datagram a put, and after it ended them
/// is again. Every put reaches the stand-in. Turned red by a pace that reaches no face that is up
/// (`CoopEngine::pace_batches`'s walk), a turn that writes no window, or an end that leaves the
/// window paced.
#[test]
fn a_burst_on_a_paced_session_leaves_in_two_datagrams() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = paced_session(&sim);
        assert_eq!(
            burst(&sim, &engine, 0..BURST),
            usize::from(BURST),
            "CONTROL: a session nobody paces sends a datagram a put"
        );

        let woken = Arc::new(AtomicUsize::new(0));
        let limit = engine
            .pace_batches(counting(&woken))
            .expect("a session that sends its keep-alives beside its read");
        assert_eq!(limit, Some(sim.config().tx_queue.batching_time_limit_us));
        assert_eq!(
            burst(&sim, &engine, BURST..2 * BURST),
            1,
            "the first put leaves at once, the rest join its batch"
        );
        assert_eq!(woken.load(Ordering::SeqCst), 1, "the burst rings once");
        let before = sim.addressed_to(STAND_IN_AT);
        assert_eq!(engine.batch_turn(), Ok(1), "one face held what was owed");
        assert_eq!(
            sim.addressed_to(STAND_IN_AT) - before,
            1,
            "the rest leave together"
        );
        assert_eq!(engine.batch_turn(), Ok(0), "nothing is owed after it");

        engine.end_paced_batches().expect("the session is open");
        assert_eq!(
            burst(&sim, &engine, 2 * BURST..3 * BURST),
            usize::from(BURST),
            "a datagram a put once the windows are closed"
        );
        sim.turns_until("the stand-in to receive every put", || {
            reached(&router) == 3 * usize::from(BURST)
        });
        assert_eq!(woken.load(Ordering::SeqCst), 1);
    });
}

/// A link that comes up after the windows were paced is paced from its first send: the pace is
/// asked before the session's one face is up, and a burst once it is up leaves as on a face paced
/// when it was up. Turned red by a bring-up that does not give the new link the session's wake
/// (`DirectIo::bring_up`).
#[test]
fn a_link_that_comes_up_after_the_pace_is_paced() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_begun(CoopConfig {
            lease_ms: LEASE_MS,
            lease_beside_read: Some(LeaseBesideRead),
            ..sim.config()
        });
        assert_eq!(engine.faces_up(), 0, "CONTROL: no face is up yet");
        let woken = Arc::new(AtomicUsize::new(0));
        assert!(engine
            .pace_batches(counting(&woken))
            .expect("a session that sends its keep-alives beside its read")
            .is_some());
        sim.steps_until(&engine, 0, "the link to come up", || engine.faces_up() == 1);
        sim.rest(&engine);
        // What the bring-up's own sends left owed is written, and the burst below is on a link
        // the floor has passed since.
        engine.batch_turn().expect("the session is open");
        sim.advance_ms(1);
        let rung = woken.load(Ordering::SeqCst);

        assert_eq!(
            burst(&sim, &engine, 0..BURST),
            1,
            "the first put leaves at once, the rest join its batch"
        );
        assert_eq!(
            woken.load(Ordering::SeqCst),
            rung + 1,
            "the burst rings once"
        );
        assert_eq!(engine.batch_turn(), Ok(1));
        sim.turns_until("the stand-in to receive every put", || {
            reached(&router) == usize::from(BURST)
        });
    });
}

/// A session whose read sends its keep-alives refuses to pace its windows, which no thread beside
/// it would write, and its puts leave a datagram each; a session whose queue does not batch paces
/// none, answered as such, and nothing rings; a closed session refuses. Turned red by a pace
/// that takes a window no thread writes, or one that holds puts back on a queue that does not
/// batch.
#[test]
fn a_session_that_cannot_be_paced_refuses_the_pace() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let woken = Arc::new(AtomicUsize::new(0));
        let in_read = sim.open(CoopConfig {
            lease_ms: LEASE_MS,
            ..sim.config()
        });
        sim.rest(&in_read);
        assert_eq!(
            in_read.pace_batches(counting(&woken)).map(|_| ()),
            Err(LeaseTurnRefused::InRead)
        );
        assert_eq!(burst(&sim, &in_read, 0..BURST), usize::from(BURST));
        SessionDrive::close(&*in_read);
    });
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let woken = Arc::new(AtomicUsize::new(0));
        let mut config = CoopConfig {
            lease_ms: LEASE_MS,
            lease_beside_read: Some(LeaseBesideRead),
            ..sim.config()
        };
        config.tx_queue.batching = false;
        let unbatched = sim.open(config);
        sim.rest(&unbatched);
        assert_eq!(unbatched.pace_batches(counting(&woken)), Ok(None));
        assert_eq!(burst(&sim, &unbatched, 0..BURST), usize::from(BURST));
        assert_eq!(woken.load(Ordering::SeqCst), 0, "nothing rings");
        SessionDrive::close(&*unbatched);
        assert_eq!(
            unbatched.pace_batches(counting(&woken)),
            Err(LeaseTurnRefused::Closed)
        );
        assert_eq!(unbatched.batch_turn(), Err(LeaseTurnRefused::Closed));
    });
}
