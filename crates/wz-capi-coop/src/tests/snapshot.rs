// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The liveliness get: the session asks the router which tokens are alive, each answers as a
//! reply carrying the token's key, and the leg ends when the router's DeclFinal comes, its
//! deadline passes, its token is cancelled or its link goes, each time as the drop of its
//! callback. Each test runs in the simulated world (`tests::sim`) under each seed of its list.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use wz_capi_port::cancellation::{CancellationToken, TokenRef};
use wz_capi_port::{GetOf, Refusal, ReplyCallback, SessionDrive, WireKey};
use wz_host_sync::Mutex;
use wz_session_core::limit_binding::Quota;
use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
#[cfg(any(feature = "listen", not(feature = "get-to-peer")))]
use wz_session_core::session_zid::SessionZid;

use super::get::settle;
use super::sim::{each_seed, SetClock, Sim};
use super::{CatchAll, Command};
use crate::{CoopConfig, CoopLinks, Session};
use wz_runtime_coop::ClockSource;

/// What a leg's callback saw: each reply as its kind, key and payload, and whether the callback
/// has been dropped.
#[derive(Default)]
pub(super) struct Leg {
    pub(super) replies: Vec<(ReplyKind, String, Vec<u8>)>,
    pub(super) ended: bool,
}

/// Owned by the snapshot's callback, so it is marked ended when the callback is dropped.
struct Ends(Arc<Mutex<Leg>>);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.lock().ended = true;
    }
}

/// Ask which tokens are alive on `keyexpr`, under `token` when there is one, its legs recorded in
/// what is returned.
pub(super) fn ask<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &Session<L, C>,
    keyexpr: &str,
    timeout_ms: u32,
    token: Option<TokenRef>,
) -> (Result<usize, Refusal>, Arc<Mutex<Leg>>) {
    ask_of(engine, keyexpr, GetOf::tokens(timeout_ms), token)
}

/// [`ask`] of the node `node` alone.
#[cfg(any(feature = "listen", not(feature = "get-to-peer")))]
pub(super) fn ask_node<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &Session<L, C>,
    keyexpr: &str,
    node: SessionZid,
) -> (Result<usize, Refusal>, Arc<Mutex<Leg>>) {
    let of = GetOf::Tokens {
        timeout_ms: 0,
        target_peer: Some(node),
    };
    ask_of(engine, keyexpr, of, None)
}

/// Issue the get `of` states on `keyexpr`, its legs recorded in what is returned.
fn ask_of<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &Session<L, C>,
    keyexpr: &str,
    of: GetOf<'_>,
    token: Option<TokenRef>,
) -> (Result<usize, Refusal>, Arc<Mutex<Leg>>) {
    ask_running(engine, keyexpr, of, token, || ())
}

/// [`ask_of`], each call of its callback running `inside` first.
fn ask_running<L: CoopLinks + 'static, C: ClockSource + Clone + 'static>(
    engine: &Session<L, C>,
    keyexpr: &str,
    of: GetOf<'_>,
    token: Option<TokenRef>,
    inside: impl Fn() + Send + Sync + 'static,
) -> (Result<usize, Refusal>, Arc<Mutex<Leg>>) {
    let leg = Arc::new(Mutex::new(Leg::default()));
    let seen = leg.clone();
    let ends = Ends(seen);
    let callback = ReplyCallback::shared(move |view: &ReplyRef<'_>| {
        inside();
        ends.0
            .lock()
            .replies
            .push((view.kind, view.keyexpr.to_owned(), view.payload.to_vec()));
    });
    let issued = engine.issue_get(
        &wz_capi_port::GetOrder::plain(keyexpr, &WireKey::literal(), of),
        token,
        callback,
    );
    (issued, leg)
}

/// The keys the leg's replies came on, in order of their text.
pub(super) fn keys(leg: &Arc<Mutex<Leg>>) -> Vec<String> {
    let mut keys: Vec<String> = leg
        .lock()
        .replies
        .iter()
        .map(|(_, key, _)| key.clone())
        .collect();
    keys.sort();
    keys
}

/// A token alive on a key named by an id the session holds no key of is told to its snapshot as a
/// reply lost, after the token beside it. Turned red by a token let go of as it is read with its
/// snapshot told nothing (`registry::lend_token`), which takes what is left for all that is alive.
#[test]
fn a_token_on_a_key_the_session_cannot_read_is_told_to_its_snapshot() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        router.send(Command::HoldToken(10, "demo/snap/a"));
        router.send(Command::HoldToken(11, "demo/snap/b"));
        sim.reads_until(&engine, "the router to hold its tokens", || {
            router.seen(|s| s.held == 2)
        });
        let answers = || {
            let (issued, leg) = ask(&engine, "demo/snap/**", 0, None);
            assert_eq!(issued, Ok(1), "one leg: the link's peer");
            sim.reads_until(&engine, "the leg to end", || leg.lock().ended);
            let mut replies = core::mem::take(&mut leg.lock().replies);
            // The tokens come in no set order; an Err names no key and comes last.
            replies.sort_by(|(_, one, _), (_, two, _)| {
                (one.is_empty(), one).cmp(&(two.is_empty(), two))
            });
            replies
        };
        let alive = |key: &str| (ReplyKind::Put, key.to_owned(), Vec::new());
        assert_eq!(
            answers(),
            [alive("demo/snap/a"), alive("demo/snap/b")],
            "CONTROL: both are read"
        );
        sim.unname_next("demo/snap/a");
        let lost = (ReplyKind::Err, String::new(), b"Reply lost".to_vec());
        assert_eq!(answers(), [alive("demo/snap/b"), lost]);
    });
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
            let leg = leg.lock();
            assert!(
                leg.replies.is_empty() && !leg.ended,
                "CONTROL: nothing is delivered before a step"
            );
        }
        sim.reads_until(&engine, "the snapshot to end", || leg.lock().ended);
        assert_eq!(keys(&leg), ["demo/snap/a", "demo/snap/b"]);
        assert!(
            leg.lock()
                .replies
                .iter()
                .all(|(kind, _, payload)| *kind != ReplyKind::Err && payload.is_empty()),
            "a token is a reply with no payload"
        );
    });
}

/// Two snapshots of two tokens each are asked at once, by a program whose one thread reads, reads one
/// unit and polls in turn, each call of theirs lasting longer than a read waits, and the peer sends each
/// token and each end in a unit of its own. Each snapshot is told
/// its end by the read that handed it its last token, with the poll behind that read not waited for.
/// The CONTROL is when each token is handed: a read whose time is over hands no other. Turned red by a
/// read that leaves the end its link holds to the next one (`EventSink::takes_ends`).
#[cfg(all(
    feature = "listen",
    feature = "std",
    feature = "push",
    feature = "declare",
    not(feature = "threads")
))]
#[test]
fn a_snapshots_end_is_told_by_the_read_that_handed_its_last_token() {
    const LASTS_MS: u64 = 107;
    const POLL_MS: u64 = 8;
    const ROUNDS: usize = 4;
    type Told = Arc<Mutex<Vec<(&'static str, u64)>>>;
    /// Owned by a snapshot's callback, which notes when each token and the end were told.
    struct Notes {
        name: [&'static str; 2],
        clock: SetClock,
        from_us: u64,
        told: Told,
    }
    impl Notes {
        fn note(&self, what: &'static str) {
            let at_ms = (self.clock.now_us() - self.from_us) / 1_000;
            self.told.lock().push((what, at_ms));
        }
    }
    impl Drop for Notes {
        fn drop(&mut self) {
            self.note(self.name[1]);
        }
    }

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stream_stand_in();
        let engine = sim.open_ip(sim.stream_config());
        settle(&sim, &router, &engine, Command::MuteInterests);
        let before = router.seen(|s| s.interest_ids.len());

        let told = Told::default();
        let from_us = sim.clock().now_us();
        for name in [["a token", "a end"], ["b token", "b end"]] {
            let notes = Notes {
                name,
                clock: sim.clock(),
                from_us,
                told: told.clone(),
            };
            let callback = ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                notes.clock.advance_ms(LASTS_MS);
                notes.note(notes.name[0]);
            });
            let issued = engine.issue_get(
                &wz_capi_port::GetOrder::plain(
                    "demo/snap/**",
                    &WireKey::literal(),
                    GetOf::tokens(60_000),
                ),
                None,
                callback,
            );
            assert_eq!(issued, Ok(1), "one leg: the link's peer");
        }
        // The answers lie in the session's stream before the program reads.
        let turns = || (0..16).for_each(|_| sim.turn());
        turns();
        let asked = router.seen(|s| s.interest_ids[before..].to_vec());
        assert_eq!(asked.len(), 2, "CONTROL: the peer was asked twice");
        for interest in asked {
            for (id, key) in [(10, "demo/snap/a"), (11, "demo/snap/b")] {
                router.send(Command::AnswerTokenOf(interest, id, key));
                turns();
            }
            router.send(Command::EndAnswer(interest));
            turns();
        }
        assert!(told.lock().is_empty(), "CONTROL: nothing is read yet");
        for _ in 0..ROUNDS {
            for single in [false, true] {
                engine.read_took(single).expect("the session reads");
            }
            sim.advance_ms(POLL_MS);
        }
        let second = 2 * LASTS_MS + POLL_MS;
        assert_eq!(
            *told.lock(),
            [
                ("a token", LASTS_MS),
                ("a token", 2 * LASTS_MS),
                ("a end", 2 * LASTS_MS),
                ("b token", second + LASTS_MS),
                ("b token", second + 2 * LASTS_MS),
                ("b end", second + 2 * LASTS_MS),
            ],
            "seed {seed:#x}"
        );
    });
}

