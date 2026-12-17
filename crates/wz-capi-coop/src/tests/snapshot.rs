// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The liveliness get: the session asks the router which tokens are alive, each answers as a
//! reply carrying the token's key, and the leg ends when the router's DeclFinal comes, its
//! deadline passes, its token is cancelled or its link goes, each time as the drop of its
//! callback. Each test runs in the simulated world (`tests::sim`) under each seed of its list.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use wz_capi_port::cancellation::{CancellationToken, TokenRef};
use wz_capi_port::{Refusal, ReplyCallback, SessionDrive, WireKey};
use wz_session_core::limit_binding::Quota;
use wz_session_core::reply_sink::{DeadlineTold, ReplyKind, ReplyRef};

use super::get::settle;
use super::sim::{each_seed, Sim};
use super::{CatchAll, Command};
use crate::{CoopConfig, CoopLinks, Session};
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

/// Ask which tokens are alive on `keyexpr`, under `token` when there is one, its legs recorded in
/// what is returned. Its deadline is told by reply.
fn ask<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &Session<L, C>,
    keyexpr: &str,
    timeout_ms: u32,
    token: Option<TokenRef>,
) -> (Result<usize, Refusal>, Arc<Mutex<Leg>>) {
    ask_told(engine, keyexpr, timeout_ms, DeadlineTold::Reply, token)
}

/// [`ask`], its deadline told as `told` says.
fn ask_told<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &Session<L, C>,
    keyexpr: &str,
    timeout_ms: u32,
    told: DeadlineTold,
    token: Option<TokenRef>,
) -> (Result<usize, Refusal>, Arc<Mutex<Leg>>) {
    let leg = Arc::new(Mutex::new(Leg::default()));
    let seen = leg.clone();
    let ends = Ends(seen);
    let callback = ReplyCallback::shared(move |view: &ReplyRef<'_>| {
        ends.0.lock().unwrap().replies.push((
            view.kind,
            view.keyexpr.to_owned(),
            view.payload.to_vec(),
        ));
    });
    let issued = engine.get(
        wz_capi_port::GetAsk {
            keyexpr,
            wire: &WireKey::literal(),
            of: wz_capi_port::GetOf::Tokens { timeout_ms, told },
        },
        token,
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
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        router.send(Command::HoldToken(10, "demo/snap/a"));
        router.send(Command::HoldToken(11, "demo/snap/b"));
        router.send(Command::HoldToken(12, "other/c"));
        sim.reads_until(&engine, "the router to hold its tokens", || {
            router.seen(|s| s.held == 3)
        });
        let (issued, leg) = ask(&engine, "demo/snap/**", 0, None);
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        {
            let leg = leg.lock().unwrap();
            assert!(
                leg.replies.is_empty() && !leg.ended,
                "CONTROL: nothing is delivered before a step"
            );
        }
        sim.reads_until(&engine, "the snapshot to end", || leg.lock().unwrap().ended);
        assert_eq!(keys(&leg), ["demo/snap/a", "demo/snap/b"]);
        assert!(
            leg.lock()
                .unwrap()
                .replies
                .iter()
                .all(|(kind, _, payload)| *kind != ReplyKind::Err && payload.is_empty()),
            "a token is a reply with no payload"
        );
    });
}

