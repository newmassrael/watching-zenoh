// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer whose link may have lost a declaration is asked again for what it declares
//! (`wz_session_core::reask`), and is read by what it declares once it answered whole.

use wz_capi_port::{ListenerAsk, LivelinessSink};
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};

use crate::tests::ByNumber;

use super::*;

/// How long the clock moves between two looks at the world.
const STEP_MS: u64 = 500;

/// How long it moves between two looks where a wait is measured: a step the link could not take is
/// taken again within it.
const FINE_STEP_MS: u64 = 20;

/// Longer than every wait before an ask and the wait for its answer.
const LONG_MS: u64 = 3 * ROUTER_LEASE_MS;

/// What a matching listener was told, in order.
pub(super) type Matches = Arc<Mutex<Vec<bool>>>;

/// The clock moves by `ms`, the world resting after each step of it.
fn passes(sim: &Sim, engine: &IpEngine, ms: u64) {
    passes_by(sim, engine, ms, STEP_MS);
}

/// [`passes`], in steps of `step_ms`.
fn passes_by(sim: &Sim, engine: &IpEngine, ms: u64, step_ms: u64) {
    for _ in 0..ms / step_ms {
        sim.advance_ms(step_ms);
        sim.rest(engine);
    }
}

/// How many Interests and ends of one `peer` read.
fn asks(peer: &StandIn) -> usize {
    peer.seen(|seen| seen.interest_ids.len())
}

/// The id `peer` is next asked under, past the first `before` Interests it read, and how long the
/// ask took to come.
fn next_ask(sim: &Sim, engine: &IpEngine, peer: &StandIn, before: usize) -> (u64, u64) {
    let mut waited = 0;
    while asks(peer) == before {
        assert!(waited < LONG_MS, "the peer was not asked");
        passes(sim, engine, STEP_MS);
        waited += STEP_MS;
    }
    let (ids, shapes) = peer.seen(|seen| {
        (
            seen.interest_ids[before..].to_vec(),
            seen.interest_shapes[before..].to_vec(),
        )
    });
    assert_eq!(ids.len(), 1, "one ask");
    assert!(shapes[0].is_some(), "an ask, and no end of one");
    (ids[0], waited)
}