/// Two peers answer a snapshot with many tokens each, and the program's one thread steps the session:
/// a third node's value is heard within a round of the snapshot's calls, and the snapshot is told every
/// token. Turned red by a step that reads its link on past a call that took long
/// (`Session::step_ends`).
#[cfg(all(
    feature = "listen",
    feature = "push",
    feature = "declare",
    not(feature = "threads")
))]
#[test]
fn a_third_nodes_value_is_heard_within_a_round_of_a_snapshots_calls() {
    use core::net::{Ipv4Addr, SocketAddr};
    use wz_capi_port::SubscriberSink;
    use wz_session_core::sink::SampleRef;

    const LASTS_MS: u64 = 12;
    const TOKENS: [[&str; 8]; 2] = [
        [
            "demo/snap/a0",
            "demo/snap/a1",
            "demo/snap/a2",
            "demo/snap/a3",
            "demo/snap/a4",
            "demo/snap/a5",
            "demo/snap/a6",
            "demo/snap/a7",
        ],
        [
            "demo/snap/b0",
            "demo/snap/b1",
            "demo/snap/b2",
            "demo/snap/b3",
            "demo/snap/b4",
            "demo/snap/b5",
            "demo/snap/b6",
            "demo/snap/b7",
        ],
    ];
    const THIRD: &str = "demo/third";
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let hosts = [(3, 0xc1), (5, 0xc2), (7, 0xc3)]
            .map(|(n, zid)| (SocketAddr::from((Ipv4Addr::new(10, 0, 0, n), 7447)), zid));
        let peers = hosts.map(|(at, zid)| sim.tcp_stand_in(at, zid, CatchAll::None));
        let engine = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    whatami: wz_session_core::WhatAmI::Peer,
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
                    wz_session_core::locality::Locality::Any,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        into.lock().push(clock.now_us());
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        for (peer, keys) in peers.iter().zip(TOKENS) {
            for (id, key) in (10..).zip(keys) {
                peer.send(Command::HoldToken(id, key));
            }
        }
        sim.rest(&engine);

        let clock = sim.clock();
        let inside = move || clock.advance_ms(LASTS_MS);
        let (issued, leg) =
            ask_running(&engine, "demo/snap/*", GetOf::tokens(60_000), None, inside);
        assert_eq!(issued, Ok(3));
        let clock = sim.clock();
        let ended = || leg.lock().ended;
        let mut puts = Vec::new();
        let mut steps = 0;
        while !ended() || heard.lock().len() < puts.len() {
            steps += 1;
            assert!(steps < 20_000, "the snapshot ends and every value comes");
            if heard.lock().len() == puts.len() {
                peers[2].send(Command::Push(THIRD, b"v"));
                puts.push(clock.now_us());
            }
            sim.turn();
            SessionDrive::step_once(&*engine, 0).expect("the session steps");
        }
        assert_eq!(keys(&leg), TOKENS.concat(), "every token is told once");
        let heard = heard.lock();
        let late = heard.iter().zip(&puts).map(|(at, put)| at - put);
        let worst = late.max().unwrap_or_default();
        assert!(
            worst <= 2 * LASTS_MS * 1_000,
            "a value is {worst} us late beside the snapshot's calls"
        );
    });
}

/// A token taken while no liveliness subscriber stands is taken as no news and with no walk, and is
/// in the answer of a snapshot asked after it all the same, beside one the session was never told
/// of. The answer reaches the get while still none stands to hear a token: the tokens of an answer
/// are the get's before it is asked whether any hears them. Turned red by an answering token let go
/// of for want of a hearer (`DirectSink::declare_token`), or by news written with none to hear it.
#[test]
fn a_snapshot_lists_the_tokens_taken_while_none_heard_them() {
    use wz_session_core::driver_loop::RecordKind;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let walks = || engine.takes.hand_outs.load(Ordering::SeqCst);
        let taken =
            || engine.takes.record_hands[RecordKind::Declare as usize].load(Ordering::SeqCst);
        let (walks_before, taken_before) = (walks(), taken());
        router.send(Command::DeclareToken(10, "demo/snap/told"));
        router.send(Command::HoldToken(11, "demo/snap/untold"));
        sim.reads_until(&engine, "the token told to be taken", || {
            taken() - taken_before == 1 && router.seen(|s| s.held == 1)
        });
        assert_eq!(walks(), walks_before, "none stands, and none is looked for");
        let (issued, leg) = ask(&engine, "demo/snap/**", 0, None);
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        sim.reads_until(&engine, "the snapshot to end", || leg.lock().ended);
        assert_eq!(keys(&leg), ["demo/snap/told", "demo/snap/untold"]);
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
            let engine = sim.open_ip(sim.config().with(|config| CoopConfig {
                reply_keys: dialect,
                ..config
            }));
            // Both tokens are held before the ask, whose Interest the stand-in reads as the world turns.
            router.send(Command::StrayToken(11, "other/stray"));
            router.send(Command::HoldToken(10, "demo/snap/a"));
            sim.reads_until(&engine, "the router to hold its token", || {
                router.seen(|s| s.held == 1)
            });
            let (issued, leg) = ask(&engine, "demo/snap/**", 0, None);
            assert_eq!(issued, Ok(1), "one leg: the link's peer");
            sim.reads_until(&engine, "the snapshot to end", || leg.lock().ended);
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
            let engine = sim.open_ip(sim.config().with(|config| CoopConfig {
                liveliness_to_self: to_self.then_some(crate::LivelinessToSelf::EachToken),
                ..config
            }));
            let declare = |key: &str| {
                engine
                    .declare_entity_on_wire(
                        key,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::token(()),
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
            sim.reads_until(&engine, "the snapshot to end", || leg.lock().ended);
            let mut expected = own.to_vec();
            expected.push("demo/snap/peer");
            assert_eq!(keys(&leg), expected, "liveliness_to_self {to_self}");
        }
    });
}

/// A snapshot whose session dials a node that never answered is told so where no token answers it, and
/// not beside the session's own token. Turned red by an own token that does not count as an answer
/// (`GetRow::answered`). The CONTROL is the snapshot of a key the session holds no token on.
#[cfg(feature = "liveliness-to-self")]
#[test]
fn a_snapshot_its_sessions_own_token_answered_is_not_told_that_no_node_is_linked() {
    let tells = wz_session_core::session_tables::MAY_TELL_CUT
        && wz_session_core::policy::SessionPolicy::defaults().get_tells_cut_short();
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_begun(sim.config().with(|config| CoopConfig {
            liveliness_to_self: Some(crate::LivelinessToSelf::EachToken),
            ..config
        }));
        engine
            .declare_entity_on_wire(
                "demo/snap/own",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::token(()),
            )
            .expect("the engine has liveliness");
        let unlinked = (ReplyKind::Err, String::new(), b"Not linked yet".to_vec());
        for (key, expected) in [
            (
                "demo/snap/**",
                vec![(ReplyKind::Put, "demo/snap/own".to_owned(), Vec::new())],
            ),
            ("demo/none/**", Vec::from_iter(tells.then_some(unlinked))),
        ] {
            let (_, leg) = ask(&engine, key, 0, None);
            let leg = leg.lock();
            assert!(leg.ended, "seed {seed:#x}, {key}: over inside the call");
            assert_eq!(leg.replies, expected, "seed {seed:#x}, {key}");
        }
    });
}

/// A snapshot is handed a key the session itself and a peer both hold a token on once in a session
/// told each token, whose own answer came first, and once from each in a session told of keys, as
/// upstream's is. A token the session declared after the snapshot was asked answered nothing, so
/// the peer's on its key is handed. Turned red by a peer's answer handed whatever the session
/// answered (`replies::own_answered` answering `false`), by one dropped in a session told of keys,
/// or by one dropped for a token of the session's the snapshot was not told.
#[cfg(feature = "liveliness-to-self")]
#[test]
fn a_snapshot_is_handed_a_key_its_session_answered_once() {
    each_seed(|seed| {
        for (to_self, times) in [
            (Some(crate::LivelinessToSelf::EachToken), 1),
            #[cfg(feature = "liveliness-by-key")]
            (Some(crate::LivelinessToSelf::EachKey), 2),
            (None, 1),
        ] {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config().with(|config| CoopConfig {
                liveliness_to_self: to_self,
                ..config
            }));
            let declare = |key: &str| {
                engine
                    .declare_entity_on_wire(
                        key,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::token(()),
                    )
                    .expect("the engine has liveliness");
            };
            declare("demo/snap/both");
            router.send(Command::HoldToken(10, "demo/snap/both"));
            router.send(Command::HoldToken(11, "demo/snap/later"));
            sim.reads_until(&engine, "the router to hold its tokens", || {
                router.seen(|s| s.held == 2)
            });
            let (_, leg) = ask(&engine, "demo/snap/**", 0, None);
            declare("demo/snap/later");
            sim.reads_until(&engine, "the snapshot to end", || leg.lock().ended);
            let handed = keys(&leg);
            let of = |key: &str| handed.iter().filter(|handed| **handed == key).count();
            assert_eq!(of("demo/snap/both"), times, "{to_self:?}: {handed:?}");
            assert_eq!(of("demo/snap/later"), 1, "{to_self:?}: {handed:?}");
            // Addressed to the router, which the session's own tokens do not answer, it is handed
            // each of the router's whatever the session holds on their keys.
            #[cfg(all(feature = "listen", feature = "get-to-peer"))]
            {
                let (_, leg) = ask_node(
                    &engine,
                    "demo/snap/**",
                    SessionZid::from([super::ROUTER_ZID; 4]),
                );
                sim.reads_until(&engine, "the addressed snapshot to end", || {
                    leg.lock().ended
                });
                let handed = ["demo/snap/both", "demo/snap/later"];
                assert_eq!(keys(&leg), handed, "{to_self:?}: addressed");
            }
        }
    });
}

/// A session told its own tokens hands a snapshot a key that a node it does not ask holds two tokens on
/// once, in a session of the one link it dialled too: that node is a client, whose tokens the session
/// answers from its tables. The session holds no token of its own. The CONTROL is a session told none of
/// its own, which is handed each. Turned red by a session that hands each key once only where it holds a
/// token (`registry::KnownWalk::step_snapshot`), and by a build whose snapshot reads a key's rows from a
/// list its engine lent no rows of the peers' for (`wz_peer_pools` of `build.rs`): each token is then the
/// first on its key.
#[cfg(feature = "liveliness-to-self")]
#[test]
fn a_snapshot_is_handed_a_key_an_unasked_node_says_twice_once() {
    use super::sim::STAND_IN_AT;
    use wz_session_core::WhatAmI;
    each_seed(|seed| {
        for (to_self, times) in [(Some(crate::LivelinessToSelf::EachToken), 1), (None, 2)] {
            let sim = Sim::new(seed);
            let node = super::ROUTER_ZID;
            let client =
                sim.stand_in_announcing(STAND_IN_AT, node, WhatAmI::Client, CatchAll::None);
            let engine = sim.open_ip(sim.config().with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                liveliness_to_self: to_self,
                ..config
            }));
            for id in [10, 11] {
                client.send(Command::DeclareToken(id, "demo/snap/both"));
            }
            sim.rest(&engine);
            let (issued, leg) = ask(&engine, "demo/snap/**", 0, None);
            assert_eq!(
                issued,
                Ok(usize::from(to_self.is_some())),
                "{to_self:?}: no link asked"
            );
            assert_eq!(keys(&leg), vec!["demo/snap/both"; times], "{to_self:?}");
            assert!(leg.lock().ended, "{to_self:?}: over");
        }
    });
}