/// A token the router answers a snapshot with on a key outside the asked one is handed on by a
/// session that reads reply keys as zenoh does, which hands each token on unjudged, and dropped by
/// one that reads them as zenoh-pico does, which judges each against the asked key; the token on
/// the asked key comes back to both. Turned red by the snapshot's legs accepting every token in
/// zenoh-pico's dialect, or judging them in zenoh's.
#[test]
fn a_pico_dialect_snapshot_drops_a_token_off_its_key() {
    each_seed(|seed| {
        use wz_session_core::reply_acceptance::ReplyKeyDialect;
        for (dialect, expected) in [
            (ReplyKeyDialect::Zenoh, vec!["demo/snap/a", "other/stray"]),
            (ReplyKeyDialect::Pico, vec!["demo/snap/a"]),
        ] {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(CoopConfig {
                reply_keys: dialect,
                ..sim.config()
            });
            // Both tokens are held before the ask, whose Interest the stand-in reads as the world turns.
            router.send(Command::StrayToken(11, "other/stray"));
            router.send(Command::HoldToken(10, "demo/snap/a"));
            sim.reads_until(&engine, "the router to hold its token", || {
                router.seen(|s| s.held == 1)
            });
            let (issued, leg) = ask(&engine, "demo/snap/**", 0, None);
            assert_eq!(issued, Ok(1), "one leg: the link's peer");
            sim.reads_until(&engine, "the snapshot to end", || leg.lock().unwrap().ended);
            assert_eq!(keys(&leg), expected, "{dialect:?}");
        }
    });
}

/// A session whose ABI answers its own liveliness gets (`CoopConfig::liveliness_to_self`) hands a
/// snapshot each of its own tokens on the asked key before the get returns, from a leg of its own,
/// beside the router's token; its token on another key, and the one it retracted, are not handed.
/// The CONTROL is a session whose ABI does not, zenoh-pico's, handed the router's token alone from
/// its one leg. Turned red by a snapshot that holds no leg on the session itself, or a walk of the
/// session's tokens that reads past the asked key or hands a retracted token.
#[cfg(feature = "liveliness-to-self")]
#[test]
fn a_session_that_answers_itself_hands_a_snapshot_its_own_tokens() {
    each_seed(|seed| {
        for to_self in [true, false] {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(CoopConfig {
                liveliness_to_self: to_self.then_some(crate::LivelinessToSelf),
                ..sim.config()
            });
            let declare = |key: &str| {
                engine
                    .declare_entity_on_wire(
                        key,
                        WireKey::literal(),
                        None,
                        wz_capi_port::EntityOrder::token(),
                    )
                    .map(|declared| declared.id)
                    .expect("the engine has liveliness")
            };
            let _own = declare("demo/snap/own");
            let _elsewhere = declare("other/own");
            let gone = declare("demo/snap/gone");
            engine.undeclare_entity(gone);
            router.send(Command::HoldToken(10, "demo/snap/peer"));
            sim.reads_until(&engine, "the router to hold its token", || {
                router.seen(|s| s.held == 1)
            });
            let (issued, leg) = ask(&engine, "demo/snap/**", 0, None);
            let own: &[&str] = if to_self { &["demo/snap/own"] } else { &[] };
            assert_eq!(
                issued,
                Ok(1 + usize::from(to_self)),
                "the link's peer, and the session itself where it answers"
            );
            assert_eq!(
                keys(&leg),
                own,
                "the session's own tokens are handed before the get returns"
            );
            sim.reads_until(&engine, "the snapshot to end", || leg.lock().unwrap().ended);
            let mut expected = own.to_vec();
            expected.push("demo/snap/peer");
            assert_eq!(keys(&leg), expected, "liveliness_to_self {to_self}");
        }
    });
}

/// A snapshot asked of a closed session is refused as closed, its callback dropped in the call with
/// no reply: it is not answered as one that reached nobody.
#[test]
fn a_snapshot_on_a_closed_session_is_refused_as_closed() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        SessionDrive::close(&*engine);
        let (issued, leg) = ask(&engine, "demo/snap/**", 0, None);
        assert_eq!(issued, Err(Refusal::Closed));
        let leg = leg.lock().unwrap();
        assert!(
            leg.replies.is_empty() && leg.ended,
            "its callback was dropped in the call, with no reply"
        );
    });
}