/// A write filter on [`KEY`] over the links of `engine`, and what its matching listener is told.
pub(super) fn filtered(engine: &IpEngine) -> (wz_capi_port::FilterId, Matches) {
    let filter = engine
        .declare_write_filter(
            FilterPlane::Subscribers,
            KEY,
            &WireKey::literal(),
            Some(InterestAsk {
                mapping_id: 0,
                suffix: Some(KEY),
                aggregate: false,
            }),
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    let told = Matches::default();
    let into = Arc::clone(&told);
    engine
        .declare_filter_matching_listener(
            filter,
            MatchingSink::shared(move |matching: bool| into.lock().unwrap().push(matching)),
        )
        .expect("a row is free");
    (filter, told)
}

/// The peer of `peer` declares `subscribers` and ends its initial declarations, answering no Interest
/// of itself.
fn declares(sim: &Sim, engine: &IpEngine, peer: &StandIn, subscribers: &[(u32, &'static str)]) {
    peer.send(Command::MuteInterests);
    for &(id, key) in subscribers {
        peer.send(Command::DeclareSubscriber(id, key));
    }
    peer.send(Command::FinishInitial);
    sim.rest(engine);
}

/// A frame of `peer` is lost, and the next, a declaration of no one's key, shows it.
fn loses_a_frame(sim: &Sim, engine: &IpEngine, peer: &StandIn) {
    peer.send(Command::SkipReliable);
    peer.send(Command::DeclareSubscriber(3, "demo/another"));
    sim.rest(engine);
}

/// `peer` numbers [`KEY`] 1 and a token's key 3 and declares the subscriber 2 and the token 5 on them
/// by those numbers, all lost, then shows the loss, and from now on answers each Interest with
/// the two by the numbers alone.
fn loses_numbered_keys(sim: &Sim, engine: &IpEngine, peer: &StandIn) {
    peer.send(Command::SkipReliable);
    peer.send(Command::AnswersByNumber(ByNumber {
        subscribers: &[(2, 1)],
        tokens: &[(5, 3)],
    }));
    peer.send(Command::DeclareSubscriber(3, "demo/another"));
    sim.rest(engine);
}

/// The link to `peer` stands, the listener of `told` told of a match, until the session closes it,
/// telling `peer` so: after how long.
fn is_let_go_of(sim: &Sim, engine: &IpEngine, peer: &StandIn, told: &Matches, what: &str) -> u64 {
    let mut waited = 0;
    while engine.faces_up() != 0 {
        assert!(waited < LONG_MS, "the link stands, {what}");
        assert_eq!(told.lock().unwrap().last(), Some(&true), "{what}");
        passes_by(sim, engine, FINE_STEP_MS, FINE_STEP_MS);
        waited += FINE_STEP_MS;
    }
    assert!(peer.seen(|seen| seen.read_a_close), "a Close, {what}");
    assert!(!SessionDrive::is_closed(engine), "{what}");
    waited
}

/// What a liveliness subscriber on `demo/t/*` is told.
type Tokens = Arc<Mutex<Vec<(LivelinessSampleKind, String)>>>;

/// A liveliness subscriber of `engine` on `demo/t/*`, and what it is told.
fn watched(engine: &IpEngine) -> Tokens {
    let told = Tokens::default();
    let into = Arc::clone(&told);
    engine
        .declare_entity_on_wire(
            "demo/t/*",
            WireKey::literal(),
            None,
            ListenerAsk::liveliness_subscriber(
                false,
                LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                    into.lock()
                        .unwrap()
                        .push((sample.kind, sample.keyexpr.to_owned()));
                }),
            ),
        )
        .expect("a row is free");
    told
}

/// The policy a session that reacts to a loss over a datagram link is opened under.
fn synced() -> SessionPolicy {
    policy_of(ReliableGapReconnect::UntilDeclarationsSynced)
}

/// How a session may be opened beside a peer that holds no dictionary of key ids: with none itself,
/// and with one whose ids 1 and 3, numbers such a peer gives keys of its own, are other keys', under
/// the form that names no key by them and the one that does. `shared` vouches for its peers, and one
/// that numbers keys of its own is known there by what it declares ([`numbers_its_own`]).
fn dictionaries() -> Vec<(SessionPolicy, crate::OpenKeyIds)> {
    #[cfg(feature = "shared-key-ids")]
    let held = [
        wz_session_core::policy::KeyWireForm::Declared,
        wz_session_core::policy::KeyWireForm::Shared,
    ]
    .map(|form| {
        let mut policy = synced();
        policy
            .select_key_wire_form(form)
            .expect("a test build carries every value");
        let ids = wz_session_core::shared_key_ids::KeyIds::new([
            (1, "demo/dictionary"),
            (3, "demo/dictionary/too"),
            (9, "demo/dictionary/third"),
        ]);
        (
            policy,
            crate::OpenKeyIds::shared(ids.expect("a valid dictionary")),
        )
    });
    #[cfg(not(feature = "shared-key-ids"))]
    let held = [];
    core::iter::once((synced(), crate::OpenKeyIds::none()))
        .chain(held)
        .collect()
}

/// `peer` numbers a key of its own 9, the number of another key in the dictionaries of
/// [`dictionaries`], which the link does not lose.
fn numbers_its_own(sim: &Sim, engine: &IpEngine, peer: &StandIn) {
    peer.send(Command::DeclareKeyexpr(9, "demo/unwatched"));
    sim.rest(engine);
}

/// Whether a put through `filter` was sent to `peer`.
fn put_goes(sim: &Sim, engine: &IpEngine, peer: &StandIn, filter: wz_capi_port::FilterId) -> bool {
    let before = peer.seen(|seen| seen.pushes);
    let _ = engine.publish_filtered(filter, b"x", FilteredWrite::Options(&PublishOptions::put()));
    sim.rest(engine);
    peer.seen(|seen| seen.pushes) > before
}

/// A subscriber whose undeclaration the link lost is let go of once the peer, asked again, does not
/// say it: the matching listener is told so, and a put on its key goes as before, over a link no put
/// is held back from. What the peer does say again, or declares while it answers, stands, and the
/// ask is ended and not made again.
/// CONTROL: until the answer is whole the subscriber is read as it was. Turned red by an answer that
/// lets go of nothing (`SlotObserverOf::let_go_unheard_among`), and by one whose declarations clear
/// no mark (`RemoteDeclPeer::heard`).
#[test]
fn what_a_peer_does_not_say_again_is_let_go_of() {
    each_seed(|seed| {
        for stays in [false, true] {
            let what = format!("stays: {stays} (seed {seed:#x})");
            let (sim, engine, peer) = dialled_by(seed, "udp", WhatAmI::Peer);
            let (filter, told) = filtered(&engine);
            declares(&sim, &engine, &peer, &[(1, KEY), (2, "demo/kept")]);
            assert_eq!(*told.lock().unwrap(), [true], "CONTROL: it matches, {what}");
            let before = asks(&peer);
            loses_a_frame(&sim, &engine, &peer);
            assert_eq!(asks(&peer), before, "not at once, {what}");
            let (ask, waited) = next_ask(&sim, &engine, &peer, before);
            assert!(waited >= 2 * STEP_MS, "after {waited} ms, {what}");
            if stays {
                peer.send(Command::DeclareSubscriber(4, KEY));
            }
            peer.send(Command::SayAgain {
                ask,
                subscribers: &[(2, "demo/kept")],
                tokens: &[],
                whole: false,
            });
            sim.rest(&engine);
            assert_eq!(*told.lock().unwrap(), [true], "the answer comes, {what}");
            peer.send(Command::SayAgain {
                ask,
                subscribers: &[(3, "demo/another")],
                tokens: &[],
                whole: true,
            });
            sim.rest(&engine);
            let expected: &[bool] = if stays { &[true] } else { &[true, false] };
            assert_eq!(*told.lock().unwrap(), expected, "the answer came, {what}");
            assert!(
                put_goes(&sim, &engine, &peer, filter),
                "a link that may lose a declaration is held no put back from, {what}"
            );
            passes(&sim, &engine, LONG_MS);
            peer.seen(|seen| {
                assert_eq!(seen.interest_ids[before..], [ask, ask], "{what}");
                assert!(seen.interest_shapes[before + 1].is_none(), "{what}");
            });
            assert_eq!(engine.faces_up(), 1, "{what}");
            SessionDrive::close(&*engine);
        }
    });
}

/// A subscriber and a token whose keys' numbers the link lost with them are named by the numbers
/// alone in each answer: what the number names is not known, so the answer lets go of nothing, and
/// the link is closed for a new one, over which the peer says both keys. Turned red by an answer read
/// as whole for its end alone (`Reask::unknown_number`), and by a number read in the session's
/// dictionary, which the peer does not hold (`SubscriberPeer::reads_dictionary`).
#[test]
fn a_key_whose_number_the_link_lost_is_learnt_over_a_new_link() {
    each_seed(|seed| {
        for (at, (policy, ids)) in dictionaries().into_iter().enumerate() {
            let what = format!("dictionary {at} (seed {seed:#x})");
            let (sim, engine, peer) = dialled_by_keyed(policy, ids, seed, "udp", WhatAmI::Peer);
            let (_, told) = filtered(&engine);
            let tokens = watched(&engine);
            declares(&sim, &engine, &peer, &[(1, "demo/other")]);
            assert_eq!(*told.lock().unwrap(), [] as [bool; 0], "CONTROL: {what}");
            numbers_its_own(&sim, &engine, &peer);
            loses_numbered_keys(&sim, &engine, &peer);
            assert_eq!(*told.lock().unwrap(), [true], "{what}");
            let _ = is_let_go_of(&sim, &engine, &peer, &told, &what);
            assert_eq!(*told.lock().unwrap(), [true, false], "gone with it, {what}");
            assert_eq!(*tokens.lock().unwrap(), [], "{what}");
            drop(peer);
            let peer = dials(&sim, &engine, "udp", WhatAmI::Peer);
            peer.send(Command::DeclareToken(5, "demo/t/lost"));
            declares(&sim, &engine, &peer, &[(2, KEY)]);
            assert_eq!(*told.lock().unwrap(), [true, false, true], "{what}");
            assert_eq!(
                *tokens.lock().unwrap(),
                [(LivelinessSampleKind::Put, "demo/t/lost".to_owned())],
                "{what}"
            );
            let before = asks(&peer);
            passes(&sim, &engine, LONG_MS);
            assert_eq!(asks(&peer), before, "nothing lost, nothing asked, {what}");
            assert_eq!(engine.faces_up(), 1, "{what}");
            SessionDrive::close(&*engine);
        }
    });
}

/// The recovery of a number the link lost takes no longer for the messages that name it: a peer that
/// answers no ask for its key, as zenoh's node answers none, has the link closed for a new one as soon
/// with them as without, whether the first comes with the loss, before or after it; and the key is
/// asked for as the first comes. Turned red by an ask for what the peer declares that waits for the
/// asks for a number to end (`Reask::unread`, `Reask::gap`).
#[test]
fn a_number_named_meanwhile_holds_back_no_recovery() {
    const NUMBER: wz_session_core::wire_id::ExprId = 1;
    each_seed(|seed| {
        let let_go_of = |values: Option<u64>, before_loss: bool| {
            let what = format!("{values:?}, before {before_loss} (seed {seed:#x})");
            let (sim, engine, peer) = dialled_by_under(
                ReliableGapReconnect::UntilDeclarationsSynced,
                seed,
                "udp",
                WhatAmI::Peer,
            );
            let (_, told) = filtered(&engine);
            declares(&sim, &engine, &peer, &[]);
            let put = || {
                peer.send(Command::PushById(NUMBER, None, b"x"));
                sim.rest(&engine);
            };
            if before_loss {
                put();
            }
            loses_numbered_keys(&sim, &engine, &peer);
            let asked = || {
                let ask = wz_session_core::reask::key_ask(NUMBER);
                peer.seen(|seen| seen.interest_ids.iter().filter(|id| **id == ask).count())
            };
            let mut waited = 0;
            while engine.faces_up() != 0 {
                assert!(waited < 2 * LONG_MS, "the link stands, {what}");
                if values.is_some_and(|from| waited >= from) {
                    put();
                    assert!(asked() >= 1, "at once, {what}");
                }
                passes_by(&sim, &engine, 100, FINE_STEP_MS);
                waited += 100;
            }
            assert_eq!(told.lock().unwrap().last(), Some(&false), "{what}");
            waited
        };
        let without = let_go_of(None, false);
        for (from, before_loss) in [(0, false), (500, false), (0, true)] {
            let with = let_go_of(Some(from), before_loss);
            assert!(
                with <= without + 100,
                "{with} ms with values from {from}, {without} without, {before_loss} \
                 (seed {seed:#x})"
            );
        }
    });
}

/// A token a peer of a link that lost nothing says again and again, under the id and the key it said
/// it by, is told once, and said by a second id once more. Turned red by a repeat of an id bound
/// anew (`RemoteTokens::told_declared`).
#[test]
fn a_token_a_peer_says_again_over_its_link_is_told_once() {
    each_seed(|seed| {
        for scheme in ["tcp", "udp"] {
            let (sim, engine, peer) = dialled_by(seed, scheme, WhatAmI::Peer);
            let tokens = watched(&engine);
            let told = |ids: &[u32]| {
                for &id in ids {
                    peer.send(Command::DeclareToken(id, "demo/t/again"));
                    passes(&sim, &engine, STEP_MS);
                }
                core::mem::take(&mut *tokens.lock().unwrap())
            };
            let once = [(LivelinessSampleKind::Put, "demo/t/again".to_owned())];
            assert_eq!(told(&[5; 6]), once, "{scheme} (seed {seed:#x})");
            assert_eq!(told(&[6, 5, 6]), once, "CONTROL: {scheme} (seed {seed:#x})");
            SessionDrive::close(&*engine);
        }
    });
}

/// A declaration that names a number the link lost long before it, a whole answer since, is read as
/// one of any key, and the peer is asked again: the answer that names the number has the link
/// closed for a new one. Turned red by a number judged in an answer alone (`Reask::unknown_number`).
#[test]
fn a_number_lost_before_it_was_used_is_learnt_as_well() {
    each_seed(|seed| {
        for (at, (policy, ids)) in dictionaries().into_iter().enumerate() {
            let what = format!("dictionary {at} (seed {seed:#x})");
            let (sim, engine, peer) = dialled_by_keyed(policy, ids, seed, "udp", WhatAmI::Peer);
            let (_, told) = filtered(&engine);
            declares(&sim, &engine, &peer, &[]);
            numbers_its_own(&sim, &engine, &peer);
            peer.send(Command::SkipReliable);
            peer.send(Command::AnswersByNumber(ByNumber {
                subscribers: &[],
                tokens: &[],
            }));
            peer.send(Command::DeclareSubscriber(3, "demo/another"));
            passes(&sim, &engine, LONG_MS);
            assert_eq!(*told.lock().unwrap(), [true, false], "CONTROL: {what}");
            assert_eq!(engine.faces_up(), 1, "CONTROL: {what}");
            peer.send(Command::AnswersByNumber(ByNumber {
                subscribers: &[(2, 1)],
                tokens: &[],
            }));
            peer.send(Command::DeclareSubscriberById(1, 2));
            sim.rest(&engine);
            assert_eq!(*told.lock().unwrap(), [true, false, true], "{what}");
            let _ = is_let_go_of(&sim, &engine, &peer, &told, &what);
            SessionDrive::close(&*engine);
        }
    });
}

/// The peer numbers two keys and the link loses that alone: the subscriber and the token it declares
/// next by the numbers name no key of this node's, so a publisher and a liveliness subscriber
/// declared later still are told no false key, and the link is closed for a new one, over which
/// both are told what the peer declared. Turned red by a number read in a dictionary the peer did
/// not announce (`LinkKeys::reads_by_ids`): the subscriber is then one of the dictionary's key, the
/// answer is whole, and the link stands with the key and the token never told.
#[test]
fn a_late_publisher_is_told_of_a_key_whose_number_alone_was_lost() {
    each_seed(|seed| {
        for (at, (policy, ids)) in dictionaries().into_iter().enumerate() {
            let what = format!("dictionary {at} (seed {seed:#x})");
            let (sim, engine, peer) = dialled_by_keyed(policy, ids, seed, "udp", WhatAmI::Peer);
            declares(&sim, &engine, &peer, &[]);
            numbers_its_own(&sim, &engine, &peer);
            peer.send(Command::SkipReliable);
            peer.send(Command::AnswersByNumber(ByNumber {
                subscribers: &[(2, 1)],
                tokens: &[(5, 3)],
            }));
            peer.send(Command::DeclareSubscriberById(1, 2));
            sim.rest(&engine);
            let (_, told) = filtered(&engine);
            let tokens = watched(&engine);
            sim.rest(&engine);
            assert_eq!(*told.lock().unwrap(), [true], "of any key, {what}");
            let _ = is_let_go_of(&sim, &engine, &peer, &told, &what);
            assert_eq!(*tokens.lock().unwrap(), [], "{what}");
            drop(peer);
            let peer = dials(&sim, &engine, "udp", WhatAmI::Peer);
            peer.send(Command::DeclareToken(5, "demo/t/lost"));
            declares(&sim, &engine, &peer, &[(2, KEY)]);
            assert_eq!(*told.lock().unwrap(), [true, false, true], "{what}");
            assert_eq!(
                *tokens.lock().unwrap(),
                [(LivelinessSampleKind::Put, "demo/t/lost".to_owned())],
                "{what}"
            );
            SessionDrive::close(&*engine);
        }
    });
}

/// A link that loses a number each time it is opened again is closed after longer and longer waits,
/// up to the peer's lease, and after four of those the next stands, its peer read as one that may
/// have declared any key: six in a row at the defaults, and nine where the session's keep-alives are
/// a twentieth of its peer's lease, whose doubled waits take longer to come to it. Turned red by a
/// count that goes with its link (`Reopened`), and by one with no last (`Pace::spent`).
#[test]
fn a_link_that_loses_a_number_each_time_is_opened_again_less_and_less_often() {
    use wz_session_core::session_init_params::KeepAliveConf;
    let cases: [(u64, KeepAliveConf, &[u64]); 2] = [
        (ROUTER_LEASE_MS, KeepAliveConf::PICO, &[0, 1, 2, 4, 4, 4]),
        (
            ROUTER_LEASE_MS / 10,
            KeepAliveConf::new(2),
            &[0, 1, 2, 4, 8, 16, 20, 20, 20],
        ),
    ];
    // Two keep-alives a lease keep one only where each goes an interval after the last send.
    let cases = &cases[..1 + usize::from(cfg!(feature = "keep-alive-after-send"))];
    each_seed(|seed| {
        for &(lease_ms, keep_alive, mores) in cases {
            let what = format!("a lease of {lease_ms} (seed {seed:#x})");
            let stated = client_config().with(|config| crate::CoopConfig {
                lease_ms,
                keep_alive,
                ..config
            });
            let none = crate::OpenKeyIds::none();
            let (sim, engine, mut peer) =
                dialled_by_stated(stated, synced(), none, seed, "udp", WhatAmI::Peer);
            let (_, told) = filtered(&engine);
            let mut waits = Vec::new();
            for _ in mores {
                declares(&sim, &engine, &peer, &[]);
                loses_numbered_keys(&sim, &engine, &peer);
                waits.push(is_let_go_of(&sim, &engine, &peer, &told, &what));
                drop(peer);
                peer = dials(&sim, &engine, "udp", WhatAmI::Peer);
            }
            let interval = keep_alive.interval_ms(lease_ms);
            for (at, more) in mores.iter().enumerate() {
                let more = (more * interval).min(ROUTER_LEASE_MS);
                let past = waits[at].abs_diff(waits[0] + more);
                assert!(past <= 5 * FINE_STEP_MS, "{at} of {waits:?} {what}");
            }
            declares(&sim, &engine, &peer, &[]);
            loses_numbered_keys(&sim, &engine, &peer);
            passes(&sim, &engine, LONG_MS);
            assert_eq!(engine.faces_up(), 1, "{what}");
            assert_eq!(told.lock().unwrap().last(), Some(&true), "{what}");
            SessionDrive::close(&*engine);
        }
    });
}

/// Two peers whose links are closed for new ones together, and come back each where the other's was,
/// keep a count each: neither link is closed past the last of its own. Turned red by a count written
/// over another peer's (`Session::turn_reask`).
#[test]
fn peers_that_come_back_in_each_others_place_keep_their_counts() {
    const TIMES: usize = 6;
    each_seed(|seed| {
        let what = format!("(seed {seed:#x})");
        let (sim, engine, peer) = dialled_by(seed, "udp", WhatAmI::Peer);
        drop(peer);
        let (_, told) = filtered(&engine);
        sim.advance_ms(ROUTER_LEASE_MS + STEP_MS);
        sim.reads_until(&engine, "CONTROL: the first link to end", || {
            engine.faces_up() == 0
        });
        let mut order = [(3, 0xc1), (4, 0xc2)];
        for round in 0..=TIMES {
            let peers = order.map(|(last, zid)| {
                let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
                let peer = sim.udp_stand_in_dialling(host, LISTENER, zid, WhatAmI::Peer);
                sim.reads_until(&engine, "the stand-in's link", || peer.established());
                peer
            });
            for peer in &peers {
                declares(&sim, &engine, peer, &[]);
                loses_numbered_keys(&sim, &engine, peer);
            }
            if round == TIMES {
                passes(&sim, &engine, LONG_MS);
                assert_eq!(engine.faces_up(), 2, "the last links stand, {what}");
                drop(peers);
            } else {
                let mut waited = 0;
                while engine.faces_up() != 0 {
                    assert!(waited < LONG_MS, "round {round}: a link stands, {what}");
                    passes(&sim, &engine, STEP_MS);
                    waited += STEP_MS;
                }
            }
            order.reverse();
        }
        assert_eq!(told.lock().unwrap().last(), Some(&true), "{what}");
        SessionDrive::close(&*engine);
    });
}

/// A peer that dialled the link it closes for a new one dials it again, though its session dials no
/// lost link again, and goes on where no one answers. Turned red by a life that lets go of
/// the link as of any other (`UnicastLink::reopen`).
#[test]
fn a_peer_dials_again_the_link_it_closed_for_a_lost_number() {
    each_seed(|seed| {
        for answered in [true, false] {
            let what = format!("answered {answered} (seed {seed:#x})");
            let sim = Sim::new(seed);
            let peer_at =
                || sim.stand_in_announcing(STAND_IN_AT, 0xc1, WhatAmI::Peer, CatchAll::None);
            let peer = peer_at();
            let config = client_config()
                .with(|config| crate::CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .dial(vec![format!("udp/{STAND_IN_AT}")]);
            let engine = sim.open_ip_under(config, synced());
            sim.rest(&engine);
            let (_, told) = filtered(&engine);
            declares(&sim, &engine, &peer, &[]);
            loses_numbered_keys(&sim, &engine, &peer);
            let _ = is_let_go_of(&sim, &engine, &peer, &told, &what);
            drop(peer);
            if answered {
                let peer = peer_at();
                passes(&sim, &engine, 2 * STEP_MS);
                assert_eq!(engine.faces_up(), 1, "{what}");
                declares(&sim, &engine, &peer, &[(2, KEY)]);
                assert_eq!(*told.lock().unwrap(), [true, false, true], "{what}");
            } else {
                passes(&sim, &engine, 2 * LONG_MS);
                assert!(!SessionDrive::is_closed(&*engine), "{what}");
                let _peer = peer_at();
                passes(&sim, &engine, LONG_MS);
                assert_eq!(engine.faces_up(), 0, "its dials have an end, {what}");
            }
            SessionDrive::close(&*engine);
        }
    });
}

/// The liveliness subscribers are told once each of a token the link lost the declaration of and
/// of one it lost the undeclaration of, and nothing more of the one that stood. Turned red by an
/// answer read as a history's (`Reask::names`), which is told to no one, and by unheard tokens
/// handed to no one (`Session::hand_unheard_tokens`).
#[test]
fn a_token_the_link_lost_is_told_once_the_peer_says_it_again() {
    use LivelinessSampleKind::{Delete, Put};
    each_seed(|seed| {
        let (sim, engine, peer) = dialled_by(seed, "udp", WhatAmI::Peer);
        let told = watched(&engine);
        peer.send(Command::DeclareToken(1, "demo/t/gone"));
        peer.send(Command::DeclareToken(2, "demo/t/kept"));
        declares(&sim, &engine, &peer, &[]);
        assert_eq!(
            std::mem::take(&mut *told.lock().unwrap()),
            [
                (Put, "demo/t/gone".to_owned()),
                (Put, "demo/t/kept".to_owned())
            ],
            "CONTROL: the tokens are told (seed {seed:#x})"
        );
        let before = asks(&peer);
        loses_a_frame(&sim, &engine, &peer);
        let (ask, _) = next_ask(&sim, &engine, &peer, before);
        peer.send(Command::SayAgain {
            ask,
            subscribers: &[(3, "demo/another")],
            tokens: &[(2, "demo/t/kept"), (5, "demo/t/new")],
            whole: true,
        });
        sim.rest(&engine);
        passes(&sim, &engine, LONG_MS);
        assert_eq!(
            *told.lock().unwrap(),
            [
                (Put, "demo/t/new".to_owned()),
                (Delete, "demo/t/gone".to_owned())
            ],
            "(seed {seed:#x})"
        );
        SessionDrive::close(&*engine);
    });
}

/// An answer the link lost a frame of lets go of nothing: the ask is ended, and the next, answered
/// whole, does. Turned red by a loss that leaves the marks of an ask under way (`Reask::gap`).
#[test]
fn an_answer_with_a_loss_in_it_is_asked_for_again() {
    each_seed(|seed| {
        let (sim, engine, peer) = dialled_by(seed, "udp", WhatAmI::Peer);
        let (_, told) = filtered(&engine);
        declares(&sim, &engine, &peer, &[(1, KEY)]);
        let before = asks(&peer);
        loses_a_frame(&sim, &engine, &peer);
        let (first, _) = next_ask(&sim, &engine, &peer, before);
        peer.send(Command::SkipReliable);
        peer.send(Command::SayAgain {
            ask: first,
            subscribers: &[],
            tokens: &[],
            whole: true,
        });
        sim.rest(&engine);
        assert_eq!(*told.lock().unwrap(), [true], "(seed {seed:#x})");
        peer.seen(|seen| {
            assert_eq!(
                seen.interest_ids[before..],
                [first, first],
                "(seed {seed:#x})"
            );
        });
        let (second, _) = next_ask(&sim, &engine, &peer, before + 2);
        assert_ne!(second, first, "an ask of its own (seed {seed:#x})");
        peer.send(Command::SayAgain {
            ask: second,
            subscribers: &[(3, "demo/another")],
            tokens: &[],
            whole: true,
        });
        sim.rest(&engine);
        assert_eq!(*told.lock().unwrap(), [true, false], "(seed {seed:#x})");
        SessionDrive::close(&*engine);
    });
}

/// A peer that answers no ask is asked six times at the link's defaults, each ended, and then no
/// more; what it declared stands, a key it may have declared matches, and its link is kept. Turned
/// red by waits with no last one (`Pace::spent`), and by an unanswered ask that lets go of what is
/// marked.
#[test]
fn a_peer_that_answers_nothing_is_asked_no_more_after_a_while() {
    each_seed(|seed| {
        let (sim, engine, peer) = dialled_by(seed, "udp", WhatAmI::Peer);
        let (filter, told) = filtered(&engine);
        declares(&sim, &engine, &peer, &[(1, "demo/other")]);
        let before = asks(&peer);
        loses_a_frame(&sim, &engine, &peer);
        assert_eq!(
            *told.lock().unwrap(),
            [true],
            "a match may be (seed {seed:#x})"
        );
        passes(&sim, &engine, 16 * ROUTER_LEASE_MS);
        let read = asks(&peer);
        let shapes: Vec<bool> = peer.seen(|seen| {
            seen.interest_shapes[before..]
                .iter()
                .map(Option::is_some)
                .collect()
        });
        assert_eq!(shapes, [true, false].repeat(6), "(seed {seed:#x})");
        passes(&sim, &engine, 4 * ROUTER_LEASE_MS);
        assert_eq!(asks(&peer), read, "asked no more (seed {seed:#x})");
        assert_eq!(*told.lock().unwrap(), [true], "(seed {seed:#x})");
        assert!(put_goes(&sim, &engine, &peer, filter), "(seed {seed:#x})");
        assert_eq!(engine.faces_up(), 1, "(seed {seed:#x})");
        SessionDrive::close(&*engine);
    });
}

/// No client and no router is asked, nor a peer where the session reacts to no loss: each keeps the
/// view it had. Turned red by an ask made whoever the two meet as
/// (`SessionLinkActions::asks_declarations`).
#[test]
fn a_peer_alone_is_asked_again() {
    each_seed(|seed| {
        let synced = ReliableGapReconnect::UntilDeclarationsSynced;
        for (gap, whatami) in [
            (synced, WhatAmI::Client),
            (synced, WhatAmI::Router),
            (ReliableGapReconnect::Off, WhatAmI::Peer),
        ] {
            let (sim, engine, peer) = dialled_by_under(gap, seed, "udp", whatami);
            declares(&sim, &engine, &peer, &[(1, "demo/other")]);
            let before = asks(&peer);
            loses_a_frame(&sim, &engine, &peer);
            passes(&sim, &engine, LONG_MS);
            assert_eq!(asks(&peer), before, "{gap:?} {whatami:?} (seed {seed:#x})");
            assert_eq!(engine.faces_up(), 1, "{gap:?} {whatami:?} (seed {seed:#x})");
            SessionDrive::close(&*engine);
        }
    });
}