/// A peer's answer another thread reads while the issue runs is handed after every token of the
/// session's own the snapshot is answered with, and each key once: read before the issue knows what
/// its links made of the request, and read between two of the session's own tokens as the issue
/// hands them. The CONTROL is that answer read inside the issue each time: the peer's other token
/// handed there, or, where the issue holds the get's call from one of its tokens to the next, the
/// session's own all let through before it. Turned red by
/// a peer's answer handed ahead of the session's own (`Session::hand_token`), by a token both
/// threads hand, or by one neither does (`GetRow::own_tokens_ahead`).
#[cfg(all(feature = "liveliness-to-self", feature = "std"))]
#[test]
fn a_peers_answer_read_inside_the_issue_comes_after_the_own_tokens_once() {
    /// The reads that bring the peer's answer at most.
    const READS: usize = 64;
    for between_own_tokens in [false, true] {
        each_seed(|seed| {
            let case = format!("seed {seed:#x}, between two own tokens: {between_own_tokens}");
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config().with(|config| CoopConfig {
                liveliness_to_self: Some(crate::LivelinessToSelf::EachToken),
                ..config
            }));
            for key in ["demo/snap/a", "demo/snap/b", "demo/snap/both"] {
                engine
                    .declare_entity_on_wire(
                        key,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::token(()),
                    )
                    .expect("the engine has liveliness");
            }
            router.send(Command::HoldToken(10, "demo/snap/both"));
            router.send(Command::HoldToken(11, "demo/snap/peer"));
            sim.reads_until(&engine, "the router to hold its tokens", || {
                router.seen(|s| s.held == 2)
            });
            let handed =
                |engine: &Session<_, _>| engine.takes.pinned_replies.load(Ordering::SeqCst);
            let before = handed(&engine);
            let read = move |engine: &Session<_, _>| {
                handed(engine) > before
                    || between_own_tokens
                        && engine.read_tables(|tables| {
                            // The snapshot's id is the last one given.
                            tables
                                .snapshot_get(tables.last_entity_id())
                                .and_then(|asked| tables.kept_pending_get(asked))
                                .is_some_and(|snapshot| snapshot.own_tokens_handed())
                        })
            };
            let session = crate::EngineHold::downgrade(&engine);
            let read_inside = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let told = read_inside.clone();
            let reads = Box::new(move || {
                let engine = session.upgrade().expect("the test holds the session");
                for _ in 0..READS {
                    if read(&engine) {
                        break;
                    }
                    let _ = SessionDrive::read(&*engine, false);
                }
                told.store(read(&engine), Ordering::SeqCst);
            });
            if between_own_tokens {
                engine.takes.mid_known_tokens.set(reads);
            } else {
                engine.takes.mid_issue.set(reads);
            }
            let (issued, leg) = ask(&engine, "demo/snap/**", 0, None);
            assert_eq!(issued, Ok(2), "{case}: the peer and the session itself");
            assert!(read_inside.load(Ordering::SeqCst), "CONTROL: {case}");
            sim.reads_until(&engine, "the snapshot to end", || leg.lock().ended);
            let leg = leg.lock();
            let handed: Vec<&str> = leg.replies.iter().map(|(_, key, _)| key.as_str()).collect();
            assert_eq!(
                handed,
                [
                    "demo/snap/a",
                    "demo/snap/b",
                    "demo/snap/both",
                    "demo/snap/peer"
                ],
                "{case}"
            );
        });
    }
}

/// A snapshot whose links refuse it and whose group takes nothing is refused, its callback handed no
/// token: a group with no member is asked nothing. Where a member is asked the call is taken, and the
/// session's own tokens are handed before it returns, the member's after them. Turned red by own tokens
/// handed while the groups are still to be asked (`answered_by_tables`), or by ones handed to none once
/// a group took it.
#[cfg(all(
    feature = "liveliness-to-self",
    feature = "group",
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "push"
))]
#[test]
fn own_tokens_wait_for_the_group_where_every_link_refuses() {
    use super::sim::{SESSION_HOST, STAND_IN_AT};
    use super::world_group::open_member_under;
    use std::net::{IpAddr, Ipv4Addr};
    use wz_capi_port::PeerLists;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::session_init_params::TxQueueConf;

    const WAIT_US: u64 = 50_000;
    /// The puts that fill the link at most.
    const FILLS: usize = 4_096;
    each_seed(|seed| {
        for member_joined in [false, true] {
            let case = format!("seed {seed:#x}, a member joined: {member_joined}");
            let sim = Sim::new(seed);
            let _router = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::None);
            let engine = open_member_under(
                &sim,
                SESSION_HOST,
                0xa1,
                |config| {
                    let stated = core::mem::replace(config, super::client_config());
                    *config = stated
                        .dial(vec![format!("tcp/{STAND_IN_AT}")])
                        .with(|config| CoopConfig {
                            liveliness_to_self: Some(crate::LivelinessToSelf::EachToken),
                            tx_queue: TxQueueConf {
                                wait_before_close_us: WAIT_US,
                                wait_before_drop_us: WAIT_US,
                                no_progress_us: None,
                                expiry_keeps_session: true,
                                ..config.tx_queue
                            },
                            ..config
                        });
                },
                |_| {},
            );
            let _turned = sim.beside(&engine);
            let declare = |engine: &Session<_, _>, key: &str| {
                engine
                    .declare_entity_on_wire(
                        key,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::token(()),
                    )
                    .expect("the engine has liveliness");
            };
            declare(&engine, "demo/snap/own");
            let member = member_joined.then(|| {
                let at = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5));
                let member = open_member_under(&sim, at, 0xc5, |_| {}, |_| {});
                declare(&member, "demo/snap/member");
                member
            });
            let _member_turned = member.as_ref().map(|member| sim.beside(member));
            sim.turns_until("the link and the member", || {
                engine.faces_up() == 1
                    && engine.group_member_zids().len() == usize::from(member_joined)
            });
            sim.turns_to_rest();
            sim.withhold_room(STAND_IN_AT);
            let full = (0..FILLS).any(|_| {
                let from_us = sim.clock().now_us();
                let _ = engine.publish_on_wire_all(
                    "demo/fill",
                    &WireKey::literal(),
                    &[b'f'; 512],
                    &PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_congestion_control(CongestionControl::Drop),
                );
                sim.clock().now_us() != from_us
            });
            assert!(full, "CONTROL: {case}: a put waits for the full link");
            let (issued, leg) = ask(&engine, "demo/snap/**", 0, None);
            if !member_joined {
                assert_eq!(issued, Err(Refusal::Unavailable), "{case}");
                let leg = leg.lock();
                assert!(leg.ended, "{case}: over as the call returns");
                assert_eq!(leg.replies, [], "{case}: told by the call alone");
                continue;
            }
            assert_eq!(issued, Ok(2), "{case}: the group and the session itself");
            assert_eq!(
                keys(&leg),
                ["demo/snap/own"],
                "{case}: before the call returns"
            );
            sim.turns_until("the snapshot to end", || leg.lock().ended);
            let leg = leg.lock();
            let handed: Vec<&str> = leg
                .replies
                .iter()
                .filter(|(kind, ..)| *kind == ReplyKind::Put)
                .map(|(_, key, _)| key.as_str())
                .collect();
            assert_eq!(handed, ["demo/snap/own", "demo/snap/member"], "{case}");
        }
    });
}

/// A build that addresses no get to one node refuses a snapshot addressed to one by name, asks
/// nobody and lets the callback go in the call: it never asks every node instead. The CONTROL is
/// the same snapshot addressed to none, which is asked. Turned red by a node the engine drops
/// (`link_sets::refused_of_snapshot` not read).
#[cfg(not(feature = "get-to-peer"))]
#[test]
fn a_snapshot_addressed_to_a_node_is_refused_in_a_build_that_addresses_none() {
    let sim = Sim::new(1);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open_ip(sim.config());
    let asked = router.seen(|s| s.interests);
    let node = SessionZid::from([0xb1; 4]);
    let (issued, leg) = ask_node(&engine, "demo/snap/**", node);
    assert_eq!(
        issued,
        Err(Refusal::NotHonoured(
            wz_capi_port::StatementNotHonoured::TargetPeer
        ))
    );
    assert!(leg.lock().ended && leg.lock().replies.is_empty());
    assert_eq!(router.seen(|s| s.interests), asked, "nobody is asked");
    let (issued, leg) = ask(&engine, "demo/snap/**", 0, None);
    assert_eq!(issued, Ok(1), "CONTROL");
    sim.reads_until(&engine, "the snapshot to end", || leg.lock().ended);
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
        let leg = leg.lock();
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
/// asker's leg in a hold taken after its last leg (`Session::issue_order`).
#[test]
fn a_snapshot_of_one_peer_holds_the_session_once_for_its_leg() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        holds_once(&sim, &engine, 1);
    });
}

/// A snapshot of a session that answers itself and holds no token of its own takes no hold more
/// than one of a session that does not, and is counted as answered by the session all the same.
/// The CONTROL is the same session once it holds a token, whose snapshot is handed it in holds of
/// their own. Turned red by a leg owed on the session whether or not it holds a token
/// (`Session::issue_get`).
#[cfg(feature = "liveliness-to-self")]
#[test]
fn a_session_with_no_token_of_its_own_answers_itself_in_no_hold_more() {
    /// Each way the build has for a session to answer itself.
    const WAYS: &[crate::LivelinessToSelf] = &[
        crate::LivelinessToSelf::EachToken,
        #[cfg(feature = "liveliness-by-key")]
        crate::LivelinessToSelf::EachKey,
    ];
    each_seed(|seed| {
        for &to_self in WAYS {
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config().with(|config| CoopConfig {
                liveliness_to_self: Some(to_self),
                ..config
            }));
            holds_once(&sim, &engine, 2);
            let _token = engine
                .declare_entity_on_wire(
                    "demo/snap/own",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .map(|declared| declared.id)
                .expect("the engine has liveliness");
            let (issued, leg) = ask(&engine, "demo/snap/**", 0, None);
            assert_eq!(issued, Ok(2), "CONTROL: the peer and the session itself");
            assert_eq!(keys(&leg), ["demo/snap/own"], "CONTROL: handed its own");
        }
    });
}