/// A snapshot of the link's peer alone is issued by the walk a query's get is: it holds its leg,
/// finds that no other link is up and ends its asker's own leg in one hold of the session, the leg
/// being its last. The CONTROL is the snapshot's end, which says it was asked. Turned red by a
/// snapshot that holds the session of its own to find it open before the walk, or that ends its
/// asker's leg in a hold taken after its last leg (`Session::ask_legs`).
#[test]
fn a_snapshot_of_one_peer_holds_the_session_once_for_its_leg() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let takes = || engine.takes.core.load(Ordering::SeqCst);
        let before = takes();
        let (issued, leg) = ask(&engine, "demo/snap/**", 0, None);
        let held = takes() - before;
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        assert_eq!(
            held, 1,
            "one hold for the leg, the walk's end and the asker's own leg"
        );
        sim.reads_until(&engine, "CONTROL: the snapshot to end", || {
            leg.lock().unwrap().ended
        });
    });
}

/// The session's table of snapshots holds `MAX_PENDING_LIVELINESS_GETS` of them: a snapshot past
/// it is refused whole as a table that is full, its callback dropped in the call and no Interest
/// sent, as zenoh-pico refuses a liveliness get it cannot register. The CONTROL is the first
/// snapshot, held and sent. Turned red by a snapshot whose row is begun at its first leg with no
/// look at the table before the walk, which answers `Ok(0)`, a snapshot that reached nobody.
#[test]
fn a_snapshot_past_its_table_is_refused_whole_and_sends_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits = super::entity_tables::lowered(|l| {
            l.select_max_pending_liveliness_gets(Quota::at_most(1))
        });
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(CoopConfig {
            limits,
            ..sim.config()
        });
        settle(&sim, &router, &engine, Command::MuteInterests);
        let before = router.seen(|s| s.interests);
        let (issued, _first) = ask_told(&engine, "demo/snap/a", 300, DeadlineTold::Reply, None);
        assert_eq!(
            issued,
            Ok(1),
            "CONTROL: the one row holds the first snapshot"
        );
        sim.reads_until(&engine, "the first Interest to reach the router", || {
            router.seen(|s| s.interests) == before + 1
        });

        let (refused, second) = ask_told(&engine, "demo/snap/b", 300, DeadlineTold::Reply, None);
        assert_eq!(
            refused,
            Err(Refusal::TableFull),
            "refused whole, not answered as a snapshot that reached nobody"
        );
        {
            let seen = second.lock().unwrap();
            assert!(
                seen.ended && seen.replies.is_empty(),
                "its callback was dropped in the call, with no reply"
            );
        }
        sim.rest(&engine);
        assert_eq!(
            router.seen(|s| s.interests),
            before + 1,
            "no Interest was sent for it"
        );
    });
}

/// A snapshot its DeclFinal ends is handed out by the read that read the DeclFinal: no read
/// returns with the ended snapshot still to hand out, and its token comes back before its end. The
/// CONTROL is the leg before the first read: open, with no end owed. Turned red by a declaration's
/// dispatch whose hold's end of the snapshot is not handed out after it (`Session::end_held` in
/// `direct`'s `declare`): the end then waits for a later look
/// at the face, which a face that brings nothing more makes no sooner than its life or the
/// snapshot's deadline is due.
#[cfg(feature = "std")]
#[test]
fn a_snapshot_its_final_ends_is_handed_out_by_the_read_that_read_the_final() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        router.send(Command::HoldToken(14, "demo/snap/a"));
        sim.reads_until(&engine, "the router to hold its token", || {
            router.seen(|s| s.held == 1)
        });
        let (issued, leg) = ask(&engine, "demo/snap/**", 0, None);
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        assert!(
            !leg.lock().unwrap().ended && !engine.owes_ended_get(),
            "CONTROL: the leg is open and no end is owed before a read"
        );
        sim.reads_until(&engine, "the snapshot to end", || {
            assert!(
                !engine.owes_ended_get(),
                "the read that ended the snapshot left its end to a later look"
            );
            leg.lock().unwrap().ended
        });
        assert_eq!(keys(&leg), ["demo/snap/a"]);
    });
}