/// A snapshot on a link with no room to the end of the send's wait is refused as a query on it is,
/// by the same code after the same wait and handed neither a token nor an error, so its program never
/// reads "nobody asked" as "no token", nor a token of its own as the answer of a call that failed: in
/// a client and in a peer, whether or not the session answers its own snapshots, and whether or not
/// it holds a token of its own. Each is asked of a session of its own,
/// since a link that refused a request may be ended for it (`declaration-refusal-excludes`). The
/// link is a stream: a datagram link has room whatever its peer reads. The CONTROL is the snapshot
/// asked while the link has room, taken. A session that judges a wait by its peer's rest
/// (`wz_peer_progress`) waits once for a peer that takes nothing: the next request is refused at once,
/// and one made after the peer read again waits its whole bound. Turned red by a snapshot that counts
/// the session itself as one it asked where no link took it, one handed the session's own tokens before
/// what its links made of it is known, one that waits for its link's room by
/// another rule than a query's, a request that waits twice for a peer at rest, or one that waits for
/// none after the peer took something.
#[cfg(feature = "push")]
#[test]
fn a_snapshot_on_a_full_link_is_refused_as_a_query_on_it_is() {
    use super::sim::STAND_IN_AT;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::session_init_params::TxQueueConf;
    use wz_session_core::WhatAmI;

    const WAIT_US: u64 = 50_000;
    const FILLS: usize = 4_096;
    /// Each way a session answers its own snapshots, and whether it holds a token.
    const OWN: &[(Option<crate::LivelinessToSelf>, bool)] = &[
        (None, true),
        #[cfg(feature = "liveliness-to-self")]
        (Some(crate::LivelinessToSelf::EachToken), false),
        #[cfg(feature = "liveliness-to-self")]
        (Some(crate::LivelinessToSelf::EachToken), true),
        #[cfg(all(feature = "liveliness-to-self", feature = "liveliness-by-key"))]
        (Some(crate::LivelinessToSelf::EachKey), true),
    ];
    // What a request on the full link answered, and how long after it was asked, in microseconds.
    let refused = |seed: u64,
                   whatami: WhatAmI,
                   (to_self, holds): (Option<crate::LivelinessToSelf>, bool),
                   snapshot: bool| {
        let case = format!("seed {seed:#x}, {whatami:?}, {to_self:?}, holds {holds}");
        let sim = Sim::new(seed);
        let _router = sim.tcp_stand_in(STAND_IN_AT, super::ROUTER_ZID, CatchAll::None);
        let config = sim.config().dial(vec![format!("tcp/{STAND_IN_AT}")]);
        let engine = sim.open_ip(config.with(|config| CoopConfig {
            whatami,
            liveliness_to_self: to_self,
            tx_queue: TxQueueConf {
                wait_before_close_us: WAIT_US,
                wait_before_drop_us: WAIT_US,
                no_progress_us: None,
                expiry_keeps_session: true,
                ..config.tx_queue
            },
            ..config
        }));
        let _own = holds.then(|| {
            engine
                .declare_entity_on_wire(
                    "demo/snap/own",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .map(|declared| declared.id)
                .expect("the engine has liveliness")
        });
        sim.rest(&engine);
        let (issued, _) = ask(&engine, "demo/snap/**", 0, None);
        assert_eq!(
            issued,
            Ok(1 + usize::from(to_self.is_some())),
            "CONTROL: {case}: the link has room"
        );
        sim.rest(&engine);
        // The peer stops reading and its link is filled, by puts that may be dropped: their wait is
        // no blocking message's, so the request after them is the first to wait for that peer.
        let put = || {
            engine.publish_on_wire_all(
                "demo/fill",
                &WireKey::literal(),
                &[b'f'; 512],
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Drop),
            )
        };
        let fill = || {
            sim.withhold_room(STAND_IN_AT);
            let full = (0..FILLS).any(|_| {
                let from_us = sim.clock().now_us();
                let _ = put();
                sim.clock().now_us() != from_us
            });
            assert!(full, "CONTROL: {case}: a put waits for the full link");
        };
        let request = || {
            let asked_us = sim.clock().now_us();
            let (issued, ended, replies) = if snapshot {
                let (issued, leg) = ask(&engine, "demo/snap/**", 0, None);
                let leg = leg.lock();
                (issued, leg.ended, leg.replies.clone())
            } else {
                let options = super::get::remote_get();
                let (issued, leg) = super::get::ask(&engine, "demo/snap/**", &options, None);
                let leg = leg.lock().unwrap();
                (issued, leg.ended, leg.replies.clone())
            };
            assert!(
                ended,
                "{case}: over as the call returns, snapshot {snapshot}"
            );
            assert_eq!(
                replies,
                [],
                "{case}: told by the call alone, snapshot {snapshot}"
            );
            (issued, sim.clock().now_us() - asked_us)
        };
        fill();
        let mut answered = vec![request()];
        // A link that refused a request may be ended for it, and is then asked nothing more.
        if !cfg!(feature = "declaration-refusal-excludes") {
            answered.push(request());
            sim.give_room(STAND_IN_AT);
            sim.rest(&engine);
            // A link that owes its stream nothing learns of its room by what it takes next.
            put().expect("the stream takes a put again");
            fill();
            answered.push(request());
        }
        answered
    };
    each_seed(|seed| {
        for whatami in [WhatAmI::Client, WhatAmI::Peer] {
            for &own in OWN {
                let query = refused(seed, whatami, own, false);
                let at_rest_us = if cfg!(wz_peer_progress) { 0 } else { WAIT_US };
                // Where each write ends in its call the link has one wait for a stream that takes
                // nothing, whoever makes it, and the puts that filled it spent it.
                let waited = if cfg!(wz_runtime_link_owes) {
                    [WAIT_US, at_rest_us, WAIT_US]
                } else {
                    [0; 3]
                };
                let expected = waited.map(|us| (Err(Refusal::Unavailable), us));
                assert_eq!(
                    query,
                    expected[..query.len()],
                    "seed {seed:#x}, {whatami:?}, {own:?}: a query, one after it, and one once the \
                     peer read again"
                );
                assert_eq!(
                    refused(seed, whatami, own, true),
                    query,
                    "seed {seed:#x}, {whatami:?}, {own:?}: a snapshot answers as a query"
                );
            }
        }
    });
}

/// Ask a snapshot of `engine`, whose one link is up, and read it issued to `issued` answerers in
/// one hold of the session, then ended.
fn holds_once<L: CoopLinks + 'static>(sim: &Sim, engine: &Session<L, SetClock>, answerers: usize) {
    let takes = || engine.takes.core.load(Ordering::SeqCst);
    let before = takes();
    let (issued, leg) = ask(engine, "demo/snap/**", 0, None);
    let held = takes() - before;
    assert_eq!(issued, Ok(answerers), "the link's peer and the session");
    assert_eq!(
        held, 1,
        "one hold for the leg, the walk's end and the asker's own leg"
    );
    sim.reads_until(engine, "CONTROL: the snapshot to end", || leg.lock().ended);
}

/// The session's one table of gets holds `MAX_PENDING_QUERIES` of them, a snapshot as a query: a
/// snapshot past it is refused whole as a table that is full, its callback dropped in the call and no Interest
/// sent, as zenoh-pico refuses a liveliness get it cannot register. The CONTROL is the first
/// snapshot, held and sent. Turned red by a snapshot whose row is begun at its first leg with no
/// look at the table before the walk, which answers `Ok(0)`, a snapshot that reached nobody.
#[test]
fn a_snapshot_past_its_table_is_refused_whole_and_sends_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let limits =
            super::entity_tables::lowered(|l| l.select_max_pending_queries(Quota::at_most(1)));
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().under(limits));
        settle(&sim, &router, &engine, Command::MuteInterests);
        let before = router.seen(|s| s.interests);
        let (issued, _first) = ask(&engine, "demo/snap/a", 300, None);
        assert_eq!(
            issued,
            Ok(1),
            "CONTROL: the one row holds the first snapshot"
        );
        sim.reads_until(&engine, "the first Interest to reach the router", || {
            router.seen(|s| s.interests) == before + 1
        });

        let (refused, second) = ask(&engine, "demo/snap/b", 300, None);
        assert_eq!(
            refused,
            Err(Refusal::TableFull),
            "refused whole, not answered as a snapshot that reached nobody"
        );
        {
            let seen = second.lock();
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
            !leg.lock().ended && !engine.owes_ended_get(),
            "CONTROL: the leg is open and no end is owed before a read"
        );
        sim.reads_until(&engine, "the snapshot to end", || {
            assert!(
                !engine.owes_ended_get(),
                "the read that ended the snapshot left its end to a later look"
            );
            leg.lock().ended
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
        sim.reads_until(&engine, "the snapshot to end", || leg.lock().ended);
        assert!(leg.lock().replies.is_empty());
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
        assert!(!leg.lock().ended, "CONTROL: open before its deadline");
        sim.steps_with_time(&engine, 10, "the deadline", || leg.lock().ended);
        let took = sim.clock().now_us() - asked;
        assert!(took >= 300_000, "ended early: {took} us");
        let replies = leg.lock().replies.clone();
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

/// A snapshot of a session whose `get-tells-cut-short` is off ends at its deadline with the drop of
/// its callback alone: no reply, the timeout's included. The CONTROL is the leg halfway, still
/// open, and the Interest, which went out; the same snapshot under the default is
/// `a_snapshot_nobody_answers_ends_at_its_deadline`. Turned red by the hand-out telling a snapshot
/// its timeout without reading the session's policy.
#[test]
fn a_snapshot_told_silently_ends_at_its_deadline_with_no_reply() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let config = sim.config();
        let policy = super::get::telling_no_cut(&config);
        let engine = sim.open_under(config, policy);
        settle(&sim, &router, &engine, Command::MuteInterests);
        let before = router.seen(|s| s.interests);
        let asked = sim.clock().now_us();
        let (issued, leg) = ask(&engine, "demo/snap/a", 300, None);
        assert_eq!(issued, Ok(1));
        sim.steps_with_time(&engine, 10, "half the deadline", || {
            sim.clock().now_us() - asked >= 150_000
        });
        assert!(!leg.lock().ended, "CONTROL: open before its deadline");
        sim.steps_with_time(&engine, 10, "the deadline", || leg.lock().ended);
        let took = sim.clock().now_us() - asked;
        assert!(took >= 300_000, "ended early: {took} us");
        let replies = leg.lock().replies.clone();
        assert!(replies.is_empty(), "{replies:?}");
        assert_eq!(
            router.seen(|s| s.interests),
            before + 1,
            "the Interest went out"
        );
    });
}