/// A snapshot of a key nothing is alive on ends with the DeclFinal alone: no reply, no timeout.
#[test]
fn a_snapshot_of_nothing_alive_ends_with_the_final_alone() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        router.send(Command::HoldToken(13, "other/held"));
        sim.reads_until(&engine, "the router to hold its token", || {
            router.seen(|s| s.held == 1)
        });
        let (issued, leg) = ask(&engine, "demo/nothing/**", 0, None);
        assert_eq!(issued, Ok(1));
        sim.reads_until(&engine, "the snapshot to end", || leg.lock().unwrap().ended);
        assert!(leg.lock().unwrap().replies.is_empty());
    });
}

/// A snapshot the router never answers ends at its deadline with zenoh's timeout reply, swept by
/// the step that comes due. The CONTROL is the leg halfway, still open, and the Interest, which
/// did reach the router.
#[test]
fn a_snapshot_nobody_answers_ends_at_its_deadline() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        settle(&sim, &router, &engine, Command::MuteInterests);
        let before = router.seen(|s| s.interests);
        let asked = sim.clock().now_us();
        let (issued, leg) = ask(&engine, "demo/snap/a", 300, None);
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
        assert_eq!(replies.len(), 1, "{replies:?}");
        assert_eq!(replies[0].0, ReplyKind::Err);
        assert_eq!(replies[0].2, b"Timeout");
        assert_eq!(
            router.seen(|s| s.interests),
            before + 1,
            "the Interest went out"
        );
    });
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
        let (issued, leg) = ask_told(&engine, "demo/snap/a", 300, DeadlineTold::Silent, None);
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

/// A snapshot is asked under the Interest id its row names (`snapshot_interest_of`), in the range
/// no other Interest of the session takes, and not under one its link's counter hands out: a
/// session that has spent every counted id still asks its face. The CONTROL is the same ask before
/// the ids are spent. Turned red by a snapshot's leg that takes its id from the link's counter
/// (`alloc_next_interest_id`), which a spent counter refuses.
#[test]
fn a_snapshot_is_asked_once_the_links_interest_ids_are_spent() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        settle(&sim, &router, &engine, Command::MuteInterests);
        let (issued, _open_leg) = ask(&engine, "demo/snap/a", 0, None);
        assert_eq!(issued, Ok(1), "CONTROL: one leg while ids remain");
        engine.spend_interest_ids();
        let before = router.seen(|s| s.interests);
        let (issued, _leg) = ask(&engine, "demo/snap/b", 0, None);
        assert_eq!(issued, Ok(1), "the face is asked under the row's own id");
        sim.reads_until(&engine, "the Interest to go out", || {
            router.seen(|s| s.interests) > before
        });
    });
}

/// A cancelled token ends the snapshot's leg at once, though nothing steps the session: `cancel`
/// returns only once the leg's callback is dropped.
#[test]
fn a_cancelled_snapshot_ends_without_a_step() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        settle(&sim, &router, &engine, Command::MuteInterests);
        let token = CancellationToken::new().expect("a token place is free");
        let (issued, leg) = ask(
            &engine,
            "demo/snap/a",
            0,
            Some(TokenRef::shared(token.clone())),
        );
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
    });
}

/// A snapshot whose link goes ends with it, long before its deadline: the peer that owed its
/// DeclFinal is gone. A client answers its peer's Close and stands closing until its closing
/// wait ends, so the reads spend their waits on the clock and the leg ends within that wait.
#[cfg(feature = "get-legs-by-face")]
#[test]
fn a_snapshot_ends_with_its_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        settle(&sim, &router, &engine, Command::MuteInterests);
        let before = router.seen(|s| s.interests);
        let (issued, leg) = ask(&engine, "demo/snap/a", 0, None);
        assert_eq!(issued, Ok(1));
        sim.reads_until(&engine, "the Interest to reach the router", || {
            router.seen(|s| s.interests) == before + 1
        });
        router.send(Command::Close);
        let closed_at = sim.clock().now_us();
        sim.spend_idle_waits();
        sim.reads_until(&engine, "the leg to end with the link", || {
            leg.lock().unwrap().ended
        });
        let took_us = sim.clock().now_us() - closed_at;
        assert!(
            took_us < 1_000_000,
            "the leg ended {took_us} us after the Close, not with the link"
        );
        assert!(leg.lock().unwrap().replies.is_empty());
    });
}