/// A snapshot is asked under the Interest id its row holds (`SessionTables::snapshot_interest`),
/// drawn from the session's entity ids, and not under one its link's counter hands out: a session
/// that has spent every id its links count still asks its face. The CONTROL is the same ask before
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
        assert!(!leg.lock().ended, "CONTROL: open before the cancel");
        token.cancel();
        let leg = leg.lock();
        assert!(leg.ended, "cancel returns once the leg is over");
        assert!(leg.replies.is_empty(), "{:?}", leg.replies);
        assert_eq!(token.active(), 0);
    });
}

/// A snapshot whose link goes ends with it, long before its deadline: the peer that owed its
/// DeclFinal is gone. A client answers its peer's Close and stands closing until its closing
/// wait ends, so the reads spend their waits on the clock and the leg ends within that wait.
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
        sim.reads_until(&engine, "the leg to end with the link", || leg.lock().ended);
        let took_us = sim.clock().now_us() - closed_at;
        assert!(
            took_us < 1_000_000,
            "the leg ended {took_us} us after the Close, not with the link"
        );
        assert_eq!(
            super::get::errors_after(&leg.lock().replies),
            (0, vec![&b"Link lost"[..]])
        );
    });
}

/// Snapshots asked of a link beside a group stand through what the group's members say to one
/// another: a member that asks the group for its tokens draws its Interest's id from a count of its
/// own, and the member that answers names no more than that id in its token and its DeclFinal. Each
/// snapshot takes the members' answers to its own Interest alone, and stands on the link's peer's.
/// The CONTROL is the token, which the member that asked was told. Turned red by members that count
/// their ids alike (`wz_session_core::wire_id::RequestNames::entities_from`): the member then asks
/// under the id of a snapshot, which takes its answer too.
#[cfg(all(
    feature = "liveliness",
    feature = "group",
    feature = "multicast-beside-unicast",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads",
    feature = "push"
))]
#[test]
fn a_links_snapshots_stand_through_the_answer_to_a_group_members_interest() {
    use super::listen::host;
    use super::sim::{SESSION_HOST, STAND_IN_AT};
    use super::world_group::open_member;
    use wz_capi_port::{ListenerAsk, LivelinessSink, PeerLists};
    use wz_session_core::declare::liveliness_sample::LivelinessSample;

    /// More ids than the member that asks spends before its Interest's, so one of the snapshots'
    /// would be the member's too where both counted from one place.
    const ASKED: usize = 4;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let asker = open_member(&sim, SESSION_HOST, 0xa1, |config| {
            config.set_dial([format!("udp/{STAND_IN_AT}")]);
        });
        settle(&sim, &router, &asker, Command::MuteInterests);
        let holder = open_member(&sim, host(3), 0xb2, |_| {});
        let watcher = open_member(&sim, host(4), 0xd4, |_| {});
        let _handed = [&asker, &holder, &watcher].map(|member| sim.beside(member));
        sim.turns_with_time(10, "the members to list each other", || {
            [&asker, &holder, &watcher]
                .iter()
                .all(|member| member.group_member_zids().len() == 2)
        });
        holder
            .declare_entity_on_wire(
                "demo/snap/held",
                WireKey::literal(),
                None,
                ListenerAsk::token(()),
            )
            .expect("the engine has liveliness");
        sim.turns_to_rest();
        let before = router.seen(|s| s.interests);
        let legs: Vec<_> = (0..ASKED)
            .map(|_| {
                let (issued, leg) = ask(&asker, "demo/snap/**", 0, None);
                assert_eq!(issued, Ok(2), "two legs: the link's and the group's");
                leg
            })
            .collect();
        sim.turns_until("the Interests to reach the router", || {
            router.seen(|s| s.interests) == before + ASKED
        });

        let heard = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&heard);
        let watching = watcher
            .declare_entity_on_wire(
                "demo/snap/**",
                WireKey::literal(),
                None,
                ListenerAsk::liveliness_subscriber(
                    true,
                    LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                        into.lock().push(sample.keyexpr.to_owned());
                    }),
                ),
            )
            .expect("the engine has liveliness");
        let theirs = watcher
            .entity_id_of(watching.id)
            .expect("a subscriber is asked under its entity's id");
        assert!(
            router.seen(|s| !s.interest_ids[before..].contains(&u64::from(theirs))),
            "the member's Interest carries the id of no snapshot"
        );
        sim.turns_until("CONTROL: the member that asked to hear the token", || {
            heard.lock().iter().any(|key| key == "demo/snap/held")
        });
        sim.turns_to_rest();
        for leg in &legs {
            let leg = leg.lock();
            assert!(!leg.ended, "the link's peer has yet to answer");
            let heard: Vec<&str> = leg.replies.iter().map(|(_, key, _)| key.as_str()).collect();
            assert_eq!(heard, ["demo/snap/held"], "the member's answer to it alone");
        }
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

    /// The wait a client opened from a document with `routing` gives its current interests.
    fn stated_by(routing: &str) -> Option<InterestTimeout> {
        let plan = OpenPlan::resolve::<CoopBuild>(
            dial_role::<CoopBuild>(Some("client")),
            StatedEndpoints {
                connect: vec![String::from("udp/127.0.0.1:7447")].into(),
                listen: Default::default(),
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
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            interest_timeout: bound,
            ..config
        }));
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
        sim.steps_with_time(&engine, LOOK_MS, "the snapshot's end", || leg.lock().ended);
        let took = (sim.clock().now_us() - asked) / 1_000;
        let errors = leg
            .lock()
            .replies
            .iter()
            .map(|(kind, _, payload)| {
                assert_eq!(*kind, ReplyKind::Err, "no token is alive");
                payload.clone()
            })
            .collect();
        (took, errors)
    }

    /// A snapshot nobody answers ends once the document's wait has passed, upstream's ten seconds
    /// where the document states none, or by its own timeout where that comes first or with it, and
    /// is told of the end by one timeout whichever ended it. The CONTROLs are a peer that answers,
    /// whose Final ends it at once, told nothing, and a session opened with no document, whose
    /// snapshot waits its whole timeout. Turned red by `issue_order` leaving the session's bound
    /// unread, ending a snapshot by it untold, or taking it where the snapshot's own timeout is no
    /// later.
    #[test]
    fn a_snapshot_nobody_answers_is_told_its_timeout_at_the_documents_wait() {
        let two_seconds = ", routing: { interests: { timeout: 2000 } }";
        each_seed(|seed| {
            let (took, errors) = ended(seed, stated_by(two_seconds), 60_000, false);
            assert_eq!((took, errors.len()), (0, 0), "CONTROL: a peer that answers");
            for (case, bound, timeout_ms, at_ms) in [
                ("CONTROL: no document", None, 60_000, 60_000),
                ("a wait stated", stated_by(two_seconds), 60_000, 2_000),
                ("a wait unstated", stated_by(""), 60_000, 10_000),
                ("a timeout before it", stated_by(two_seconds), 1_000, 1_000),
                ("a timeout with it", stated_by(two_seconds), 2_000, 2_000),
            ] {
                let (took, errors) = ended(seed, bound, timeout_ms, true);
                assert!(
                    (at_ms..=at_ms + LOOKS_MS).contains(&took),
                    "{case}: ended after {took} ms"
                );
                assert_eq!(errors, [b"Timeout"], "{case}");
            }
        });
    }
}

/// The snapshot of two peers that hold tokens, its calls longer than a step of the read may be, ends as
/// the DeclFinal of the last is read: nothing else comes of either peer. Turned red as the get's
/// (`super::get`).
#[cfg(all(feature = "listen", feature = "queryable", feature = "threads"))]
#[test]
fn a_snapshot_of_two_peers_whose_calls_are_long_ends_as_its_last_final_is_read() {
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    const KEYS: [&str; 3] = ["demo/snap/a", "demo/snap/b", "demo/snap/c"];

    let of = |seed, tokens| {
        let case = format!("seed {seed:#x}, {tokens} tokens each");
        let sim = Sim::new(seed);
        let (listener, endpoint) = super::listen::world_listening(&sim, |config| {
            config.max_faces = 2;
            config.lease_ms = 60_000;
        });
        let at: SocketAddr = endpoint
            .strip_prefix("tcp/")
            .and_then(|at| at.parse().ok())
            .expect("the endpoint names its port");
        let peers = [(3, 0xc1), (5, 0xc2)].map(|(n, zid)| {
            let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, n));
            let peer = sim.tcp_stand_in_dialling(host, at, zid, wz_session_core::WhatAmI::Peer);
            for (id, key) in (10..).zip(&KEYS[..tokens]) {
                peer.send(Command::HoldToken(id, key));
            }
            peer
        });
        sim.turns_until("the faces", || listener.faces_up() == 2);
        sim.turns_until("the tokens held", || {
            peers.iter().all(|peer| peer.seen(|s| s.held == tokens))
        });
        sim.turns_to_rest();
        let clock = sim.clock();
        let (issued, leg) = ask_running(
            &listener,
            "demo/snap/**",
            GetOf::tokens(60_000),
            None,
            move || clock.advance_ms(20),
        );
        assert_eq!(issued, Ok(2), "{case}: every peer is asked");
        sim.turns_to_rest();
        assert_eq!(keys(&leg).len(), 2 * tokens, "{case}");
        assert!(leg.lock().ended, "{case}: every Final arrived");
        drop(peers);
    };
    each_seed(|seed| {
        for tokens in 1..=KEYS.len() {
            of(seed, tokens);
        }
    });
}

/// Two snapshots on one key that no peer answered yet, each with its leg and the Interest it asked of
/// each peer, in the peers' order.
#[cfg(all(feature = "listen", feature = "queryable", feature = "threads"))]
type Snapshots = [(Arc<Mutex<Leg>>, Vec<u64>); 2];