/// A snapshot of a session opened from zenoh's configuration document: a current interest, which
/// the document's `routing/interests/timeout` ends where no peer has.
#[cfg(feature = "open-plan")]
mod under_a_document {
    use wz_open_plan::open_plan::{dial_role, OpenPlan, StatedEndpoints};
    use wz_session_core::policy::Original;
    use wz_session_core::session_init_params::TxQueueConf;

    use super::*;
    use crate::open_plan::{CoopBuild, CoopChoices, PlannedOpen};
    use crate::InterestTimeout;

    /// How far the clock moves between two looks at the snapshot, in milliseconds.
    const LOOK_MS: u32 = 100;

    /// What the looks may add to the instant a snapshot ended: the wait of one step and the
    /// clock's move after it, for the look before the end and the one that finds it.
    const LOOKS_MS: u64 = 4 * LOOK_MS as u64;

    std::thread_local! {
        /// The warnings of the session's own work this thread wrote since it last read them.
        static WARNED: core::cell::RefCell<Vec<String>> =
            const { core::cell::RefCell::new(Vec::new()) };
    }

    /// Keeps each warning for the thread that wrote it: a simulated session is stepped by its
    /// test's thread alone, and the binary's other tests write to the same sink.
    struct ByThread;

    impl wz_session_core::diag::Sink for ByThread {
        fn write(
            &self,
            level: wz_session_core::diag::Level,
            target: &str,
            args: core::fmt::Arguments<'_>,
        ) {
            if (level, target)
                == (
                    wz_session_core::diag::Level::Warn,
                    wz_session_core::diag::SESSION_TARGET,
                )
            {
                WARNED.with(|warned| warned.borrow_mut().push(args.to_string()));
            }
        }

        fn flush(&self) {}
    }

    /// Have the warnings of the process reach [`WARNED`].
    fn keep_warnings() {
        static LOGGER: wz_session_core::diag::Logger<ByThread> =
            wz_session_core::diag::Logger::new(ByThread);
        static INSTALLED: std::sync::Once = std::sync::Once::new();
        INSTALLED.call_once(|| {
            assert_eq!(wz_session_core::diag::install(&LOGGER), Ok(()));
            wz_session_core::diag::set_level(Some(wz_session_core::diag::Level::Warn));
        });
    }