/// Ask `listener` two snapshots of `peers` stand-ins, no deadline near and no Interest answered, and
/// have `answer` bring what their peers answer.
#[cfg(all(feature = "listen", feature = "queryable", feature = "threads"))]
fn two_snapshots(
    sim: &Sim,
    listener: &super::sim::IpEngine,
    endpoint: &str,
    peers: u8,
    answer: impl Fn(&Sim, &[super::sim::StandIn], &Snapshots),
) {
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};

    let at: SocketAddr = endpoint
        .strip_prefix("tcp/")
        .and_then(|at| at.parse().ok())
        .expect("the endpoint names its port");
    let peers: Vec<_> = (3..3 + peers)
        .map(|n| {
            let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, n));
            let peer = sim.tcp_stand_in_dialling(host, at, n, wz_session_core::WhatAmI::Peer);
            peer.send(Command::MuteInterests);
            peer
        })
        .collect();
    sim.turns_until("the faces", || listener.faces_up() == peers.len());
    sim.turns_to_rest();
    let snapshots = [(); 2].map(|()| {
        let (issued, leg) = ask(listener, "demo/snap/**", 60_000, None);
        assert_eq!(issued, Ok(peers.len()), "every peer is asked");
        sim.turns_to_rest();
        let asked = peers
            .iter()
            .map(|peer| peer.seen(|s| *s.interest_ids.last().expect("the peer was asked")))
            .collect();
        (leg, asked)
    });
    answer(sim, &peers, &snapshots);
}

/// The world's listener that [`two_snapshots`] asks, under the policies `policy` makes.
#[cfg(all(feature = "listen", feature = "queryable", feature = "threads"))]
fn asked_listener(
    sim: &Sim,
    policy: impl FnOnce(&CoopConfig) -> wz_session_core::policy::SessionPolicy,
) -> (crate::EngineHold<super::sim::IpEngine>, String) {
    super::listen::world_listener_under(
        sim,
        super::sim::SESSION_HOST,
        |config| {
            config.max_faces = 2;
            config.lease_ms = 60_000;
        },
        policy,
    )
}

/// Each peer ends its answer to the first snapshot in the frame it answers the second in: both end.
#[cfg(all(feature = "listen", feature = "queryable", feature = "threads"))]
fn ends_beside_another(
    sim: &Sim,
    peers: &[super::sim::StandIn],
    [(first, firsts), (second, seconds)]: &Snapshots,
) {
    for (peer, (one, two)) in peers.iter().zip(firsts.iter().zip(seconds)) {
        assert!(!first.lock().ended, "CONTROL: a peer owes its Final");
        peer.send(Command::EndAndAnswer(*one, *two, "demo/snap/b"));
        sim.turns_to_rest();
    }
    assert!(first.lock().ended, "the first is answered whole");
    assert!(second.lock().ended, "the second is answered whole");
    assert_eq!(keys(first), [""; 0]);
    assert_eq!(keys(second), vec!["demo/snap/b"; peers.len()]);
}

/// A snapshot whose last DeclFinal shares its frame with the answer to another ends as that DeclFinal is
/// read, and the other as its own is, of one peer and of two. Turned red by a call taken for the first's
/// DeclFinal, which hands nothing, that the answer behind it takes the place of: the first then waits for
/// the end of a call no one makes, past its deadline.
#[cfg(all(feature = "listen", feature = "queryable", feature = "threads"))]
#[test]
fn a_snapshot_ends_with_its_final_where_another_ones_answer_shares_the_frame() {
    each_seed(|seed| {
        for peers in 1..=2 {
            let sim = Sim::new(seed);
            let (listener, endpoint) = asked_listener(&sim, crate::engine::resolve_policy);
            let listener = sim.hand(listener);
            two_snapshots(&sim, &listener, &endpoint, peers, ends_beside_another);
        }
    });
}

/// As above, of a session whose links the pool's owners read. Turned red as it is.
#[cfg(all(
    wz_owners,
    feature = "driven-reader",
    feature = "push",
    feature = "std",
    feature = "listen",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
#[test]
fn a_snapshot_read_by_owners_ends_with_its_final_where_another_ones_answer_shares_the_frame() {
    each_seed(|seed| {
        for peers in 1..=2 {
            let sim = Sim::new(seed);
            let (listener, endpoint) = asked_listener(&sim, |_| {
                let mut policy = wz_session_core::policy::SessionPolicy::defaults();
                policy
                    .select_concurrent_reads(wz_session_core::policy::ConcurrentReads::On)
                    .expect("a build carrying concurrent-reads admits it on");
                policy
            });
            let listener = sim.hand_team(listener, 2);
            two_snapshots(&sim, &listener, &endpoint, peers, ends_beside_another);
        }
    });
}

/// The first of two snapshots on one key ends as the peer that answered it first ends its answer, where
/// the other peer's frame between the two held its answer to the first whole, a token for the second and a
/// put. Turned red as the test above.
#[cfg(all(
    feature = "listen",
    feature = "queryable",
    feature = "threads",
    feature = "push"
))]
#[test]
fn a_snapshot_ends_with_the_final_that_comes_last_from_the_peer_that_answered_first() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = asked_listener(&sim, crate::engine::resolve_policy);
        let listener = sim.hand(listener);
        two_snapshots(
            &sim,
            &listener,
            &endpoint,
            2,
            |sim, peers, [(first, firsts), (second, seconds)]| {
                let [left, right] = peers else {
                    unreachable!("two peers were asked");
                };
                left.send(Command::AnswerToken(firsts[0], "demo/snap/left"));
                sim.turns_to_rest();
                assert_eq!(keys(first), ["demo/snap/left"]);
                right.send(Command::AnswerBothAndPut(
                    firsts[1],
                    seconds[1],
                    "demo/snap/right",
                    "demo/put",
                ));
                sim.turns_to_rest();
                assert_eq!(keys(first), ["demo/snap/left", "demo/snap/right"]);
                assert_eq!(keys(second), ["demo/snap/right"]);
                assert!(!first.lock().ended, "CONTROL: a peer owes its Final");
                left.send(Command::EndAndAnswer(
                    firsts[0],
                    seconds[0],
                    "demo/snap/left",
                ));
                sim.turns_to_rest();
                assert!(first.lock().ended, "the first is answered whole");
                assert!(!second.lock().ended, "CONTROL: a peer owes its Final");
            },
        );
    });
}

/// A snapshot the answer of which a datagram link lost a message of is told so before its end, after
/// the token that came; one asked after the loss was seen, all of whose answer came, is told nothing.
/// Turned red by a loss the queries' gets alone are told of (`SessionTables::miss_replies`).
#[cfg(all(
    feature = "listen",
    feature = "std",
    feature = "push",
    feature = "query",
    feature = "declare"
))]
#[test]
fn a_token_a_datagram_link_lost_is_told_to_its_snapshot() {
    const KEY: &str = "demo/snap/lossy";
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        settle(&sim, &router, &engine, Command::MuteInterests);
        for (loses, token) in [(false, 1), (true, 2), (false, 3)] {
            let (issued, leg) = ask(&engine, "demo/snap/**", 60_000, None);
            assert_eq!(issued, Ok(1), "one leg: the link's peer");
            sim.rest(&engine);
            let asked = router.seen(|s| *s.interest_ids.last().expect("the router was asked"));
            let answer = Command::AnswerTokenOf(asked, token, KEY);
            settle(&sim, &router, &engine, answer);
            if loses {
                settle(&sim, &router, &engine, Command::SkipReliable);
            }
            assert!(!leg.lock().ended, "CONTROL: its end is to come");
            settle(&sim, &router, &engine, Command::EndAnswer(asked));
            let heard = leg.lock();
            assert!(heard.ended, "the end came");
            let heard: Vec<_> = (heard.replies.iter())
                .map(|(kind, key, payload)| (*kind, key.as_str(), payload.as_slice()))
                .collect();
            let mut expected = vec![(ReplyKind::Put, KEY, &b""[..])];
            if loses {
                expected.push((ReplyKind::Err, "", &b"the answer was cut short"[..]));
            }
            assert_eq!(heard, expected, "token {token}");
        }
    });
}

/// A snapshot asks every link, and is handed a token its node tells over two of them once, whichever
/// answers first, and whether that link then ends its answer or ends itself. The node's other tokens
/// on the key, another node's token under the same id, and a token the second link alone tells are each
/// handed; an answer that names its token by no id, as zenoh answers a current Interest, is matched by
/// its node and its key. Turned red by a snapshot that keeps nothing of what it was handed
/// (`Dispatch::admit_token`), by one that compares no id or no node (`HeldReply::tells`), and by one
/// that forgets with the link (`Dispatch::said_beside`).
#[cfg(all(feature = "listen", feature = "std", feature = "push"))]
#[test]
fn a_snapshot_is_handed_a_token_its_node_tells_over_two_links_once() {
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    const KEY: &str = "demo/snap/twice";
    const UNNAMED: &str = "demo/snap/unnamed";
    const LAST: &str = "demo/snap/last";
    const LEFT: &str = "demo/snap/left";
    each_seed(|seed| {
        for (first, closes) in [(0, false), (0, true), (1, false), (1, true)] {
            let case = format!("seed {seed:#x}: link {first} first, closes {closes}");
            let sim = Sim::new(seed);
            let listener = sim.open_ip_on(
                super::sim::SESSION_HOST,
                super::client_config()
                    .with(|config| CoopConfig {
                        whatami: wz_session_core::WhatAmI::Peer,
                        max_faces: 3,
                        lease_ms: 60_000,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: super::config_zid(0xa1),
                        ..asks
                    })
                    .listen(vec![format!("tcp/{}:0", super::sim::SESSION_HOST)]),
            );
            let endpoint = super::listened(&listener).pop().expect("one port is bound");
            let _turned = sim.beside(&listener);
            let at: SocketAddr = endpoint
                .strip_prefix("tcp/")
                .and_then(|at| at.parse().ok())
                .expect("the endpoint names its port");
            let links = [(3, 0xc1), (4, 0xc1), (5, 0xc2)].map(|(n, zid)| {
                let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, n));
                let link = sim.tcp_stand_in_dialling(host, at, zid, wz_session_core::WhatAmI::Peer);
                link.send(Command::MuteInterests);
                link
            });
            sim.turns_until("a face for each link", || listener.faces_up() == 3);
            sim.turns_to_rest();
            let (issued, leg) = ask(&listener, "demo/snap/**", 60_000, None);
            assert_eq!(issued, Ok(3), "{case}: every link is asked");
            sim.turns_to_rest();
            let asked = links
                .each_ref()
                .map(|link| link.seen(|s| *s.interest_ids.last().expect("the link was asked")));
            let told = |by: usize, id: u64, key: &'static str| -> Vec<String> {
                links[by].send(Command::AnswerTokenOf(asked[by], id, key));
                sim.turns_to_rest();
                let mut leg = leg.lock();
                leg.replies.drain(..).map(|(_, key, _)| key).collect()
            };
            let (one, other, beside) = (first, 1 - first, 2);
            for (by, id, key, handed, what) in [
                (one, 8, KEY, true, "the first word of it"),
                (other, 8, KEY, false, "the word over the other link"),
                (other, 9, KEY, true, "the node's other token on the key"),
                (one, 9, KEY, false, "that one over the first link"),
                (beside, 8, KEY, true, "another node's of the same id"),
                (other, 0, UNNAMED, true, "one named by no id"),
                (one, 10, UNNAMED, false, "that one named by its id"),
                (one, 11, LAST, true, "the first link's last"),
            ] {
                let expected: &[&str] = if handed { &[key] } else { &[] };
                assert_eq!(told(by, id, key), expected, "{case}: {what}");
            }
            if closes {
                links[one].send(Command::Close);
                sim.turns_until("the first link's end", || listener.faces_up() == 2);
            } else {
                links[one].send(Command::EndAnswer(asked[one]));
            }
            sim.turns_to_rest();
            assert_eq!(told(other, 11, LAST), [""; 0], "{case}: its last again");
            assert_eq!(told(other, 12, LEFT), [LEFT], "{case}: the other's own");
            assert!(!leg.lock().ended, "{case}: CONTROL: two owe");
            for by in [other, beside] {
                links[by].send(Command::EndAnswer(asked[by]));
            }
            sim.turns_to_rest();
            assert!(leg.lock().ended, "{case}: every Final arrived");
        }
    });
}

/// Of a token that answers a snapshot the node that says it is read once, and beside it that of each
/// other link the snapshot still waits on: none of a link whose answer ended, and none at all once its
/// own link alone is waited on. Turned red by a walk that reads the token's node again at each link
/// (`FaceSets::token_beside`), and by one of every link that is up (`Dispatch::said_beside`).
#[cfg(all(feature = "listen", feature = "std", feature = "push"))]
#[test]
fn a_token_that_answers_a_snapshot_reads_the_nodes_of_the_links_still_waited_on() {
    use crate::engine::NODES_READ;
    use core::net::{IpAddr, Ipv4Addr, SocketAddr};
    const LINKS: usize = 4;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listener = sim.open_ip_on(
            super::sim::SESSION_HOST,
            super::client_config()
                .with(|config| CoopConfig {
                    whatami: wz_session_core::WhatAmI::Peer,
                    max_faces: 5,
                    lease_ms: 60_000,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: super::config_zid(0xa1),
                    ..asks
                })
                .listen(vec![format!("tcp/{}:0", super::sim::SESSION_HOST)]),
        );
        let endpoint = super::listened(&listener).pop().expect("one port is bound");
        let _turned = sim.beside(&listener);
        let at: SocketAddr = endpoint
            .strip_prefix("tcp/")
            .and_then(|at| at.parse().ok())
            .expect("the endpoint names its port");
        let links: [_; LINKS] = core::array::from_fn(|n| {
            let n = u8::try_from(n).expect("a few links");
            let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3 + n));
            let link =
                sim.tcp_stand_in_dialling(host, at, 0xc1 + n, wz_session_core::WhatAmI::Peer);
            link.send(Command::MuteInterests);
            link
        });
        sim.turns_until("a face for each link", || listener.faces_up() == LINKS);
        sim.turns_to_rest();
        let (issued, leg) = ask(&listener, "demo/snap/**", 60_000, None);
        assert_eq!(issued, Ok(LINKS), "seed {seed:#x}: every link is asked");
        sim.turns_to_rest();
        let asked = links
            .each_ref()
            .map(|link| link.seen(|s| *s.interest_ids.last().expect("the link was asked")));
        let mut id = 20;
        let mut reads = || {
            id += 1;
            links[0].send(Command::AnswerTokenOf(asked[0], id, "demo/snap/one"));
            let before = NODES_READ.get();
            sim.turns_to_rest();
            assert_eq!(leg.lock().replies.drain(..).count(), 1, "token {id}");
            NODES_READ.get() - before
        };
        assert_eq!(reads(), LINKS, "seed {seed:#x}: its own and three others");
        for (link, asked) in links.iter().zip(asked).take(3).skip(1) {
            link.send(Command::EndAnswer(asked));
        }
        sim.turns_to_rest();
        assert_eq!(reads(), 2, "seed {seed:#x}: its own and the last other");
        links[3].send(Command::EndAnswer(asked[3]));
        sim.turns_to_rest();
        assert_eq!(reads(), 0, "seed {seed:#x}: none but its own is waited on");
        links[0].send(Command::EndAnswer(asked[0]));
        sim.turns_to_rest();
        assert!(leg.lock().ended, "seed {seed:#x}: every Final arrived");
    });
}

/// What the checker searches of a snapshot the session's own tokens answer beside a peer's
/// (`wz_host_sync::model`), every schedule of the thread that asks it and of the one that reads the
/// link the peer answers on.
#[cfg(all(feature = "threads", feature = "model", feature = "liveliness-to-self"))]
mod searches {
    use std::sync::atomic::{AtomicBool, AtomicUsize};

    use wz_host_sync::model::{scope, switch_point};
    use wz_session_core::limits::SessionLimits;

    use super::super::sim::{every_schedule, IpEngine};
    use super::*;

    /// The tokens the session holds itself, the last of them on a key the peer holds one on too.
    const OWN: [&str; 3] = ["demo/snap/a", "demo/snap/b", "demo/snap/both"];
    const PEERS: [&str; 2] = ["demo/snap/both", "demo/snap/peer"];

    /// What a snapshot asked on one thread and read on another came to ([`asked_beside_a_read`]).
    struct Asked {
        /// The keys as they were handed, each with whether the thread that reads handed it.
        handed: Vec<(ReplyKind, String, bool)>,
        /// How many messages the session let go of, in a build that counts them.
        dropped: Option<u64>,
        /// How many of the peer's answers were left where its link holds them.
        left: usize,
    }