    /// The wait a client opened from a document with `routing` gives its current interests.
    fn stated_by(routing: &str) -> Option<InterestTimeout> {
        let plan = OpenPlan::resolve::<CoopBuild>(
            dial_role::<CoopBuild>(Some("client")),
            StatedEndpoints {
                connect: vec!["udp/127.0.0.1:7447".into()],
                listen: Vec::new(),
            },
            Some(&format!(r#"{{ mode: "client"{routing} }}"#)),
            Original::ZenohC,
        )
        .expect("a document this engine reads");
        let choices = CoopChoices {
            tx_queue: TxQueueConf::of_snapshot(&plan.session_policy, &plan.session_limits),
            idle_wait_ms: 100,
            initial_final: crate::InitialFinal::EVERY_PEER_LINK,
            reply_keys: Default::default(),
            wire_dialect: Default::default(),
            liveliness_to_self: None,
            clock_moves: None,
            lease_beside_read: None,
        };
        PlannedOpen::of(plan, choices)
            .expect("a plan this engine opens")
            .config
            .interest_timeout
    }

    /// How a snapshot that gives itself `timeout_ms` ended, in a session whose current interests
    /// wait `bound`, under a peer that answers or, where `silent`, never does: after how many
    /// milliseconds, and the payload of each error it was handed.
    fn ended(
        seed: u64,
        bound: Option<InterestTimeout>,
        timeout_ms: u32,
        silent: bool,
    ) -> (u64, Vec<Vec<u8>>) {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(CoopConfig {
            interest_timeout: bound,
            ..sim.config()
        });
        if silent {
            settle(&sim, &router, &engine, Command::MuteInterests);
        }
        let before = router.seen(|seen| seen.interests);
        let asked = sim.clock().now_us();
        let (issued, leg) = ask(&engine, "demo/snap/a", timeout_ms, None);
        assert_eq!(issued, Ok(1));
        sim.rest(&engine);
        assert_eq!(
            router.seen(|seen| seen.interests),
            before + 1,
            "CONTROL: the Interest went out"
        );
        sim.steps_with_time(&engine, LOOK_MS, "the snapshot's end", || {
            leg.lock().unwrap().ended
        });
        let took = (sim.clock().now_us() - asked) / 1_000;
        let errors = leg
            .lock()
            .unwrap()
            .replies
            .iter()
            .map(|(kind, _, payload)| {
                assert_eq!(*kind, ReplyKind::Err, "no token is alive");
                payload.clone()
            })
            .collect();
        (took, errors)
    }

    /// A snapshot nobody answers ends with no reply once the document's wait has passed, upstream's
    /// ten seconds where the document states none, and by its own timeout, which it is told of,
    /// where that comes first or with it. The CONTROLs are a peer that answers, whose Final ends
    /// it at once, and a session opened with no document, whose snapshot waits its whole timeout.
    /// Turned red by `ask_legs` leaving the session's bound unread, ending a snapshot by it with a
    /// timeout told, or taking it where the snapshot's own timeout is no later. The log is warned
    /// of the silent ends alone, each once with the wait that passed; turned red by
    /// `retire_gets_by` warning of none, or of an end its caller is told of.
    #[test]
    fn a_snapshot_nobody_answers_ends_silently_at_the_documents_wait() {
        const TOLD: &[&[u8]] = &[b"Timeout"];
        const SILENT: &[&[u8]] = &[];
        let two_seconds = ", routing: { interests: { timeout: 2000 } }";
        keep_warnings();
        each_seed(|seed| {
            WARNED.take();
            let (took, errors) = ended(seed, stated_by(two_seconds), 60_000, false);
            assert_eq!((took, errors.len()), (0, 0), "CONTROL: a peer that answers");
            assert_eq!(WARNED.take(), [""; 0], "CONTROL: a peer that answers");
            for (case, bound, timeout_ms, at_ms, told) in [
                ("CONTROL: no document", None, 60_000, 60_000, TOLD),
                (
                    "a wait stated",
                    stated_by(two_seconds),
                    60_000,
                    2_000,
                    SILENT,
                ),
                ("a wait unstated", stated_by(""), 60_000, 10_000, SILENT),
                (
                    "a timeout before it",
                    stated_by(two_seconds),
                    1_000,
                    1_000,
                    TOLD,
                ),
                (
                    "a timeout with it",
                    stated_by(two_seconds),
                    2_000,
                    2_000,
                    TOLD,
                ),
            ] {
                let (took, errors) = ended(seed, bound, timeout_ms, true);
                assert!(
                    (at_ms..=at_ms + LOOKS_MS).contains(&took),
                    "{case}: ended after {took} ms"
                );
                assert_eq!(errors, told, "{case}");
                let warned = WARNED.take();
                if told == SILENT {
                    assert_eq!(warned.len(), 1, "{case}: {warned:?}");
                    assert!(
                        warned[0].ends_with(&format!(" within {at_ms} ms")),
                        "{case}: {warned:?}"
                    );
                } else {
                    assert_eq!(warned, [""; 0], "{case}");
                }
            }
        });
    }
}