    /// A session told each of its own tokens, under `limits`, that holds [`OWN`],
    /// dialling a router that holds [`PEERS`]: asked on one thread and read on another. No call of
    /// the get's ran beside another.
    fn asked_beside_a_read(sim: &Sim, limits: SessionLimits) -> Asked {
        let router = sim.stand_in(CatchAll::None);
        let config = sim.config().under(limits).with(|config| CoopConfig {
            liveliness_to_self: Some(crate::LivelinessToSelf::EachToken),
            ..config
        });
        let engine = sim.open_ip(config);
        for key in OWN {
            engine
                .declare_entity_on_wire(
                    key,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .expect("the engine has liveliness");
        }
        for (id, key) in (10..).zip(PEERS) {
            router.send(Command::HoldToken(id, key));
        }
        sim.reads_until(&engine, "the router to hold its tokens", || {
            router.seen(|s| s.held == PEERS.len())
        });
        let (inside, overlapped) = (Arc::<AtomicBool>::default(), Arc::<AtomicBool>::default());
        let by: Arc<Mutex<Vec<std::thread::ThreadId>>> = Arc::default();
        let session: &IpEngine = &engine;
        let leg = scope(|threads| {
            let (within, beside, by) = (inside.clone(), overlapped.clone(), by.clone());
            let asking = threads.spawn(move || {
                let (issued, leg) =
                    ask_running(session, "demo/snap/**", GetOf::tokens(0), None, move || {
                        if within.swap(true, Ordering::SeqCst) {
                            beside.store(true, Ordering::SeqCst);
                        }
                        by.lock().push(std::thread::current().id());
                        switch_point();
                        within.store(false, Ordering::SeqCst);
                    });
                assert_eq!(issued, Ok(2), "the peer and the session itself");
                leg
            });
            let mut reads = 0;
            sim.reads_until(&engine, "four reads", || {
                reads += 1;
                reads > 4
            });
            asking.join()
        });
        sim.reads_until(&engine, "the snapshot to end", || leg.lock().ended);
        let (leg, by) = (leg.lock(), by.lock());
        assert!(!overlapped.load(Ordering::SeqCst), "{:?}", leg.replies);
        let reader = std::thread::current().id();
        let handed = leg
            .replies
            .iter()
            .zip(by.iter())
            .map(|((kind, key, _), by)| (*kind, key.clone(), *by == reader))
            .collect();
        let counts = wz_capi_port::SessionApi::session_counts(&*engine);
        Asked {
            handed,
            dropped: counts.map(|counts| counts.messages_dropped),
            left: engine.takes.answers_left.load(Ordering::SeqCst),
        }
    }

    /// Each key of [`OWN`] and [`PEERS`] was handed once, as a token that stands.
    fn assert_each_once(handed: &[(ReplyKind, String, bool)]) {
        let mut keys: Vec<_> = handed
            .iter()
            .map(|(kind, key, _)| (*kind, &**key))
            .collect();
        keys.sort_by_key(|&(_, key)| key);
        let each = [OWN[0], OWN[1], OWN[2], PEERS[1]].map(|key| (ReplyKind::Put, key));
        assert_eq!(keys, each, "handed as {handed:?}");
    }

    /// The session's own tokens and the peer's are handed each key once, one call after another,
    /// whichever of the two threads comes to each own token first, and the get is told of none lost.
    /// CONTROL: in some schedule the thread that asks handed an own token, and in some the one that
    /// reads. Turned red by own tokens both threads hand (`GetRow::own_tokens_ahead`), or by a
    /// peer's token admitted before each own one was (`Session::hand_token`).
    #[test]
    fn a_snapshot_is_handed_each_key_once_beside_a_read_of_its_answer() {
        let handed_by: [Arc<AtomicUsize>; 2] = Default::default();
        let count = handed_by.clone();
        every_schedule(move |sim| {
            let Asked {
                handed, dropped, ..
            } = asked_beside_a_read(sim, SessionLimits::defaults());
            assert_eq!(dropped.unwrap_or(0), 0, "none let go of");
            assert_each_once(&handed);
            for (_, key, by_reader) in &handed {
                if OWN.contains(&key.as_str()) {
                    count[usize::from(*by_reader)].fetch_add(1, Ordering::SeqCst);
                }
            }
        });
        assert!(
            handed_by.iter().all(|by| by.load(Ordering::SeqCst) > 0),
            "CONTROL: {handed_by:?}"
        );
    }

    /// Where the session has room for one reply to wait, each key is handed all the same and none is
    /// lost. The key both hold may be handed twice: with no room for the session's own to wait in, the
    /// peer's is handed while some of its own are ahead (`own_answered`). CONTROL: in some schedule an answer of the peer's found no room and was left where its
    /// link holds it, to be read on. Turned red by one admitted with no place taken for it
    /// (`DirectSink::leaves_behind` answering no), which the session lets go of, or by an own token let
    /// go of where it finds no room (`Session::hand_tokens`), its walk moved past it.
    #[test]
    fn a_snapshot_with_room_for_one_waiting_reply_loses_none() {
        let left = Arc::<AtomicUsize>::default();
        let count = left.clone();
        every_schedule(move |sim| {
            let limits = super::super::entity_tables::lowered(|l| {
                l.select_max_pending_replies(Quota::at_most(1))
            });
            let Asked {
                handed,
                dropped,
                left,
            } = asked_beside_a_read(sim, limits);
            assert_eq!(dropped.unwrap_or(0), 0, "none let go of: {handed:?}");
            for key in OWN.into_iter().chain(PEERS) {
                assert!(
                    handed.iter().any(|(_, held, _)| held == key),
                    "{key} is not handed: {handed:?}"
                );
            }
            assert!(
                handed.iter().all(|(kind, ..)| *kind == ReplyKind::Put),
                "the get is told of none lost: {handed:?}"
            );
            count.fetch_add(left, Ordering::SeqCst);
        });
        assert!(
            left.load(Ordering::SeqCst) > 0,
            "CONTROL: a peer's answer left where its link holds it"
        );
    }

    /// How far the two threads of [`beside_a_standing_call`] are.
    #[derive(Default)]
    struct Turns {
        /// The links were asked, and the issue waits for a call of the other thread's.
        asked: bool,
        /// That call stands.
        stands: bool,
        /// The issue returned.
        issued: bool,
    }

    #[derive(Default)]
    struct Met(Mutex<Turns>, wz_host_sync::Condvar);

    impl Met {
        fn wait(&self, so: impl Fn(&Turns) -> bool) {
            let mut turns = self.0.lock();
            while !so(&turns) {
                turns = self.1.wait(turns);
            }
        }
        fn note(&self, note: impl FnOnce(&mut Turns)) {
            note(&mut self.0.lock());
            self.1.notify_all();
        }
    }

    /// The key of the peer's token whose call stands.
    const STANDS: &str = "demo/snap/peer";

    /// The keys a snapshot of `engine` is handed, in order, and none of its messages let go of: a call of
    /// it with the answer of its one peer asked, a token on [`STANDS`], stands on another thread from before the issue hands the first
    /// token the session knows till the issue returned, having asked `legs`.
    fn beside_a_standing_call(sim: &Sim, engine: &IpEngine, legs: usize) -> Vec<String> {
        let met = Arc::<Met>::default();
        let hook = met.clone();
        engine.takes.mid_issue.set(Box::new(move || {
            hook.note(|turns| turns.asked = true);
            hook.wait(|turns| turns.stands);
        }));
        let leg = scope(|threads| {
            let (inside, over) = (met.clone(), met.clone());
            let asking = threads.spawn(move || {
                let (issued, leg) =
                    ask_running(engine, "demo/snap/**", GetOf::tokens(0), None, move || {
                        let first = {
                            let turns = inside.0.lock();
                            turns.asked && !turns.stands
                        };
                        if first {
                            inside.note(|turns| turns.stands = true);
                            inside.wait(|turns| turns.issued);
                        }
                    });
                over.note(|turns| turns.issued = true);
                assert_eq!(issued, Ok(legs));
                leg
            });
            // Read only from here on, so the peer's answer is not there before the call that stands.
            met.wait(|turns| turns.asked);
            sim.reads_until(engine, "the issue to return", || met.0.lock().issued);
            asking.join()
        });
        sim.reads_until(engine, "the snapshot to end", || leg.lock().ended);
        assert!(met.0.lock().stands, "CONTROL");
        let counts = wz_capi_port::SessionApi::session_counts(engine);
        let dropped = counts.map_or(0, |counts| counts.messages_dropped);
        let handed = keys(&leg);
        assert_eq!(dropped, 0, "none let go of: {handed:?}");
        handed
    }

    /// Limits with room for one reply to wait.
    fn room_for_one() -> SessionLimits {
        super::super::entity_tables::lowered(|l| l.select_max_pending_replies(Quota::at_most(1)))
    }

    /// Declare a token of the session's own on each of `keys`.
    fn hold_own(engine: &IpEngine, keys: &[&'static str]) {
        for key in keys {
            engine
                .declare_entity_on_wire(
                    key,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .expect("the engine has liveliness");
        }
    }

    /// The session's own tokens that find no room to wait in while a call of their get stands on
    /// another thread are handed as that call ends, and the get is told of none lost, whether the
    /// session is told each token or each key. The call stands
    /// from before the issue hands the first of them till the issue returned, so of the three it is left
    /// all but one find the one place taken. CONTROL: a call stood so. Turned red by a walk moved past a token its get did not take, by tokens left to nobody
    /// (`Session::hand_tokens`), by the leg they are owed on ended by the issue
    /// (`Session::hand_known_tokens`), or by a row that keeps no key to read them on
    /// (`ReplyAcceptance::Unjudged`).
    fn own_tokens_beside_a_standing_call(told: crate::LivelinessToSelf) {
        const OWN: [&str; 4] = ["demo/snap/a", "demo/snap/b", "demo/snap/c", "demo/snap/d"];
        every_schedule(move |sim| {
            let router = sim.stand_in(CatchAll::None);
            let config = sim
                .config()
                .under(room_for_one())
                .with(|config| CoopConfig {
                    liveliness_to_self: Some(told),
                    ..config
                });
            let engine = sim.open_ip(config);
            hold_own(&engine, &OWN);
            router.send(Command::HoldToken(10, STANDS));
            sim.reads_until(&engine, "the router to hold its token", || {
                router.seen(|s| s.held == 1)
            });
            // The peer and the session itself.
            let handed = beside_a_standing_call(sim, &engine, 2);
            assert_eq!(handed, [OWN[0], OWN[1], OWN[2], OWN[3], STANDS]);
        });
    }

    #[test]
    fn own_tokens_with_no_room_beside_a_standing_call_are_handed_as_it_ends() {
        own_tokens_beside_a_standing_call(crate::LivelinessToSelf::EachToken);
    }

    #[cfg(feature = "liveliness-by-key")]
    #[test]
    fn own_keys_with_no_room_beside_a_standing_call_are_handed_as_it_ends() {
        own_tokens_beside_a_standing_call(crate::LivelinessToSelf::EachKey);
    }

    /// The tokens of a client the session does not ask, handed from its own tables, are handed as a call
    /// of the get that stands on another thread ends where they find it standing, each key once,
    /// behind those of the session's own where it is told of them; and the get, which the router beside
    /// the client answers, is told of none lost. CONTROL: a call stood so. Turned red by a token the walk moved past with no
    /// place for it, by the client's leg ended by the issue that left its tokens
    /// (`Session::hand_known_tokens`), or by tokens left to nobody
    /// (`Session::hand_tokens_left`).
    #[cfg(all(feature = "listen", feature = "queryable"))]
    fn a_clients_tokens_beside_a_standing_call(told: Option<crate::LivelinessToSelf>) {
        use std::net::SocketAddr;

        use wz_session_core::WhatAmI;

        use super::super::sim::host;

        const CLIENTS: [&str; 3] = ["demo/snap/a", "demo/snap/b", "demo/snap/both"];
        const OWN: [&str; 3] = ["demo/snap/both", "demo/snap/c", "demo/snap/d"];
        every_schedule(move |sim| {
            let at = SocketAddr::new(host(2), 7447);
            let config = super::super::client_config()
                .under(room_for_one())
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    liveliness_to_self: told,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: super::super::config_zid(0xa1),
                    ..asks
                })
                .listen(vec![format!("tcp/{at}")]);
            let engine = sim.open_ip_on(host(2), config);
            let dialled = |last: u8, zid: u8, whatami: WhatAmI| {
                let faces = engine.faces_up();
                let node =
                    sim.tcp_stand_in_dialling_with(host(last), at, zid, whatami, CatchAll::None);
                sim.reads_until(&engine, "the node's face", || {
                    sim.turn();
                    engine.faces_up() == faces + 1
                });
                node
            };
            let client = dialled(3, 0xc1, WhatAmI::Client);
            let router = dialled(4, 0xb1, WhatAmI::Router);
            for (id, key) in (1..).zip(CLIENTS) {
                client.send(Command::DeclareToken(id, key));
            }
            router.send(Command::HoldToken(10, STANDS));
            sim.reads_until(&engine, "the nodes' tokens", || {
                sim.turn();
                router.seen(|s| s.held == 1)
            });
            sim.rest(&engine);
            let (mut keys, mut legs) = (CLIENTS.to_vec(), 1);
            if told.is_some() {
                hold_own(&engine, &OWN);
                (keys, legs) = ([&CLIENTS[..], &OWN[1..]].concat(), 2);
            }
            keys.push(STANDS);
            assert_eq!(beside_a_standing_call(sim, &engine, legs), keys);
        });
    }

    #[cfg(all(feature = "listen", feature = "queryable"))]
    #[test]
    fn a_clients_tokens_with_no_room_beside_a_standing_call_are_handed_as_it_ends() {
        a_clients_tokens_beside_a_standing_call(None);
    }

    #[cfg(all(feature = "listen", feature = "queryable"))]
    #[test]
    fn a_clients_tokens_behind_the_sessions_own_are_handed_as_a_standing_call_ends() {
        a_clients_tokens_beside_a_standing_call(Some(crate::LivelinessToSelf::EachToken));
    }

    #[cfg(all(
        feature = "listen",
        feature = "queryable",
        feature = "liveliness-by-key"
    ))]
    #[test]
    fn a_clients_tokens_behind_the_sessions_own_keys_are_handed_as_a_standing_call_ends() {
        a_clients_tokens_beside_a_standing_call(Some(crate::LivelinessToSelf::EachKey));
    }
}
