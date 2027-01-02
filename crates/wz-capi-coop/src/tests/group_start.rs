// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The members of a group that open together: each asks the group for what stands and answers the
//! others, and says a JOIN once for each node it meets, not once for each ask. And a member that
//! takes what a group sends by the rules of either upstream, which drops what a node sends before
//! it heard that node's JOIN, has each member's answer whole. Every member is stepped by the test's
//! turns (`group_stack::Turns`), so a build of one thread runs them too.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use wz_capi_port::group::GroupDeclarations;
use wz_capi_port::{EntityRow, ListenerAsk, LivelinessSink, SessionDrive, WireKey};
use wz_codecs::declare::DeclareVariantIn;
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::frame_encode::encode_frame_with_interest;
use wz_session_core::inbound::{parse_inbound_consuming, InboundFrame};
use wz_session_core::interest_build::{build_interest_exact, build_interest_final, InterestKinds};
use wz_session_core::join_decode::read_join;
use wz_session_core::multicast_dispatch::{
    JOINS_ANSWERED, JOINS_BEGUN, JOIN_AGAIN_MS, JOIN_APART_MS,
};
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::wire_id::EntityId;
use wz_session_core::wireexpr_resolve::id_and_suffix;

use super::group_stack::{member_config, Network, Turns, WorldMember, GROUP, TURN_MS};
#[cfg(feature = "liveliness")]
use super::group_wire::says_behind_a_join;
use super::group_wire::{
    asks_what_stands, beacon, beacon_at, hand_in, hand_in_from, joins_alone, walk_datagram,
};
use super::sim::{each_seed, Sim, OPENING_MS};
use super::{rejoined_after, CatchAll};
use crate::EngineHold;

/// The key of `member`'s token.
fn key_of(member: u8) -> String {
    format!("demo/alive/{member}")
}

/// `count` members that open one after the other, `apart_ms` between two, each beaconing at
/// `join_ms`, let go of four beacons after its last, and holding a token of its own. One whose
/// link of the group is lost joins again 100 ms later.
fn open_members(
    turns: &Turns,
    network: &Arc<Network>,
    count: u8,
    apart_ms: u64,
    join_ms: u64,
) -> Vec<EngineHold<WorldMember>> {
    (1..=count)
        .map(|member| {
            let mut config = member_config(member, GROUP).under(rejoined_after(100));
            config.groups[0].profile.join_interval_ms = join_ms;
            config.groups[0].profile.lease_ms = join_ms * 4;
            let session = turns
                .open(network, member, config)
                .expect("the member joins");
            session
                .declare_entity_on_wire(
                    &key_of(member),
                    WireKey::literal(),
                    None,
                    ListenerAsk::token(()),
                )
                .expect("the engine has liveliness");
            turns.for_ms(apart_ms);
            session
        })
        .collect()
}

/// Declare a token on `key` of `session`.
fn says(session: &WorldMember, key: &str) {
    session
        .declare_entity_on_wire(key, WireKey::literal(), None, ListenerAsk::token(()))
        .expect("the engine has liveliness");
}

/// The keys a liveliness subscriber of `session` with history is told, in order.
fn watch(session: &WorldMember) -> (EntityRow, Arc<Mutex<Vec<String>>>) {
    watch_with(session, true)
}

/// The keys a liveliness subscriber of `session` is told, in order: with those of the tokens that
/// stand as it is declared where `history`.
fn watch_with(session: &WorldMember, history: bool) -> (EntityRow, Arc<Mutex<Vec<String>>>) {
    let heard: Arc<Mutex<Vec<String>>> = Arc::default();
    let into = Arc::clone(&heard);
    let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
        into.lock().unwrap().push(sample.keyexpr.to_owned());
    });
    let id = session
        .declare_entity_on_wire(
            "demo/alive/**",
            WireKey::literal(),
            None,
            ListenerAsk::liveliness_subscriber(history, sink),
        )
        .expect("the engine has liveliness")
        .id;
    (id, heard)
}

/// What a matching listener of `session` on a filter of the subscribers that meet `key` is told.
#[cfg(all(
    feature = "connectivity",
    feature = "filter-listeners",
    feature = "push"
))]
fn watch_matching(session: &WorldMember, key: &str) -> Arc<Mutex<Vec<bool>>> {
    let filter = session
        .declare_write_filter(
            wz_capi_port::FilterPlane::Subscribers,
            key,
            &WireKey::literal(),
            None,
            wz_session_core::locality::Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    let matches: Arc<Mutex<Vec<bool>>> = Arc::default();
    let into = Arc::clone(&matches);
    session
        .declare_filter_matching_listener(
            filter,
            wz_capi_port::MatchingSink::shared(move |matching: bool| {
                into.lock().unwrap().push(matching);
            }),
        )
        .expect("a row is free");
    matches
}

/// Whether each token `session` is told of on `key` was told alive, with those that stand.
fn watch_alive(session: &WorldMember, key: &str) -> Arc<Mutex<Vec<bool>>> {
    watch_alive_with(session, key, true)
}

/// [`watch_alive`], with those that stand where `history`.
fn watch_alive_with(session: &WorldMember, key: &str, history: bool) -> Arc<Mutex<Vec<bool>>> {
    let told: Arc<Mutex<Vec<bool>>> = Arc::default();
    let into = Arc::clone(&told);
    let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
        let alive = sample.kind == LivelinessSampleKind::Put;
        into.lock().unwrap().push(alive);
    });
    session
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            ListenerAsk::liveliness_subscriber(history, sink),
        )
        .expect("the engine has liveliness");
    told
}

/// How many times `member` asked the group for all its members declared.
fn asks_of(network: &Network, member: u8) -> usize {
    asks_like(network, member, asks_what_stands)
}

/// How many times `member` asked the group for any of what its members declared and hold, the ask for
/// their keys aside, which goes ahead of those of one turn in the frame of the first.
fn asks_that_stand_of(network: &Network, member: u8) -> usize {
    asks_like(network, member, |asked| {
        let body = wz_session_core::interest_build::interest_body(&asked.header_c_or_f);
        asked.c() && body.is_some_and(|body| body.su() || body.qu() || body.to())
    })
}

/// How many of the Interests `member` sent the group are `like` so.
fn asks_like(
    network: &Network,
    member: u8,
    like: impl Fn(&wz_session_core::transport_profile::owned::InterestOwned) -> bool,
) -> usize {
    let mut asks = 0;
    for (from, datagram) in &*network.datagrams.lock().unwrap() {
        if *from != member {
            continue;
        }
        walk_datagram(datagram, |message| {
            if let Some(NetworkMessage::Interest(asked)) = message {
                asks += usize::from(like(&asked));
            }
        });
    }
    asks
}

/// The end of a token tells a member that never held it, for having joined after it was declared or
/// lost its declaration, of none come alive, in either form of the engine's calls: of the end alone
/// in a build that tells one of a token not held (`unheld-token-retraction`), and of nothing in any
/// other. The CONTROLs are that nothing was told of it before, and a token declared next, told alive.
/// Turned red by a member that takes what is said of an entity ahead of its end for news
/// (`DirectSink::on_declare`). Run under each seed of `SEEDS`.
#[test]
fn a_tokens_end_is_no_token_come_alive_to_a_member_that_never_held_it() {
    use LivelinessSampleKind::{Delete, Put};
    for lost in [false, true] {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let open = |member| {
                let mut config = member_config(member, GROUP);
                config.groups[0].declarations = GroupDeclarations::Mapped;
                let session = turns.open(&network, member, config);
                session.expect("the member joins")
            };
            let declare = |session: &WorldMember, key: &str| {
                let token = ListenerAsk::token(());
                session
                    .declare_entity_on_wire(key, WireKey::literal(), None, token)
                    .expect("the engine has liveliness")
                    .id
            };
            let told: Arc<Mutex<Vec<(LivelinessSampleKind, String)>>> = Arc::default();
            let join = || {
                let second = open(2);
                turns.for_ms(200);
                let into = Arc::clone(&told);
                let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                    let of = (sample.kind, sample.keyexpr.to_owned());
                    into.lock().unwrap().push(of);
                });
                let ask = ListenerAsk::liveliness_subscriber(false, sink);
                second
                    .declare_entity_on_wire("demo/alive/**", WireKey::literal(), None, ask)
                    .expect("the engine has liveliness");
                turns.for_ms(200);
                second
            };
            let first = open(1);
            let (second, token) = if lost {
                let second = join();
                network.unheard.lock().unwrap().push((1, 2));
                (second, declare(&first, "demo/alive/0"))
            } else {
                let token = declare(&first, "demo/alive/0");
                (join(), token)
            };
            turns.for_ms(200);
            assert_eq!(*told.lock().unwrap(), [], "CONTROL: lost {lost}");
            // A JOIN heard sooner has the session ask for what it lost.
            network.unheard.lock().unwrap().clear();
            first.undeclare_entity(token);
            turns.for_ms(200);
            declare(&first, "demo/alive/new");
            turns.for_ms(200);
            let mut expected = vec![(Put, "demo/alive/new".to_owned())];
            if cfg!(feature = "unheld-token-retraction") {
                expected.insert(0, (Delete, "demo/alive/0".to_owned()));
            }
            assert_eq!(*told.lock().unwrap(), expected, "lost {lost}");
            for member in [second, first] {
                SessionDrive::close(&*member);
            }
        });
    }
}

/// Members that open together, at once or some turns apart, each asking the group for what stands,
/// say the JOIN a member opens with, one for each that opens after it at the most and those close behind,
/// and never one for each ask; at rest the beats alone, however many
/// the members. Each that opens behind others asks once more, for all it met as it opened: an answer to
/// another's ask says nothing of what this one missed (`docs/group-token-knowledge.md`, row 9). The
/// CONTROL is every member's token told to each member. Turned red by a JOIN ahead of every answer (`DirectSink::answer_member`), for every
/// member met at each of its JOINs (`DirectSink::answer_arrival`), or for one that answered it
/// (`JoinDebt::answered_by`). Run under each seed of `SEEDS`.
#[test]
fn members_that_open_together_say_no_join_for_each_ask() {
    /// zenoh-pico's interval between two JOINs.
    const JOIN_MS: u64 = 2_500;
    each_seed(|seed| {
        for (count, apart_ms) in [(3, 0), (8, 0), (8, 20), (16, 0), (16, 20)] {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            // A datagram a full link loses is asked for again, which is not what is counted here.
            network.keeps.store(true, Ordering::SeqCst);
            let members = open_members(&turns, &network, count, apart_ms, JOIN_MS);
            let said = || -> Vec<usize> {
                (1..=count)
                    .map(|member| network.beacons_of(member))
                    .collect()
            };
            turns.for_ms(OPENING_MS);
            let opened = said();
            // The one it opened with and one for each member that opened behind it, those close behind
            // the first, and those behind its last answer where the others opened later.
            let behind = JOINS_BEGUN + if apart_ms == 0 { 0 } else { JOINS_ANSWERED };
            let most = usize::from(count + behind);
            let within = (opened.iter().enumerate()).all(|(nth, joins)| *joins <= most - nth);
            assert!(
                within,
                "{count} members {apart_ms} ms apart, as they open: {opened:?}"
            );
            turns.for_ms(6_000);
            let settled = said();
            turns.for_ms(6_000);
            let rest: Vec<usize> = said()
                .iter()
                .zip(&settled)
                .map(|(now, then)| now - then)
                .collect();
            assert!(
                rest.iter().all(|joins| *joins <= 3),
                "{count} members {apart_ms} ms apart, six seconds at rest: {rest:?}"
            );
            let asks: Vec<usize> = (1..=count)
                .map(|member| asks_of(&network, member))
                .collect();
            let again: usize = asks.iter().map(|asks| asks - 1).sum();
            let most = usize::from(count) - 1;
            assert!(
                (1..=most).contains(&again),
                "{count} members {apart_ms} ms apart: {asks:?}"
            );
            for (at, session) in members.iter().enumerate() {
                let (_row, heard) = watch(session);
                let others = usize::from(count) - 1;
                turns.until("CONTROL: the token of every other member", || {
                    let heard = heard.lock().unwrap();
                    (1..=count)
                        .filter(|member| usize::from(*member) != at + 1)
                        .filter(|member| heard.contains(&key_of(*member)))
                        .count()
                        == others
                });
            }
            for session in &members {
                SessionDrive::close(&**session);
            }
        }
    });
}

/// A session says one JOIN for the first of a node and those close behind it, 200, 600 and 1,400 ms on,
/// none for the next, and none for each ask of a node that answers none, which it asks four times; and
/// members that open together say what they do as they
/// open and none for asking one another again. The groups' own beats lie past what the test reads. The
/// CONTROLs are the asks. Turned red by a JOIN ahead of an ask by the lease (`GroupStep::own_sends`,
/// `MulticastDispatcher::takes_ask`). Run under each seed of `SEEDS`.
#[test]
fn an_ask_made_again_takes_no_join_ahead() {
    const WINDOW_MS: u64 = 1_000;
    const COUNT: u8 = 8;
    each_seed(|seed| {
        for lease_ms in [1_000, 4_000, 10_000] {
            let turns = Turns::new(seed);
            let opens = |network: &Arc<Network>, member| {
                let mut config = member_config(member, GROUP);
                config.groups[0].profile.join_interval_ms = 600_000;
                config.groups[0].profile.lease_ms = lease_ms;
                turns.open(network, member, config).expect("it joins")
            };
            let network = Arc::new(Network::default());
            let session = opens(&network, 1);
            turns.for_ms(3 * WINDOW_MS);
            let mut joins = Vec::new();
            for _ in 0..4 * lease_ms / WINDOW_MS {
                let before = network.beacons_of(1);
                // One that sent something before it was met, which is asked for.
                hand_in(&network, 1, STOCK, &join_at(STOCK, 5));
                turns.for_ms(WINDOW_MS);
                joins.push(network.beacons_of(1) - before);
            }
            let mut expected = vec![0; joins.len()];
            expected[..2].copy_from_slice(&[3, 1]);
            assert_eq!(joins, expected, "a lease of {lease_ms} ms");
            let asks = asks_of(&network, 1);
            assert!(asks >= 4, "CONTROL: {asks} asks, a lease of {lease_ms} ms");
            SessionDrive::close(&*session);

            let network = Arc::new(Network::default());
            network.keeps.store(true, Ordering::SeqCst);
            let members: Vec<_> = (1..=COUNT).map(|nth| opens(&network, nth)).collect();
            let joins = || (1..=COUNT).map(|member| network.beacons_of(member));
            turns.for_ms(OPENING_MS);
            let opened: Vec<usize> = joins().collect();
            let most = (1..=usize::from(COUNT + JOINS_BEGUN)).rev();
            assert!(
                opened.iter().zip(most).all(|(joins, most)| *joins <= most),
                "as they open: {opened:?}, a lease of {lease_ms} ms"
            );
            turns.for_ms(3 * lease_ms);
            let later: Vec<usize> = joins().collect();
            assert_eq!(later, opened, "at rest, a lease of {lease_ms} ms");
            let asks: Vec<usize> = (1..=COUNT)
                .map(|member| asks_of(&network, member))
                .collect();
            assert!(
                asks.iter().any(|asks| *asks > 1),
                "CONTROL: {asks:?}, a lease of {lease_ms} ms"
            );
            for session in &members {
                SessionDrive::close(&**session);
            }
        }
    });
}

/// How the members of [`carried`] come to stand together.
#[cfg(all(feature = "interest-answer", feature = "push"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Comes {
    /// All at one time.
    Together,
    /// One 100 ms after another.
    Apart,
    /// Half of them once the others stood.
    Late,
    /// One heard nothing of the others, nor they of it, for longer than a lease.
    Returned,
}

/// What a scene of [`carried`] is.
#[cfg(all(feature = "interest-answer", feature = "push"))]
#[derive(Clone, Copy, Debug)]
struct Crowd {
    count: u8,
    comes: Comes,
    /// Each member holds a token and a liveliness subscriber beside its subscriber.
    alive: bool,
    /// One datagram of so many is lost, 0 for none.
    loses: u64,
    /// How long the members stand before each puts a value, and after.
    stands_ms: u64,
}

#[cfg(all(feature = "interest-answer", feature = "push"))]
impl Crowd {
    const fn of(count: u8, comes: Comes) -> Self {
        Self {
            count,
            comes,
            alive: true,
            loses: 0,
            stands_ms: 3_000,
        }
    }
}

/// What a group carried in a while.
#[cfg(all(feature = "interest-answer", feature = "push"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Carried {
    datagrams: usize,
    joins: usize,
    /// The asks, each of up to three Interests in one datagram (`docs/group-token-knowledge.md`, rules
    /// 2 and 5), and the Interests that end one.
    asks: usize,
    /// The Interests in them.
    asked: usize,
    /// The asks made once the members stood for a while, all they declare declared.
    asks_late: usize,
    ends: usize,
    /// The declarations, and the ends of answers.
    declares: usize,
    finals: usize,
    values: usize,
    /// How many the members' sockets had no room for.
    dropped: usize,
    /// How many tokens and how many values of the others the members heard nothing of.
    unheard: (usize, usize),
}

/// What the members of `crowd`, a subscriber each, carry from where they come to stand together to
/// [`Crowd::stands_ms`] after each put a value.
#[cfg(all(feature = "interest-answer", feature = "push"))]
fn carried(seed: u64, crowd: Crowd) -> Carried {
    use super::group_stack::Fate;
    use wz_session_core::locality::Locality;
    use wz_session_core::sink::SampleRef;
    const JOIN_MS: u64 = 2_500;
    /// What a socket holds where nothing asks for more (`net.core.rmem_default`).
    const SOCKET_BYTES: usize = 212_992;
    let Crowd { count, comes, .. } = crowd;
    let turns = Turns::new(seed);
    let network = Arc::new(Network::default());
    network.keeps.store(true, Ordering::SeqCst);
    network.socket_bytes.store(SOCKET_BYTES, Ordering::SeqCst);
    if crowd.loses != 0 {
        let mut drawn = seed;
        *network.fate.lock().unwrap() = Some(Box::new(move |_, _| {
            drawn = drawn.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(1);
            if (drawn >> 33).is_multiple_of(crowd.loses) {
                Fate::Lost
            } else {
                Fate::Carried
            }
        }));
    }
    let heard: Arc<Mutex<std::collections::HashSet<(u8, String)>>> = Arc::default();
    let opens = |member: u8| {
        let mut config = member_config(member, GROUP);
        config.groups[0].profile.join_interval_ms = JOIN_MS;
        // A table that grows holds the rows it was made with until its group states more.
        if <crate::PeerGrowth as wz_session_core::table_growth::TableGrowth>::GROWS {
            config.groups[0].profile.max_sessions = Some(usize::from(count));
        }
        let session = turns.open(&network, member, config).expect("it joins");
        let declares = |key: &str, ask| {
            session
                .declare_entity_on_wire(key, WireKey::literal(), None, ask)
                .expect("a session with ids left declares");
        };
        let into = Arc::clone(&heard);
        let values = wz_capi_port::SubscriberSink::shared(move |sample: &SampleRef<'_>| {
            (into.lock().unwrap()).insert((member, sample.keyexpr.to_owned()));
        });
        declares(
            "demo/value/**",
            ListenerAsk::subscriber(Locality::Any, values),
        );
        if crowd.alive {
            let into = Arc::clone(&heard);
            let alive = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                (into.lock().unwrap()).insert((member, sample.keyexpr.to_owned()));
            });
            declares(
                "demo/alive/**",
                ListenerAsk::liveliness_subscriber(true, alive),
            );
            declares(&key_of(member), ListenerAsk::token(()));
        }
        if comes == Comes::Apart {
            turns.for_ms(100);
        }
        session
    };
    let mut members: Vec<_> = Vec::new();
    let first = match comes {
        Comes::Late => count / 2,
        Comes::Returned => count,
        Comes::Together | Comes::Apart => 0,
    };
    if first != 0 {
        members.extend((1..=first).map(opens));
        turns.for_ms(3 * JOIN_MS);
    }
    if comes == Comes::Returned {
        let cut = (2..=count).flat_map(|other| [(1, other), (other, 1)]);
        *network.unheard.lock().unwrap() = cut.collect();
        turns.for_ms(11_000);
        network.unheard.lock().unwrap().clear();
    }
    let since = network.datagrams.lock().unwrap().len();
    network.dropped.store(0, Ordering::SeqCst);
    members.extend((first + 1..=count).map(opens));
    let value_of = |member: u8| format!("demo/value/{member}");
    turns.for_ms(crowd.stands_ms);
    let stood = network.datagrams.lock().unwrap().len();
    for (session, member) in members.iter().zip(1..) {
        session
            .publish_on_wire_all(
                &value_of(member),
                &WireKey::literal(),
                b"said",
                &wz_session_core::publish_options::PublishOptions::put(),
            )
            .expect("a put the group carries");
    }
    turns.for_ms(crowd.stands_ms);
    let mut carried = Carried {
        dropped: network.dropped.load(Ordering::SeqCst),
        ..Carried::default()
    };
    for (nth, (_, datagram)) in (network.datagrams.lock().unwrap().iter().enumerate()).skip(since) {
        carried.datagrams += 1;
        let mut asks = 0;
        walk_datagram(datagram, |message| {
            let of = match message {
                None => &mut carried.joins,
                Some(NetworkMessage::Interest(asked)) if asked.c() || asked.f() => &mut asks,
                Some(NetworkMessage::Interest(_)) => &mut carried.ends,
                Some(NetworkMessage::Declare(declare)) => match &declare.body {
                    DeclareVariantIn::CodecZenohDeclFinal(_) => &mut carried.finals,
                    _ => &mut carried.declares,
                },
                Some(_) => &mut carried.values,
            };
            *of += 1;
        });
        carried.asks += usize::from(asks != 0);
        carried.asked += asks;
        carried.asks_late += usize::from(asks != 0 && nth >= stood);
    }
    let wrong = miscounts(&network.datagrams.lock().unwrap());
    assert!(wrong.is_empty(), "{crowd:?}: {wrong:#?}");
    let heard = heard.lock().unwrap();
    for by in 1..=count {
        for of in (1..=count).filter(|of| *of != by) {
            let hears = |key: String| heard.contains(&(by, key));
            carried.unheard.0 += usize::from(crowd.alive && !hears(key_of(of)));
            carried.unheard.1 += usize::from(!hears(value_of(of)));
        }
    }
    for session in &members {
        SessionDrive::close(&**session);
    }
    carried
}

/// Where a JOIN of `datagrams` states another count than its member said words of by then that change
/// what it declares, the key of an ask of its own none of them (`docs/group-token-knowledge.md`, rule 10):
/// the member, the count stated and the words said, with those since its JOIN before.
#[cfg(all(feature = "interest-answer", feature = "push"))]
fn miscounts(datagrams: &[(u8, Vec<u8>)]) -> Vec<String> {
    let mut wrong = Vec::new();
    let mut of: std::collections::HashMap<u8, (u32, Vec<String>)> =
        std::collections::HashMap::new();
    for (member, datagram) in datagrams {
        // An ask was heard on the key declared last.
        let mut on_it = false;
        let (said, since) = of.entry(*member).or_default();
        if let Some((join, _)) = wz_session_core::join_decode::read_join(datagram) {
            let life = wz_session_core::multicast_join::join_life(&join).expect("its life");
            if life.changes != *said {
                wrong.push(format!(
                    "{member} states {} and said {said}: {since:?}",
                    life.changes
                ));
                *said = life.changes;
            }
            since.clear();
        }
        walk_datagram(datagram, |message| match message {
            Some(NetworkMessage::Declare(declare)) => {
                on_it = false;
                if declare.interest_id.as_option().is_none() {
                    *said = said.wrapping_add(1);
                    since.push(format!("{:.60}", format!("{:?}", declare.body)));
                }
            }
            Some(NetworkMessage::Interest(asked))
                if super::group_wire::asks_by_a_number(&asked) =>
            {
                // Its number, said just ahead of the first on it and taken back just behind the last.
                if !core::mem::replace(&mut on_it, true) {
                    *said = said.wrapping_sub(2);
                }
                since.push("asks".to_owned());
            }
            _ => {}
        });
    }
    wrong
}

/// A group carries no more, as its members come and each puts once, than twice what one carried whose
/// members asked it once each and no more, and no socket of the size a host gives overflows: one
/// ask of a member's is for all it misses, and each answers all that ask meanwhile together.
/// Every token and value is heard; where datagrams are lost, every token still, and the asks for what
/// they bore go with the number of the members, each of which asks for itself, as an answer to another's
/// ask is nothing to it (`docs/group-token-knowledge.md`, row 9), and end with the last of row 10. The
/// CONTROL is the members' own values. Turned red by a word of an answer counted as a change (`WrittenDeclaration::is_change`),
/// as each one lost is asked for again, by the key of an ask counted as one
/// (`MulticastDispatcher::ask_heard`), which hides a token lost, by an answer to each ask
/// (`GroupNotes::keep_asked`), or by an asker that answers ahead of its last ask
/// (`Groups::ask_returned`), which the others read as one that lost its end. Run under each seed of
/// `SEEDS`.
#[cfg(all(feature = "interest-answer", feature = "push"))]
#[test]
fn what_a_group_carries_as_its_members_come_goes_with_their_number() {
    each_seed(|seed| {
        for count in [2, 10, 20] {
            for comes in [Comes::Together, Comes::Apart, Comes::Late, Comes::Returned] {
                for loses in [0, 20] {
                    // What is lost is asked for again by the lease, 10 s of it.
                    let crowd = Crowd {
                        loses,
                        stands_ms: if loses == 0 { 3_000 } else { 8_500 },
                        ..Crowd::of(count, comes)
                    };
                    holds(crowd, &carried(seed, crowd));
                }
            }
        }
    });
}

/// [`what_a_group_carries_as_its_members_come_goes_with_their_number`] of as many members as the
/// largest groups have, and of members that stand together for 17 s with a token each and with none:
/// what they carry ends once they know each other. A crowd is no larger than each member's table holds,
/// which turns away the members past the rows its build made (`crate::arena::GROUP_MEMBERS`).
#[cfg(all(feature = "interest-answer", feature = "push"))]
#[test]
fn what_a_crowd_carries_ends_once_its_members_know_each_other() {
    use wz_session_core::table_growth::TableGrowth;
    const SEED: u64 = 0x5eed_0001;
    let held = |count: u8| {
        <crate::PeerGrowth as TableGrowth>::GROWS
            || usize::from(count) <= crate::arena::GROUP_MEMBERS + 1
    };
    assert!(held(33), "CONTROL: the smaller of the two crowds is made");
    for (count, comes) in [
        (33, Comes::Together),
        (33, Comes::Apart),
        (33, Comes::Late),
        (64, Comes::Apart),
    ]
    .into_iter()
    .filter(|(count, _)| held(*count))
    {
        let crowd = Crowd::of(count, comes);
        holds(crowd, &carried(SEED, crowd));
    }
    for count in [10, 20, 33, 64].into_iter().filter(|count| held(*count)) {
        // Of sixty-four that open at one time each socket drops most of what they say first.
        for alive in [false, true].into_iter().skip(usize::from(count == 64)) {
            let crowd = Crowd {
                alive,
                stands_ms: 8_500,
                ..Crowd::of(count, Comes::Together)
            };
            holds(crowd, &carried(SEED, crowd));
        }
    }
}

/// Assert that `carried` is no more than the members of `crowd` are to carry.
#[cfg(all(feature = "interest-answer", feature = "push"))]
fn holds(crowd: Crowd, carried: &Carried) {
    let members = usize::from(crowd.count);
    let lossless = crowd.loses == 0;
    // Twice what members of one subscriber each carried in 17 s before any asked again. Where datagrams
    // are lost, the JOINs, what each says of itself (its subscriber, its token and its value), the asks,
    // and for each Interest of those, as one datagram carries several, an answer of every other member.
    let answers = carried.asked * (members - 1);
    let most = match (crowd.count, lossless) {
        (_, false) => carried.joins + 3 * members + carried.asks + answers,
        (0..=2, _) => 60,
        (3..=10, _) => 360,
        (11..=20, _) => 1_120,
        (21..=33, _) => 2_706,
        _ => usize::MAX,
    };
    assert!(carried.datagrams <= most, "{crowd:?}: {carried:?}");
    // One that loses the answers asks on by the lease, whichever the number of the members: beside those
    // of its two subscribers the four of row 10, each of the two times a loss may show.
    // What a full socket drops is lost as what the network loses is.
    let whole = lossless && carried.dropped == 0;
    let asks = if whole { 3 * members } else { 10 * members };
    assert!(carried.asks <= asks, "{crowd:?}: {carried:?}");
    // Nothing is declared once they stand, so no ask may be of a new hole: what is left is the last of
    // row 10, nine eighths of a lease past the first, and none where nothing was lost.
    let late = if whole { 0 } else { members };
    assert!(carried.asks_late <= late, "{crowd:?}: {carried:?}");
    // A value lost is told by nothing.
    let unheard = if lossless { carried.unheard.1 } else { 0 };
    let unheard = (carried.unheard.0, unheard);
    assert_eq!(unheard, (0, 0), "{crowd:?}: {carried:?}");
    // A JOIN for each member that opens after it is more than the socket holds of more members.
    if members <= 20 {
        assert_eq!(carried.dropped, 0, "{crowd:?}: {carried:?}");
    }
    assert_eq!(carried.values, members, "CONTROL: {crowd:?}: {carried:?}");
}

/// What a session asks its group for in one frame, as it does for the keys, the tokens and the rest as it
/// joins, a member answers in one datagram, which ends each of those Interests. The CONTROL is a frame that
/// asks for more than one thing. Turned red by an Interest answered as it is read
/// (`DirectSink::answer_member`), ahead of the others of its frame. Run under each seed of `SEEDS`.
#[cfg(feature = "interest-answer")]
#[test]
fn what_one_frame_asks_is_answered_in_one_datagram() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        network.keeps.store(true, Ordering::SeqCst);
        let members = open_members(&turns, &network, 1, 0, 600_000);
        turns.for_ms(1_000);
        let since = network.datagrams.lock().unwrap().len();
        let asker = turns
            .open(&network, 2, member_config(2, GROUP))
            .expect("it joins");
        let _heard = watch(&asker);
        turns.for_ms(1_000);
        let (mut asks, mut ends) = (Vec::new(), Vec::new());
        for (from, datagram) in &network.datagrams.lock().unwrap()[since..] {
            let mut ids = Vec::new();
            walk_datagram(datagram, |message| match message {
                Some(NetworkMessage::Interest(asked)) if *from == 2 && asked.c() => {
                    ids.push(asked.interest_id);
                }
                Some(NetworkMessage::Declare(declare))
                    if *from == 1
                        && matches!(&declare.body, DeclareVariantIn::CodecZenohDeclFinal(_)) =>
                {
                    ids.extend(declare.interest_id.as_option().copied());
                }
                _ => {}
            });
            let all = if *from == 2 { &mut asks } else { &mut ends };
            all.extend(Some(ids).filter(|ids| !ids.is_empty()));
        }
        assert!(
            asks.iter().any(|ids| ids.len() > 1),
            "CONTROL: {asks:?}, seed {seed:#x}"
        );
        for asked in &asks {
            let of = |ids: &&Vec<u64>| ids.iter().any(|id| asked.contains(id));
            let answers: Vec<_> = ends.iter().filter(of).collect();
            assert!(
                matches!(answers[..], [one] if asked.iter().all(|id| one.contains(id))),
                "{asked:?} by {answers:?}, seed {seed:#x}"
            );
        }
        for session in members.iter().chain([&asker]) {
            SessionDrive::close(&**session);
        }
    });
}

/// Nodes that ask a group on and on, whatever the others ask, as a zenoh-pico peer does, are each
/// answered by its end, and a member says what stands to those that ask at one time in two datagrams,
/// to the first and to all the others. The CONTROL is each node's ends. Turned red by an answer that
/// waits for no other ask (`GroupNotes::answers_apart_ms`). Run under each seed of `SEEDS`.
#[cfg(feature = "interest-answer")]
#[test]
fn nodes_that_ask_on_and_on_are_answered_together() {
    const MEMBERS: u8 = 6;
    const NODES: [u8; 4] = [0x71, 0x72, 0x73, 0x74];
    const ROUNDS: u64 = 25;
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        network.keeps.store(true, Ordering::SeqCst);
        let members = open_members(&turns, &network, MEMBERS, 0, 600_000);
        turns.for_ms(1_000);
        for member in 1..=MEMBERS {
            for node in NODES {
                hand_in(&network, member, node, &beacon(node));
            }
        }
        turns.for_ms(1_000);
        let since = network.datagrams.lock().unwrap().len();
        for round in 0..ROUNDS {
            for node in NODES {
                let asked = build_interest_exact(
                    u64::from(node),
                    InterestKinds::SUBSCRIBERS | InterestKinds::QUERYABLES,
                    true,
                    false,
                    None,
                )
                .expect("an Interest");
                let frame = encode_frame_with_interest(round, asked, true);
                for member in 1..=MEMBERS {
                    hand_in(&network, member, node, &frame);
                }
            }
            turns.for_ms(100);
        }
        let mut ends = 0;
        let mut answers = 0;
        for (_, datagram) in &network.datagrams.lock().unwrap()[since..] {
            let before = ends;
            walk_datagram(datagram, |message| {
                if let Some(NetworkMessage::Declare(declare)) = message {
                    let of_node = (declare.interest_id.as_option())
                        .is_some_and(|id| NODES.iter().any(|node| u64::from(*node) == *id));
                    let is_end = matches!(&declare.body, DeclareVariantIn::CodecZenohDeclFinal(_));
                    ends += usize::from(of_node && is_end);
                }
            });
            answers += usize::from(ends != before);
        }
        let rounds = ROUNDS as usize * usize::from(MEMBERS);
        assert_eq!(ends, rounds * NODES.len(), "CONTROL: each is answered");
        assert!(
            answers <= 2 * rounds,
            "{answers} answers to {rounds} rounds"
        );
        for session in &members {
            SessionDrive::close(&**session);
        }
    });
}

/// The first get of a node that joins a group its members stand in ends in one turn in a group of two,
/// and in one of twenty once the members' last answer, to what the node asked as it joined, is as long
/// ago as they keep two apart. Turned red by a get that waits as an ask for what is owed does
/// (`NextAsk::apart_ms`), or by answers that lie further apart (`GroupNotes::answers_apart_ms`). Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "queryable",
    feature = "liveliness-get",
    feature = "interest-answer"
))]
#[test]
fn a_late_nodes_first_get_is_answered_soon_in_a_group_of_many() {
    /// How long the members of the largest group keep two answers apart, and a look and the way there
    /// and back.
    const MOST_MS: u64 = 16 + 3 * TURN_MS;
    each_seed(|seed| {
        let took = [1, 9, 19].map(|count| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            network.keeps.store(true, Ordering::SeqCst);
            let members = open_members(&turns, &network, count, 0, 2_500);
            turns.for_ms(3_000);
            let node = turns
                .open(&network, count + 1, member_config(count + 1, GROUP))
                .expect("the node joins");
            // It meets them all in the millisecond it joins in.
            turns.turn_of(128, 0);
            let heard = get(&node, "demo/alive/**", wz_capi_port::GetOf::tokens(3_000));
            let mut took = 0;
            while !heard.lock().unwrap().1 && took < 1_000 {
                turns.turn();
                took += 1;
            }
            assert_eq!(
                heard.lock().unwrap().0.len(),
                usize::from(count),
                "every token"
            );
            for session in members.iter().chain([&node]) {
                SessionDrive::close(&**session);
            }
            took
        });
        assert_eq!(took[0], 1, "in a group of two");
        let most = MOST_MS.div_ceil(TURN_MS);
        assert!(took.iter().all(|turns| *turns <= most), "turns {took:?}");
    });
}

/// What a get heard: the kind and the payload of each reply, and whether it ended.
#[cfg(all(feature = "query", feature = "queryable"))]
pub(super) type Heard = Arc<Mutex<(Vec<(wz_session_core::reply_sink::ReplyKind, Vec<u8>)>, bool)>>;

/// Issue the get of `of` on `key` from `session`.
#[cfg(all(feature = "query", feature = "queryable"))]
pub(super) fn get(session: &WorldMember, key: &str, of: wz_capi_port::GetOf<'_>) -> Heard {
    /// Owned by the get's callback: the get is over once it is dropped.
    struct Ends(Heard);
    impl Drop for Ends {
        fn drop(&mut self) {
            self.0.lock().unwrap().1 = true;
        }
    }
    let heard = Heard::default();
    let ends = Ends(Arc::clone(&heard));
    let reply = wz_capi_port::ReplyCallback::shared(
        move |heard: &wz_session_core::reply_sink::ReplyRef<'_>| {
            (ends.0.lock().unwrap().0).push((heard.kind, heard.payload.to_vec()));
        },
    );
    let wire = WireKey::literal();
    let order = wz_capi_port::GetOrder::plain(key, &wire, of);
    (session.issue_get(&order, None, reply)).expect("a get the group carries");
    heard
}

/// Nodes that join a group together, three at one time or a millisecond or two apart, and eight at one
/// time, each ask it a get and a liveliness get in the millisecond they join in, and each is
/// answered: the member that serves both says its JOIN to each as it meets it, however lately it
/// answered another. Turned red by an answer that waits for any time past the last
/// (`multicast_dispatch::JoinDebt::owe`). Run under each seed of `SEEDS`.
#[cfg(all(feature = "queryable", feature = "liveliness-get"))]
#[test]
fn nodes_that_join_together_each_have_their_first_gets_answered() {
    /// Enough for a build of one thread, which reads one datagram a step, to read what the nodes
    /// that join at one time say to each other.
    const STEPS: usize = 128;
    const SERVED: &str = "demo/served";
    each_seed(|seed| {
        for (count, apart_ms) in [(3, 0), (3, 1), (3, 2), (8, 0)] {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            // A Final a full link loses ends no get but by its timeout.
            network.keeps.store(true, Ordering::SeqCst);
            let members = open_members(&turns, &network, 1, 0, 2_500);
            let answer =
                |query: &wz_session_core::query_sink::QueryRef<'_>,
                 out: &mut dyn wz_session_core::query_sink::ReplyOut| {
                    let parts =
                        wz_session_core::query_sink::AnswerParts::keyed(query.keyexpr, b"served");
                    out.send(parts).expect("a reply on the query's own key");
                };
            members[0]
                .declare_entity_on_wire(
                    SERVED,
                    WireKey::literal(),
                    None,
                    ListenerAsk::queryable(
                        wz_session_core::locality::Locality::Remote,
                        false,
                        false,
                        super::answering(&members[0], answer),
                    ),
                )
                .expect("the engine has queryables");
            turns.for_ms(1_000);

            let mut opts = wz_session_core::query_options::QueryOptions::get();
            opts.allowed_destination = wz_session_core::locality::Locality::Remote;
            opts.timeout_ms = 3_000;
            let asks = |node: &WorldMember| {
                [
                    get(node, SERVED, wz_capi_port::GetOf::Query(opts.ask())),
                    get(node, &key_of(1), wz_capi_port::GetOf::tokens(3_000)),
                ]
            };
            let mut nodes = Vec::new();
            let mut asked = Vec::new();
            for nth in 0..count {
                let node = turns
                    .open(&network, 2 + nth, member_config(2 + nth, GROUP))
                    .expect("the node joins");
                nodes.push(node);
                if apart_ms != 0 || nth + 1 == count {
                    turns.turn_of(STEPS, 0);
                    asked.extend(nodes[asked.len()..].iter().map(|node| asks(node)));
                    turns.turn_of(1, apart_ms);
                }
            }
            turns.until("each get to end", || {
                asked.iter().flatten().all(|heard| heard.lock().unwrap().1)
            });
            for (nth, heard) in asked.iter().enumerate() {
                let expected = [("the get", &b"served"[..]), ("the tokens' get", b"")];
                for (heard, (what, payload)) in heard.iter().zip(expected) {
                    assert_eq!(
                        heard.lock().unwrap().0,
                        [(
                            wz_session_core::reply_sink::ReplyKind::Put,
                            payload.to_vec()
                        )],
                        "{what} of node {nth} of {count}, {apart_ms} ms apart"
                    );
                }
            }
            for session in nodes.iter().chain(&members) {
                SessionDrive::close(&**session);
            }
        }
    });
}

/// A get a reply of which a group lost is told that its answer was cut short, after the reply that
/// came and before its end, which came from the member too; the next get, all of whose answer came,
/// is told nothing. Turned red by a member's jump that no get is told of
/// (`DirectSink::answers_missed`). Run under each seed of `SEEDS`.
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn a_reply_a_group_lost_is_told_to_its_get() {
    use wz_session_core::query_sink::{AnswerParts, QueryRef, ReplyOut};
    use wz_session_core::reply_sink::ReplyKind;
    /// What the member answers on: the reply on the first is lost once.
    const KEYS: [&str; 2] = ["demo/served/a", "demo/served/b"];
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let members = open_members(&turns, &network, 2, 0, 2_500);
        let lossy = Arc::clone(&network);
        let loses = std::sync::atomic::AtomicBool::new(true);
        let answer = move |query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
            assert_eq!(query.keyexpr, "demo/served/*");
            for key in KEYS {
                if key == KEYS[0] && loses.swap(false, Ordering::SeqCst) {
                    lossy.unheard.lock().unwrap().push((2, 1));
                }
                (out.send(AnswerParts::keyed(key, key.as_bytes())))
                    .expect("a reply on a key of the query");
                lossy.unheard.lock().unwrap().clear();
            }
        };
        members[1]
            .declare_entity_on_wire(
                "demo/served/*",
                WireKey::literal(),
                None,
                ListenerAsk::queryable(
                    wz_session_core::locality::Locality::Remote,
                    false,
                    false,
                    super::answering(&members[1], answer),
                ),
            )
            .expect("the engine has queryables");
        turns.for_ms(1_000);
        let heard = || {
            let mut opts = wz_session_core::query_options::QueryOptions::get();
            opts.allowed_destination = wz_session_core::locality::Locality::Remote;
            opts.timeout_ms = 3_000;
            let asked = wz_capi_port::GetOf::Query(opts.ask());
            let heard = get(&members[0], "demo/served/*", asked);
            turns.until("the get to end", || heard.lock().unwrap().1);
            let replies = core::mem::take(&mut heard.lock().unwrap().0);
            replies
        };
        let put = |key: &str| (ReplyKind::Put, key.as_bytes().to_vec());
        let cut = (ReplyKind::Err, b"the answer was cut short".to_vec());
        assert_eq!(heard(), [put(KEYS[1]), cut]);
        assert_eq!(heard(), KEYS.map(put), "CONTROL: none lost");
        for session in &members {
            SessionDrive::close(&**session);
        }
    });
}

/// A get is told of the losses of the members that owe it their answer alone: a message lost of the
/// member whose Final came, or of one that joined after the get was asked, cuts nothing of it while
/// another member still owes its own, and so does the first of these gone and come back; one lost of
/// that other member does. Turned red by a group's loss told
/// to every get the group owes (`SessionTables::miss_replies` reading no row), by a Final that leaves
/// its member owing (`SessionTables::end_member`), or by a member taken as asked before it came
/// (`SessionTables::owe_members`). Run under each seed of `SEEDS`.
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn a_get_is_told_of_the_losses_of_the_members_that_owe_it_alone() {
    use wz_session_core::query_sink::{AnswerParts, ReplyFrom};
    use wz_session_core::reply_sink::ReplyKind;
    const KEY: &str = "demo/served";
    /// The member that answers at once, the one that keeps its query, and the one that joins late.
    const ANSWERS: u8 = 2;
    const KEEPS: u8 = 3;
    const JOINS: u8 = 4;
    each_seed(|seed| {
        for (loses, returns, told) in [
            (ANSWERS, false, false),
            (ANSWERS, true, false),
            (JOINS, false, false),
            (KEEPS, false, true),
        ] {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let mut members = open_members(&turns, &network, 3, 0, 2_500);
            let kept: Arc<Mutex<Option<wz_capi_port::QueryRow>>> = Arc::default();
            for member in [ANSWERS, KEEPS] {
                let session = &members[usize::from(member) - 1];
                let (handle, slot) = (EngineHold::downgrade(session), Arc::clone(&kept));
                let answer = wz_capi_port::QueryableSink::shared(move |_query, row, _queryable| {
                    let session = handle.upgrade().expect("the session asked");
                    if member == KEEPS {
                        *slot.lock().unwrap() = session.keep_query(row).expect("room to keep it");
                        return;
                    }
                    let answer = AnswerParts::keyed(KEY, b"at once");
                    let parts = (&answer).into();
                    (session.reply_query(row, KEY, &parts, ReplyFrom::default()))
                        .expect("a reply on the query's own key");
                });
                session
                    .declare_entity_on_wire(
                        KEY,
                        WireKey::literal(),
                        None,
                        ListenerAsk::queryable(
                            wz_session_core::locality::Locality::Remote,
                            false,
                            false,
                            answer,
                        ),
                    )
                    .expect("the engine has queryables");
            }
            turns.for_ms(1_000);
            let mut opts = wz_session_core::query_options::QueryOptions::get();
            opts.allowed_destination = wz_session_core::locality::Locality::Remote;
            opts.consolidation = Some(wz_session_core::query_mode::ConsolidationMode::None);
            opts.timeout_ms = 60_000;
            let heard = get(&members[0], KEY, wz_capi_port::GetOf::Query(opts.ask()));
            turns.until("the query kept", || kept.lock().unwrap().is_some());
            let late = turns
                .open(&network, JOINS, member_config(JOINS, GROUP))
                .expect("the node joins");
            members.push(late);
            turns.for_ms(1_000);
            if returns {
                let nth = usize::from(ANSWERS) - 1;
                SessionDrive::close(&*members[nth]);
                turns.for_ms(100);
                members[nth] = turns
                    .open(&network, ANSWERS, member_config(ANSWERS, GROUP))
                    .expect("the node joins again");
                turns.for_ms(1_000);
            }
            let loser = &members[usize::from(loses) - 1];
            network.unheard.lock().unwrap().push((loses, 1));
            says(loser, "demo/alive/lost");
            turns.for_ms(5);
            network.unheard.lock().unwrap().clear();
            says(loser, "demo/alive/heard");
            turns.for_ms(100);
            assert!(!heard.lock().unwrap().1, "CONTROL: a member owes it");
            let keeps = &members[usize::from(KEEPS) - 1];
            let row = kept.lock().unwrap().take().expect("the query kept");
            let answer = AnswerParts::keyed(KEY, b"late");
            let parts = (&answer).into();
            (keeps.reply_query(row, KEY, &parts, ReplyFrom::default()))
                .expect("a reply on the query's own key");
            keeps.release_query(row);
            turns.until("the get to end", || heard.lock().unwrap().1);
            let mut expected = vec![
                (ReplyKind::Put, b"at once".to_vec()),
                (ReplyKind::Put, b"late".to_vec()),
            ];
            if told {
                expected.push((ReplyKind::Err, b"the answer was cut short".to_vec()));
            }
            assert_eq!(
                heard.lock().unwrap().0,
                expected,
                "of {loses}, returns {returns}"
            );
            for session in &members {
                SessionDrive::close(&**session);
            }
        }
    });
}

/// The address of the member that plays a node of either upstream.
const STOCK: u8 = 99;

/// A node that takes what the group sends as its upstream does: nothing of a node before a JOIN of
/// it, and of its reliable frames each whose number is past the last it took. zenoh-pico reads the
/// next number from every JOIN (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
/// `_z_conduit_sn_list_copy(&entry->_sn_rx_sns, &msg->_next_sn);`), zenoh from the one it met the
/// node by (`io/zenoh-transport/src/multicast/rx.rs` @ `self.handle_join_from_peer(join, peer)?`).
struct Stock {
    /// Whether every JOIN states the next number, as zenoh-pico reads it.
    reseeds: bool,
    /// The next number of each node it knows.
    known: BTreeMap<u8, u64>,
    /// Up to where of the group's datagrams it read.
    at: usize,
    /// Each token it was told in answer to the Interest named, with the node that told it.
    tokens: Vec<(u64, u8)>,
    /// Each answer it was told the end of, as [`Self::tokens`].
    ends: Vec<(u64, u8)>,
    /// How many values and how many queries it was sent.
    puts: usize,
    queries: usize,
}

impl Stock {
    /// One that opens its transport now, and heard nothing the group carried before.
    fn opens(network: &Network, reseeds: bool) -> Self {
        Self {
            reseeds,
            known: BTreeMap::new(),
            at: network.datagrams.lock().unwrap().len(),
            tokens: Vec::new(),
            ends: Vec::new(),
            puts: 0,
            queries: 0,
        }
    }

    /// Take what the group sent since.
    fn reads(&mut self, network: &Network) {
        let datagrams = network.datagrams.lock().unwrap();
        for (from, datagram) in &datagrams[self.at..] {
            let mut datagram = datagram.as_slice();
            if let Some((join, len)) = read_join(datagram) {
                if self.reseeds || !self.known.contains_key(from) {
                    self.known.insert(*from, join.body.next_sn_reliable);
                }
                datagram = &datagram[len..];
            }
            let Some(next) = self.known.get_mut(from) else {
                continue;
            };
            let Ok((
                InboundFrame::Frame {
                    reliable: true, sn, ..
                },
                _,
            )) = parse_inbound_consuming(datagram)
            else {
                continue;
            };
            if sn < *next {
                continue;
            }
            *next = sn + 1;
            let (tokens, ends) = (&mut self.tokens, &mut self.ends);
            let (puts, queries) = (&mut self.puts, &mut self.queries);
            walk_datagram(datagram, |message| {
                let declare = match message {
                    Some(NetworkMessage::Declare(declare)) => declare,
                    Some(NetworkMessage::Push(_)) => {
                        *puts += 1;
                        return;
                    }
                    Some(NetworkMessage::Request(_)) => {
                        *queries += 1;
                        return;
                    }
                    _ => return,
                };
                let Some(asked) = declare.interest_id.as_option().copied() else {
                    return;
                };
                match &declare.body {
                    DeclareVariantIn::CodecZenohDeclToken(_) => tokens.push((asked, *from)),
                    DeclareVariantIn::CodecZenohDeclFinal(_) => ends.push((asked, *from)),
                    _ => {}
                }
            });
        }
        self.at = datagrams.len();
    }
}

/// A node that takes the group by either upstream's rules, and asks it for the tokens right behind
/// its first JOIN, is answered whole by each of eight members, each behind one JOIN, said again three
/// times within 1,400 ms; it asks again and is answered with no JOIN more; and once it opened its
/// transport anew at its address, having forgotten every member, it is answered whole behind one JOIN
/// of each, said again so. Turned red by an answer
/// ahead of the JOIN of its meeting, by a JOIN for each ask (`DirectSink::answer_member`), or by an
/// opening anew taken for a beat (`MulticastDispatcher::meet_join_seated`). Run under each seed of
/// `SEEDS`.
#[test]
fn a_node_of_either_upstream_is_answered_whole_behind_one_join_of_each_member() {
    const COUNT: u8 = 8;
    each_seed(|seed| {
        for reseeds in [true, false] {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            network.keeps.store(true, Ordering::SeqCst);
            // No beat of a member falls inside what the test reads.
            let members = open_members(&turns, &network, COUNT, 0, 60_000);
            turns.for_ms(OPENING_MS);
            let joins = || -> Vec<usize> {
                (1..=COUNT)
                    .map(|member| network.beacons_of(member))
                    .collect()
            };
            let to_all = |datagram: &[u8]| {
                for member in 1..=COUNT {
                    hand_in(&network, member, STOCK, datagram);
                }
            };
            let mut stock = Stock::opens(&network, reseeds);
            // Each ask: its id, the number of its frame, and whether the node opened before it.
            for (id, number, opens) in [(1, 0, true), (2, 1, false), (3, 0, true)] {
                let before = joins();
                if opens {
                    stock = Stock::opens(&network, reseeds);
                    to_all(&beacon(STOCK));
                }
                let asked = build_interest_exact(
                    id,
                    InterestKinds::TOKENS,
                    true,
                    false,
                    Some((0, Some("demo/alive/**"))),
                )
                .expect("an Interest");
                to_all(&encode_frame_with_interest(number, asked, true));
                turns.for_ms(150);
                stock.reads(&network);
                let mut told = (stock.tokens.clone(), stock.ends.clone());
                told.0.retain(|(asked, _)| *asked == id);
                told.1.retain(|(asked, _)| *asked == id);
                told.0.sort_unstable();
                told.1.sort_unstable();
                let each: Vec<(u64, u8)> = (1..=COUNT).map(|member| (id, member)).collect();
                assert_eq!(told, (each.clone(), each), "ask {id}, reseeds {reseeds}");
                let said = || -> Vec<usize> {
                    let now = joins();
                    now.iter()
                        .zip(&before)
                        .map(|(now, then)| now - then)
                        .collect()
                };
                let once = usize::from(opens);
                assert_eq!(
                    said(),
                    [once; COUNT as usize],
                    "ask {id}, reseeds {reseeds}"
                );
                turns.for_ms(OPENING_MS);
                let again = once * usize::from(1 + JOINS_ANSWERED);
                assert_eq!(
                    said(),
                    [again; COUNT as usize],
                    "ask {id}, reseeds {reseeds}"
                );
            }
            for session in &members {
                SessionDrive::close(&**session);
            }
        }
    });
}

/// Members that open their transports anew at their addresses again and again are answered by JOINs that
/// come to stand one interval apart, not by one each, where nothing is said to them meanwhile but what
/// the session asks of them itself, which takes one ahead. Those are the JOINs that leave alone: one in
/// the datagram of what is said costs the group none of its own. Beside a
/// program that puts all the while each put takes one ahead, and where each asks the group right behind
/// its JOIN each ask is answered at once behind one, and whole: the three ask under one id for different
/// keys. Nor are there more than were met by then. A
/// member that says its JOIN again without opening anew is answered by none, and one that opens once
/// the storm is over is answered as the first was. So it is of nodes that have another id each time.
/// The CONTROL is one that opens alone, long after the last JOIN, met with one at once. Turned red by a debt
/// whose interval does not widen (`multicast_dispatch::JoinDebt::widen`) or never narrows again
/// (`JoinDebt::rest`), by a node of another id at a known address held for one never met
/// (`MulticastDispatcher::meet_join_seated`), by one for each put (`GroupTx::join_met`), by an
/// answer ahead of the JOIN, or by an ask that takes the place of another member's of its id
/// (`TableViewMut::owe_member_interest`). Run under each seed of `SEEDS`.
#[test]
fn members_that_open_anew_again_and_again_are_met_with_one_join_an_interval() {
    const STOCKS: [(u8, &str); 3] = [
        (STOCK, "demo/alive/**"),
        (STOCK + 1, "demo/alive/1"),
        (STOCK + 2, "demo/**"),
    ];
    each_seed(|seed| {
        for (reseeds, puts, renamed, asks, lasts_ms) in [
            (true, false, false, false, 12_000),
            (true, false, true, false, 2_000),
            (true, true, false, false, 2_000),
            (true, false, false, true, 2_000),
            (false, false, false, true, 2_000),
            (true, true, false, true, 2_000),
            (true, false, true, true, 2_000),
        ] {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            network.keeps.store(true, Ordering::SeqCst);
            let members = open_members(&turns, &network, 1, 0, 60_000);
            turns.for_ms(OPENING_MS);
            let joins = || joins_alone(&network, 1, 0);
            // The number whose id the next node opens under, another at each opening.
            let named = Cell::new(0);
            let opens = |stock: u8, key: &str, asks: bool| {
                let id = if renamed {
                    named.set((named.get() + 1) % 100);
                    100 + named.get()
                } else {
                    stock
                };
                hand_in(&network, 1, stock, &beacon(id));
                if !asks {
                    // What it says itself tells its next JOIN from one said again.
                    let ends = encode_frame_with_interest(0, build_interest_final(1), true);
                    hand_in(&network, 1, stock, &ends);
                    return;
                }
                let asked = build_interest_exact(
                    1,
                    InterestKinds::TOKENS,
                    true,
                    false,
                    Some((0, Some(key))),
                )
                .expect("an Interest");
                hand_in(
                    &network,
                    1,
                    stock,
                    &encode_frame_with_interest(0, asked, true),
                );
            };

            let before = joins();
            opens(STOCK, "demo/alive/**", true);
            turns.for_ms(TURN_MS);
            assert_eq!(joins() - before, 1, "CONTROL: one that opens alone");

            // When each JOIN left, by the turns the test took.
            let mut left_ms = Vec::new();
            let begins = network.datagrams.lock().unwrap().len();
            let mut read = Vec::new();
            for now_ms in (0..lasts_ms).step_by(TURN_MS as usize) {
                read = STOCKS.map(|_| Stock::opens(&network, reseeds)).into();
                for (stock, key) in STOCKS {
                    opens(stock, key, asks);
                }
                let before = joins();
                #[cfg(feature = "push")]
                if puts {
                    members[0]
                        .publish_on_wire_all(
                            "demo/said",
                            &WireKey::literal(),
                            b"said",
                            &wz_session_core::publish_options::PublishOptions::put(),
                        )
                        .expect("a put the group carries");
                }
                #[cfg(not(feature = "push"))]
                let _ = puts;
                turns.for_ms(TURN_MS);
                left_ms.extend((before..joins()).map(|_| now_ms));
            }
            if !puts && !asks {
                let apart: Vec<u64> = left_ms.windows(2).map(|two| two[1] - two[0]).collect();
                // The interval doubles from the shortest to the widest.
                let widens = (JOIN_APART_MS / JOIN_AGAIN_MS).ilog2() as usize + 2;
                // What the session said right behind each JOIN: its own asks of those it met.
                let mut behind: Vec<Vec<NetworkMessage>> = Vec::new();
                for (from, datagram) in &network.datagrams.lock().unwrap()[begins..] {
                    if *from == 1 {
                        if read_join(datagram).is_some_and(|(_, len)| len == datagram.len()) {
                            behind.push(Vec::new());
                        }
                        walk_datagram(datagram, |said| {
                            if let Some((said, behind)) = said.zip(behind.last_mut()) {
                                behind.push(said);
                            }
                        });
                    }
                }
                assert_eq!(behind.len(), left_ms.len(), "CONTROL: each JOIN");
                for (nth, apart) in apart.iter().enumerate().skip(widens) {
                    // Ahead of an ask its key.
                    let declares =
                        |said: &&NetworkMessage| matches!(said, NetworkMessage::Declare(_));
                    let asks = behind[nth + 1].iter().find(|said| !declares(said));
                    assert!(
                        *apart >= JOIN_APART_MS
                            || matches!(asks, Some(NetworkMessage::Interest(_))),
                        "JOINs at {left_ms:?}, {apart} ms ahead of {asks:?}"
                    );
                }
            } else {
                // One for each put, and no more in one turn than there were asks in it. In the first
                // each node never met before has its own.
                let most = if asks { STOCKS.len() } else { 1 };
                let past = left_ms.partition_point(|at_ms| *at_ms == 0);
                assert!(
                    past <= STOCKS.len()
                        && left_ms[past..]
                            .windows(most + 1)
                            .all(|joins| joins[0] < joins[most]),
                    "JOINs at {left_ms:?}"
                );
            }
            assert!(
                left_ms.len() as u64 >= lasts_ms / (JOIN_APART_MS + 2 * TURN_MS),
                "CONTROL: each interval has its JOIN, at {left_ms:?}"
            );
            turns.for_ms(OPENING_MS);
            for stock in read.iter_mut().filter(|_| asks) {
                stock.reads(&network);
                // Of every ask, as each names the one id: whole answers behind the last JOIN, and
                // behind one before it where that left as the node opened.
                for told in [&stock.tokens, &stock.ends] {
                    let told: Vec<_> = told.iter().filter(|(id, _)| *id == 1).collect();
                    let whole = !told.is_empty() && told.len() % STOCKS.len() == 0;
                    assert!(whole && told.iter().all(|said| said.1 == 1), "{told:?}");
                }
            }

            let before = joins();
            for _ in 0..200 {
                // One of another id each time has no JOIN to say again under the id it had.
                for (stock, _) in STOCKS.iter().filter(|_| !renamed) {
                    hand_in(&network, 1, *stock, &beacon_at(*stock, 1));
                }
                turns.for_ms(TURN_MS);
            }
            assert_eq!(joins(), before, "a JOIN said again");
            opens(STOCK, "demo/alive/**", true);
            turns.for_ms(TURN_MS);
            assert_eq!(joins() - before, 1, "one that opens past the storm");
            SessionDrive::close(&*members[0]);
        }
    });
}

/// A member whose process was stopped past its lease, and that lets go of the others as it runs
/// again, is told their tokens again within a few turns: the JOIN it says as it wakes holds back
/// neither its answer to the ones it meets again nor what it asks them. The CONTROL is
/// the token told alive, then gone. Turned red by an arrival answered with nothing
/// (`DirectSink::answer_arrival`). Run under each seed of `SEEDS`.
#[test]
fn a_member_stopped_past_its_lease_is_told_the_tokens_again_as_it_wakes() {
    const JOIN_MS: u64 = 1_000;
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let members = open_members(&turns, &network, 2, 50, JOIN_MS);
        let told = watch_alive(&members[1], &key_of(1));
        turns.until("CONTROL: the token of the first", || {
            *told.lock().unwrap() == [true]
        });
        network.unheard.lock().unwrap().push((1, 2));
        turns.for_ms_without(1, 5 * JOIN_MS);
        // Awake between two beacons of the first, so its answer alone is what is measured.
        let beats = network.beacons_of(1);
        while network.beacons_of(1) == beats {
            turns.for_ms_without(1, TURN_MS);
        }
        turns.for_ms_without(1, JOIN_MS / 4);
        network.unheard.lock().unwrap().clear();
        turns.for_ms(50);
        assert_eq!(*told.lock().unwrap(), [true, false, true]);
        for session in &members {
            SessionDrive::close(&**session);
        }
    });
}

/// A session that joins a group numbers what it declares from a place of its own, apart from
/// another member's and from its node's session before it, and one of a link alone under a zid its
/// opening drew from 1, as zenoh-pico numbers its own. Turned red by a group's session that counts
/// from 1, whose ids another member's meet, by one whose place its zid alone gives, or by a link's that
/// counts from such a place, whose ids take more bytes on a wire where nothing meets them. Run under each seed of
/// `SEEDS`.
#[test]
fn a_session_counts_its_entities_from_a_place_of_its_own_where_it_joins_a_group() {
    /// More ids than an open and the first Interests of a session take.
    const EARLY: EntityId = 16;
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let first_id = |session: &WorldMember| {
            let (row, _) = watch(session);
            session.entity_id_of(row).expect("the row stands")
        };
        let members = open_members(&turns, &network, 2, 0, 50);
        let mut ids: Vec<EntityId> = members.iter().map(|member| first_id(member)).collect();
        for session in &members {
            SessionDrive::close(&**session);
        }
        let again = turns
            .open_again(&network, 1, member_config(1, GROUP))
            .expect("the node joins again");
        ids.push(first_id(&again));
        SessionDrive::close(&*again);
        for (at, id) in ids.iter().enumerate() {
            assert!(!(1..EARLY).contains(id), "{ids:?}: a group's session");
            for other in &ids[at + 1..] {
                assert!(id.abs_diff(*other) > EARLY, "{ids:?}");
            }
        }

        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let mut config = sim.config();
        config.asks.zid = None;
        let session = sim.open_ip(config);
        let token = session
            .declare_entity_on_wire(&key_of(1), WireKey::literal(), None, ListenerAsk::token(()))
            .expect("the engine has liveliness");
        let id = session.entity_id_of(token.id).expect("the row stands");
        assert!((1..EARLY).contains(&id), "{id}: a link's session");
    });
}

/// A token a node said behind its last JOIN, or as it opened, is told gone where the node ends without
/// a word and starts again within its lease, at its address and under its zid, and declares none: once,
/// within a lease of its start. No JOIN says of such a life that it sent anything, so the one that
/// begins the next may be taken for one of the same life come late. The CONTROLs are the token told
/// there, and that no JOIN left the node behind it. Turned red by a life so begun taken for the same
/// (`member_join.scxml`), or by the group not asked then for its members' tokens
/// (`group_member.scxml`). Run under each seed of `SEEDS`.
#[test]
fn a_token_said_behind_the_last_join_ends_with_its_life() {
    const JOIN_MS: u64 = 1_000;
    const LEASE_MS: u64 = JOIN_MS * 4;
    const SOON_MS: u64 = 250;
    const NODE: u8 = 2;
    each_seed(|seed| {
        for (settled, down_ms) in [(false, 50), (false, 2_000), (true, 50), (true, 2_000)] {
            let case = format!("settled {settled}, down {down_ms} ms, seed {seed:#x}");
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let config = |member| {
                let mut config = member_config(member, GROUP);
                config.groups[0].profile.join_interval_ms = JOIN_MS;
                config.groups[0].profile.lease_ms = LEASE_MS;
                config
            };
            let watcher = turns.open(&network, 1, config(1)).expect("it joins");
            let told = watch_alive_with(&watcher, "demo/alive/**", false);
            turns.for_ms(300);
            let first = turns.open(&network, NODE, config(NODE)).expect("it joins");
            let joins = || {
                let beacons = network.beacons.lock().unwrap();
                beacons.iter().filter(|from| **from == NODE).count()
            };
            if settled {
                turns.for_ms(2 * JOIN_MS);
                let before = joins();
                turns.until("CONTROL: a JOIN of the node", || joins() > before);
            }
            let before = joins();
            says(&first, &key_of(NODE));
            turns.until("CONTROL: the token", || *told.lock().unwrap() == [true]);
            assert!(!settled || joins() == before, "CONTROL: {case}");

            network.unheard.lock().unwrap().push((NODE, 1));
            SessionDrive::close(&*first);
            drop(first);
            turns.for_ms(down_ms);
            network.unheard.lock().unwrap().clear();
            let again = turns.open_again(&network, NODE, config(NODE));
            let again = again.expect("the node joins again");
            turns.for_ms(LEASE_MS + SOON_MS);
            assert_eq!(*told.lock().unwrap(), [true, false], "{case}");
            turns.for_ms(2 * LEASE_MS);
            assert_eq!(*told.lock().unwrap(), [true, false], "for good, {case}");
            SessionDrive::close(&*again);
            SessionDrive::close(&*watcher);
        }
    });
}

/// A node that ends without a word and is there again under its zid within its lease, with the token
/// it held and one more, is told gone at neither, and each token alive once: it says the first by
/// another id than before. The end of each is told once as it takes it back. Turned red by a token
/// said by another id read as another of its key (`RemoteDeclPeer::heard`). Run under each seed of
/// `SEEDS`.
#[test]
fn a_node_that_opens_again_within_its_lease_holds_its_tokens_on() {
    const JOIN_MS: u64 = 1_000;
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let members = open_members(&turns, &network, 2, 50, JOIN_MS);
        let [held, more] = [key_of(1), "demo/alive/more".to_owned()];
        let told = [&held, &more].map(|key| watch_alive(&members[1], key));
        let of_each = || told.each_ref().map(|told| told.lock().unwrap().clone());
        turns.until("CONTROL: the token of the first", || of_each()[0] == [true]);
        network.unheard.lock().unwrap().push((1, 2));
        SessionDrive::close(&*members[0]);
        turns.for_ms(50);
        network.unheard.lock().unwrap().clear();
        let mut config = member_config(1, GROUP).under(rejoined_after(100));
        config.groups[0].profile.join_interval_ms = JOIN_MS;
        config.groups[0].profile.lease_ms = JOIN_MS * 4;
        let again = turns
            .open_again(&network, 1, config)
            .expect("the node joins again");
        let tokens = [&held, &more].map(|key| {
            let token = ListenerAsk::token(());
            let token = again.declare_entity_on_wire(key, WireKey::literal(), None, token);
            token.expect("the engine has liveliness").id
        });
        turns.for_ms(6 * JOIN_MS);
        assert_eq!(of_each(), [[true], [true]], "past its lease");
        for token in tokens {
            again.undeclare_entity(token);
        }
        turns.for_ms(JOIN_MS);
        assert_eq!(of_each(), [[true, false], [true, false]], "taken back");
        SessionDrive::close(&*again);
        SessionDrive::close(&*members[1]);
    });
}

/// How many Interests on the group ask for the tokens that stand.
fn standing_tokens_asks(network: &Network) -> usize {
    let mut asks = 0;
    for (_, datagram) in &*network.datagrams.lock().unwrap() {
        walk_datagram(datagram, |message| {
            if let Some(NetworkMessage::Interest(asked)) = message {
                let body = wz_session_core::interest_build::interest_body(&asked.header_c_or_f);
                asks += usize::from(asked.c() && body.is_some_and(|body| body.to()));
            }
        });
    }
    asks
}

/// A node that is stopped without a word and started again under its id past its lease says its
/// tokens itself, so none asks the group for them: beside a session whose liveliness subscriber asked
/// for no history and a node that listens and holds no token, which such an ask may end, no Interest
/// for the tokens that stand leaves any of the three, at its return or later, and the subscriber is
/// told the token gone and there again, once each. Nor is it asked for the rest: its JOIN says a life
/// that begins, all of which is heard. The CONTROL is
/// a subscriber that asks for the history, whose ask is one for them. Turned red by an ask of a life
/// that begins (`group_member.scxml`, `known.other`). Run under each seed of `SEEDS`.
#[test]
fn a_node_started_again_under_its_id_is_asked_for_no_token() {
    const JOIN_MS: u64 = 1_000;
    const STARTED: u8 = 3;
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let config = |member| {
            let mut config = member_config(member, GROUP);
            config.groups[0].profile.join_interval_ms = JOIN_MS;
            config.groups[0].profile.lease_ms = JOIN_MS * 4;
            config
        };
        let opens = |member| {
            let opened = turns.open(&network, member, config(member));
            opened.expect("the member joins")
        };
        let watcher = opens(1);
        let told = watch_alive_with(&watcher, "demo/alive/**", false);
        let listens = opens(2);
        let first = opens(STARTED);
        says(&first, &key_of(STARTED));
        turns.for_ms(3 * JOIN_MS);
        assert_eq!(*told.lock().unwrap(), [true], "CONTROL: seed {seed:#x}");

        *network.unheard.lock().unwrap() = vec![(STARTED, 1), (STARTED, 2)];
        SessionDrive::close(&*first);
        drop(first);
        turns.for_ms(6 * JOIN_MS);
        network.unheard.lock().unwrap().clear();
        let gone = [true, false];
        assert_eq!(*told.lock().unwrap(), gone, "CONTROL: seed {seed:#x}");

        let asks = asks_of(&network, 1);
        let again = turns.open_again(&network, STARTED, config(STARTED));
        let again = again.expect("the node joins again");
        says(&again, &key_of(STARTED));
        turns.for_ms(12 * JOIN_MS);
        assert_eq!(asks_of(&network, 1), asks, "seed {seed:#x}");
        assert_eq!(standing_tokens_asks(&network), 0, "seed {seed:#x}");
        let there = [true, false, true];
        assert_eq!(*told.lock().unwrap(), there, "seed {seed:#x}");

        let _ = watch(&watcher);
        turns.for_ms(JOIN_MS);
        assert_eq!(standing_tokens_asks(&network), 1, "CONTROL: the program's");
        for session in [&again, &listens, &watcher] {
            SessionDrive::close(&**session);
        }
    });
}

/// A JOIN of `node` that states `next` as the next number of each of its channels.
fn join_at(node: u8, next: u64) -> Vec<u8> {
    let mut join = beacon(node);
    let level = [0x27, wz_session_core::extpatch::CURRENT_PATCH];
    let patch = if join.ends_with(&level) {
        level.len()
    } else {
        0
    };
    let at = join.len() - patch - 2;
    assert_eq!(join[at..at + 2], [0, 0], "CONTROL: the numbers' place");
    let mut number = Vec::new();
    let mut rest = next;
    while rest > 0x7f {
        number.push((rest & 0x7f) as u8 | 0x80);
        rest >>= 7;
    }
    number.push(rest as u8);
    join.splice(at..at + 2, [number.clone(), number].concat());
    join
}

/// The datagram of the number `number` that declares the token `id` on `demo/alive/<id>`.
fn token_at(number: u64, id: u64) -> Vec<u8> {
    use wz_session_core_test_support as fx;
    let key = format!("demo/alive/{id}");
    let token = fx::declare_envelope_decl_token(fx::decl_token(id, 0, Some(&key)));
    wz_session_core::frame_encode::encode_frame_with_declare(number, fx::stamped(token), true)
}

/// A member met again after its lease is asked for the tokens that stand where the number its JOIN
/// states says that it sent something, whatever life that is of and from whichever address, and one that
/// begins, whose JOIN states 0, is not: it says its own (`docs/group-token-knowledge.md`, rows 2 and 3,
/// rule 6). Either is once a datagram of it is lost (row 1). One that goes on in the life it was let go
/// of in has its token told again with its JOIN: it comes from the address it had, a number no further
/// past the last heard than a silence bears. One of another life has its own told by its word. The
/// CONTROLs are the asks for the rest, made again of a node that answers none, and none of one that
/// begins. Turned red by an ask that
/// waits for a life known (`group_member.scxml`), by a life told by its number's
/// half of the ring (`member_join.scxml`), by one of any address (`MulticastDispatcher::judges_join`), or
/// by a loss that asks for nothing in the life it lies in (`group_member.scxml`). Run under each seed of
/// `SEEDS`.
#[test]
fn a_member_met_again_is_asked_for_its_tokens_where_it_may_have_said_some() {
    use super::group_wire::hand_in_from;

    const NODE: u8 = 9;
    const AT: &str = "udp/192.0.2.9:7447";
    const BESIDE: &str = "udp/192.0.2.9:7448";
    /// Past the lease the node states and before the next ask by it.
    const PAST_LEASE_MS: u64 = 11_000;
    const BEAT_MS: u64 = 1_250;
    each_seed(|seed| {
        for (from, next, goes_on) in [
            (AT, 5, true),
            (AT, 1 << 16, true),
            (AT, (1 << 16) + 1, false),
            (AT, 123_456_789, false),
            (AT, 200_000_000, false),
            (AT, 0, false),
            (BESIDE, 5, false),
            (BESIDE, 123_456_789, false),
        ] {
            let case = format!("from {from} at {next}, seed {seed:#x}");
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            let told = watch_alive_with(&session, "demo/alive/**", false);
            turns.for_ms(50);
            hand_in_from(&network, 1, AT, &join_at(NODE, 0));
            hand_in_from(&network, 1, AT, &token_at(0, 4));
            turns.for_ms(PAST_LEASE_MS);
            assert_eq!(*told.lock().unwrap(), [true, false], "CONTROL: {case}");
            assert_eq!(standing_tokens_asks(&network), 0, "CONTROL: {case}");

            let asked = asks_of(&network, 1);
            // Over a lease, in which each ask it owes is made.
            let beats = |next| {
                for _ in 0..8 {
                    hand_in_from(&network, 1, from, &join_at(NODE, next));
                    turns.for_ms(BEAT_MS);
                }
            };
            beats(next);
            let asks = asks_of(&network, 1) - asked;
            assert!(
                if next == 0 { asks == 0 } else { asks > 1 },
                "{asks}, {case}"
            );
            assert_eq!(standing_tokens_asks(&network) != 0, next != 0, "{case}");
            let told_again = [true, false, true];
            assert_eq!(
                *told.lock().unwrap(),
                told_again[..2 + usize::from(goes_on)],
                "{case}"
            );
            if !goes_on {
                hand_in_from(&network, 1, from, &token_at(next, 5));
                turns.for_ms(5);
                assert_eq!(*told.lock().unwrap(), told_again, "its own word, {case}");
                // The number between is lost.
                hand_in_from(&network, 1, from, &token_at(next + 2, 6));
                let asked = asks_of(&network, 1);
                let stand = standing_tokens_asks(&network);
                beats(next + 3);
                beats(next + 3);
                assert!(asks_of(&network, 1) > asked, "CONTROL: a loss, {case}");
                assert!(standing_tokens_asks(&network) > stand, "of a loss, {case}");
            }
            SessionDrive::close(&*session);
        }
    });
}

/// Beside a node that counts from any number, which an ask that spells its key or names none may end, a
/// member that comes back is asked for the tokens that stand as beside any other, and in the one form
/// that ends none (`docs/group-token-knowledge.md`, rules 1 and 2): another that starts again past its
/// lease or whose link is cut for longer, and that node itself, started again, cut off, or stopped and
/// going on with nothing sent. One that goes on in its life has its token told again with its first
/// JOIN, as it stands until that life takes it back (row 2). The CONTROLs are the ask for the rest at
/// each return, and the token told gone at the lease. Turned red by an ask that waits for what a member
/// shows (`GroupFace::may_ask_tokens`), by one that names the key by its text (`group_ask::KeyedAsk`), or
/// by a token that waits for the answer (`Duty::TellHeld`). Run under each seed of `SEEDS`.
#[test]
fn a_return_beside_a_node_that_listens_is_asked_for_in_the_form_that_ends_none() {
    use super::group_wire::hand_in_from;

    const HOLDER: (u8, &str) = (9, "udp/192.0.2.9:7447");
    const LISTENS: (u8, &str) = (10, "udp/192.0.2.10:7447");
    /// What the second counts from, and where it stands after its token.
    const FROM: u64 = 123_456_789;
    const BEAT_MS: u64 = 1_250;
    /// Beats past the lease the nodes state.
    const AWAY: usize = 9;
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Way {
        Restarts,
        CutOff,
        Stops,
    }
    each_seed(|seed| {
        let scenes = [
            (HOLDER, Way::Restarts),
            (HOLDER, Way::CutOff),
            (LISTENS, Way::Restarts),
            (LISTENS, Way::CutOff),
            (LISTENS, Way::Stops),
        ];
        for (left, way) in scenes {
            for holds in [false, true] {
                let case = format!("{left:?} {way:?}, holds one: {holds}, seed {seed:#x}");
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let session = turns
                    .open(&network, 1, member_config(1, GROUP))
                    .expect("the member joins");
                let told = watch_ends(&session);
                turns.for_ms(50);
                // Each node with where it says its next JOIN from, and the number it states.
                let mut nodes = [(HOLDER, 0), (LISTENS, FROM)];
                for ((node, from), next) in nodes {
                    hand_in_from(&network, 1, from, &join_at(node, next));
                }
                hand_in_from(&network, 1, HOLDER.1, &token_at(0, 4));
                nodes[0].1 += 1;
                if holds {
                    hand_in_from(&network, 1, LISTENS.1, &token_at(FROM, 5));
                    nodes[1].1 += 1;
                }
                let beats = |nodes: &[((u8, &str), u64)], count| {
                    for _ in 0..count {
                        for ((node, from), next) in nodes {
                            hand_in_from(&network, 1, from, &join_at(*node, *next));
                        }
                        turns.for_ms(BEAT_MS);
                    }
                };
                beats(&nodes, 2);
                let stays: Vec<_> = nodes
                    .iter()
                    .copied()
                    .filter(|(at, _)| *at != left)
                    .collect();
                beats(&stays, AWAY);
                let asked = asks_of(&network, 1);
                let stood = standing_tokens_asks(&network);
                let of_holder = left == HOLDER;
                let its = if of_holder {
                    Some(4)
                } else {
                    holds.then_some(5)
                };
                let gone = its.map(|id| (LivelinessSampleKind::Delete, format!("demo/alive/{id}")));
                let taken = || core::mem::take(&mut *told.lock().unwrap());
                assert_eq!(taken().get(1 + usize::from(holds)), gone.as_ref(), "{case}");

                let back = nodes.iter_mut().find(|(at, _)| *at == left);
                let back = back.expect("it is one of the two");
                match way {
                    // From another port, as one whose socket the system names has.
                    Way::Restarts => *back = ((left.0, "udp/192.0.2.77:9000"), 77_777_777),
                    Way::CutOff => back.1 += 5,
                    Way::Stops => {}
                }
                beats(&nodes, 1);
                let again = its.filter(|_| way != Way::Restarts);
                let again = again.map(|id| (LivelinessSampleKind::Put, format!("demo/alive/{id}")));
                let again: Vec<_> = again.into_iter().collect();
                assert_eq!(taken(), again, "with its JOIN, {case}");
                beats(&nodes, 15);
                assert!(asks_of(&network, 1) > asked, "CONTROL: {case}");
                assert!(standing_tokens_asks(&network) > stood, "{case}");
                let harms = asks_like(&network, 1, |asked| {
                    let body = wz_session_core::interest_build::interest_body(&asked.header_c_or_f);
                    asked.c()
                        && body.is_some_and(|body| {
                            let key = body.keyexpr.as_option().map(|key| id_and_suffix(&key.body));
                            body.to() && !matches!(key, Some((number, None)) if number != 0)
                        })
                });
                assert_eq!(harms, 0, "{case}");
                assert_eq!(taken(), [], "and no more, {case}");
                SessionDrive::close(&*session);
            }
        }
    });
}

/// A session that heard nothing of its group for longer than the leases lets go of every member, and
/// asks the group for the tokens of the first it meets again beside another that it has yet to meet:
/// the other hears it though the session does not know that it stands there still, and stays for the one
/// form it is asked in, whatever it said before. The first has its token told there again with its JOIN,
/// as it goes on in its life, and once. A session whose own link went and came within the leases let go
/// of nobody: it asks the same and tells nothing. The
/// CONTROLs are the token told alive and gone, and the ask for the rest as the first is met again.
/// Turned red by an ask held back for the other (`MulticastDispatcher::takes_ask`), or by a token
/// that waits for an answer. Run under each seed of `SEEDS`.
#[test]
fn a_member_met_again_first_is_asked_for_no_token_ahead_of_one_that_may_leave_for_it() {
    use super::group_wire::hand_in_from;
    use wz_session_core_test_support as fx;

    const HOLDER: (u8, &str) = (9, "udp/192.0.2.9:7447");
    const OTHER: (u8, &str) = (10, "udp/192.0.2.10:7447");
    const FROM: u64 = 123_456_789;
    const BEAT_MS: u64 = 1_250;
    /// Past the lease the nodes state.
    const AWAY_MS: u64 = 12_000;
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Beside {
        Absent,
        CountsFromZero,
        Listens,
        Holds,
        TookItBack,
    }
    each_seed(|seed| {
        for (own_link, beside) in [false, true].into_iter().flat_map(|own_link| {
            [
                Beside::Absent,
                Beside::CountsFromZero,
                Beside::Listens,
                Beside::Holds,
                Beside::TookItBack,
            ]
            .map(|beside| (own_link, beside))
        }) {
            let case = format!("{beside:?}, by its own link {own_link}, seed {seed:#x}");
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let config = member_config(1, GROUP).under(rejoined_after(100));
            let session = turns.open(&network, 1, config).expect("the member joins");
            let told = watch_ends(&session);
            turns.for_ms(50);
            let holder = |next| hand_in_from(&network, 1, HOLDER.1, &join_at(HOLDER.0, next));
            let other = |next| hand_in_from(&network, 1, OTHER.1, &join_at(OTHER.0, next));
            holder(0);
            hand_in_from(&network, 1, HOLDER.1, &token_at(0, 4));
            let mut next = match beside {
                Beside::CountsFromZero => 0,
                _ => FROM,
            };
            if beside != Beside::Absent {
                other(next);
            }
            if matches!(beside, Beside::Holds | Beside::TookItBack) {
                hand_in_from(&network, 1, OTHER.1, &token_at(next, 5));
                next += 1;
            }
            if beside == Beside::TookItBack {
                let back = fx::declare_envelope_undecl_token(fx::undecl_token(5));
                let back = wz_session_core::frame_encode::encode_frame_with_declare(
                    next,
                    fx::stamped(back),
                    true,
                );
                hand_in_from(&network, 1, OTHER.1, &back);
                next += 1;
            }
            turns.for_ms(BEAT_MS);
            let of_holder = || {
                let told = core::mem::take(&mut *told.lock().unwrap());
                let its = told.into_iter().filter(|(_, key)| key == "demo/alive/4");
                its.map(|(kind, _)| kind).collect::<Vec<_>>()
            };
            assert_eq!(of_holder(), [LivelinessSampleKind::Put], "CONTROL: {case}");
            if own_link {
                let joins = network.joins_of(1);
                network.cut(1);
                turns.until("the session to join its group again", || {
                    network.joins_of(1) > joins
                });
                turns.for_ms(4 * TURN_MS);
            } else {
                turns.for_ms(AWAY_MS);
            }
            let lapsed: &[_] = if own_link {
                &[]
            } else {
                &[LivelinessSampleKind::Delete]
            };
            assert_eq!(of_holder(), lapsed, "CONTROL: {case}");
            let asked = asks_of(&network, 1);
            let of_tokens = standing_tokens_asks(&network);

            // It sent four this session did not hear, and answers nothing.
            holder(5);
            turns.for_ms(4 * TURN_MS);
            let with_its_join = of_holder();
            for _ in 0..6 {
                turns.for_ms(BEAT_MS);
                holder(5);
            }
            assert!(asks_of(&network, 1) > asked, "CONTROL: {case}");
            let stand = standing_tokens_asks(&network);
            assert!(stand > of_tokens, "ahead of the other, {case}");
            let there: &[_] = if own_link {
                &[]
            } else {
                &[LivelinessSampleKind::Put]
            };
            assert_eq!(with_its_join, there, "with its JOIN, {case}");
            if beside != Beside::Absent {
                for _ in 0..15 {
                    other(next);
                    turns.for_ms(BEAT_MS);
                    holder(5);
                }
            }
            assert_eq!(of_holder(), [], "and no more, {case}");
            SessionDrive::close(&*session);
        }
    });
}

/// A session says the tokens it holds twice more of itself each time it joins its group again, the
/// second time behind a later beacon, and what it says in answer to an ask names it
/// (`docs/group-token-knowledge.md`, rule 5): a member that let it go meanwhile is told them there
/// again, once, and asks for none; one that held it, at the address it had or another, tells its
/// subscriber nothing, which heard them already. It says one
/// declared once it joined no second time. The CONTROLs are its joins, and the token told gone where it
/// was away past its lease. Turned red by a join that says none (`GroupTx::say_tokens`), by one that
/// says them where it holds none yet (`Groups::ask_group`), or by a token held that is news again
/// (`DirectSink::on_declare`). Run under each seed of `SEEDS`.
#[cfg(feature = "liveliness")]
#[test]
fn a_session_that_joins_its_group_again_says_its_tokens_twice_more() {
    const JOIN_MS: u64 = 1_000;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Away {
        AMoment,
        AndMoves,
        PastItsLease,
    }
    // The tokens `member` declared answering no ask.
    let said = |network: &Network, member: u8| {
        let mut said = 0;
        for (from, datagram) in &*network.datagrams.lock().unwrap() {
            if *from != member {
                continue;
            }
            walk_datagram(datagram, |message| {
                if let Some(NetworkMessage::Declare(declare)) = message {
                    let token = matches!(&declare.body, DeclareVariantIn::CodecZenohDeclToken(_));
                    said += usize::from(token && declare.interest_id.as_option().is_none());
                }
            });
        }
        said
    };
    each_seed(|seed| {
        for (away, history) in [Away::AMoment, Away::AndMoves, Away::PastItsLease]
            .into_iter()
            .flat_map(|away| [(away, false), (away, true)])
        {
            let case = format!("{away:?}, history {history}, seed {seed:#x}");
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let members = open_members(&turns, &network, 2, 0, JOIN_MS);
            let told = watch_alive_with(&members[0], &key_of(2), history);
            turns.for_ms(3 * JOIN_MS);
            assert_eq!(said(&network, 2), 1, "as it was declared, {case}");
            told.lock().unwrap().clear();
            let asks = standing_tokens_asks(&network);
            match away {
                Away::AMoment => network.cut(2),
                Away::AndMoves => network.moves(2),
                Away::PastItsLease => {
                    network.cut_off.lock().unwrap().push(2);
                    network.cut(2);
                    turns.for_ms(6 * JOIN_MS);
                    network.cut_off.lock().unwrap().clear();
                }
            }
            turns.for_ms(12 * JOIN_MS);
            assert!(network.joins_of(2) > 1, "CONTROL: it joined again, {case}");
            let expected: &[bool] = match away {
                Away::PastItsLease => &[false, true],
                _ => &[],
            };
            assert_eq!(*told.lock().unwrap(), expected, "{case}");
            assert_eq!(said(&network, 2), 3, "twice more, {case}");
            assert_eq!(standing_tokens_asks(&network), asks, "asked for, {case}");
            for session in &members {
                SessionDrive::close(&**session);
            }
        }
    });
}

/// What becomes of the first datagrams of a node that joined its group again.
#[cfg(feature = "liveliness")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum First {
    Heard,
    /// None is, for a fifth of its lease.
    Lost,
}

/// How often `member` said the token on `key` answering no ask.
#[cfg(feature = "liveliness")]
fn said_unasked(network: &Network, member: u8, key: &str) -> usize {
    let mut said = 0;
    for (from, datagram) in &*network.datagrams.lock().unwrap() {
        if *from != member {
            continue;
        }
        walk_datagram(datagram, |message| {
            let Some(NetworkMessage::Declare(declare)) = message else {
                return;
            };
            if let DeclareVariantIn::CodecZenohDeclToken(token) = &declare.body {
                let on_key = id_and_suffix(&token.keyexpr.body) == (0, Some(key));
                said += usize::from(on_key && declare.interest_id.as_option().is_none());
            }
        });
    }
    said
}

/// A node whose link of the group went and came back says its tokens again of itself, at the address
/// it had or another: away within its lease none of them is told gone, and past it each is told gone and
/// there again, whether or not its subscriber asked for history. Where what it says first is lost, a token
/// told gone meanwhile is told there again behind its next beacon; none is ever told there twice, nor
/// left told gone while its node holds it. Each is told so as well where the node hears nothing of the
/// watcher once it is back, and there the node says each of itself behind a JOIN that is heard, which is
/// all one is told that asks for nothing and reads no life in a JOIN: the watcher's own ask, and the life
/// the JOIN says, make up for it. The CONTROL is a node started again under its id with no token,
/// whose tokens of before are told gone, once each. Turned red by a join that says no token
/// (`Groups::ask_group`), by tokens said behind the first JOIN alone (`GroupTx::say_tokens`), or by a
/// number heard last of the life before that is not the next one's first (`sn::JoinBegins`). Run under
/// each seed of `SEEDS`.
#[cfg(feature = "liveliness")]
#[test]
fn a_node_whose_link_went_and_came_leaves_no_token_it_holds_told_gone() {
    const LEASE_MS: u64 = 1_000;
    const JOIN_MS: u64 = 250;
    const LOST_MS: u64 = 200;
    const SETTLES_MS: u64 = 16_000;
    const KEYS: [&str; 2] = ["demo/alive/one", "demo/alive/two"];
    each_seed(|seed| {
        let heard = [50, 100, 300, 900, 1_300].map(|away_ms| (away_ms, Some(First::Heard)));
        let lost = [100, 300, 1_300].map(|away_ms| (away_ms, Some(First::Lost)));
        let ways = (heard.into_iter().chain(lost).chain([(300, None)]))
            .flat_map(|(away_ms, holds)| [false, true].map(|moves| (away_ms, holds, moves)))
            .flat_map(|way| [false, true].map(|asks_lost| (way, asks_lost)));
        for (nth, ((away_ms, holds, moves), asks_lost)) in ways.enumerate() {
            let history = (nth / 4) % 2 == 1;
            let case = format!(
                "away {away_ms}, moves {moves}, history {history}, {holds:?}, asks lost {asks_lost}, \
                 seed {seed:#x}"
            );
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let stated = |member: u8| {
                let mut config = member_config(member, GROUP).under(rejoined_after(10));
                config.groups[0].profile.join_interval_ms = JOIN_MS;
                config.groups[0].profile.lease_ms = LEASE_MS;
                config
            };
            let opens = |member: u8| turns.open(&network, member, stated(member));
            let watcher = opens(1).expect("the member joins");
            let told = KEYS.map(|key| watch_alive_with(&watcher, key, history));
            let mut node = opens(2).expect("the member joins");
            turns.for_ms(LEASE_MS);
            for key in KEYS {
                says(&node, key);
            }
            turns.for_ms(4 * LEASE_MS);
            let taken = || told.each_ref().map(|told| told.lock().unwrap().clone());
            assert_eq!(taken(), [[true], [true]], "CONTROL: {case}");
            let unheard: &[(u8, u8)] = if asks_lost { &[(1, 2)] } else { &[] };
            network.unheard.lock().unwrap().extend_from_slice(unheard);
            let mut heard_from = 0;

            if let Some(first) = holds {
                network.cut_off.lock().unwrap().push(2);
                if moves {
                    network.moves(2);
                } else {
                    network.cut(2);
                }
                turns.for_ms(away_ms);
                if first == First::Lost {
                    network.unheard.lock().unwrap().push((2, 1));
                }
                heard_from = network.datagrams.lock().unwrap().len();
                network.cut_off.lock().unwrap().clear();
                turns.for_ms(LOST_MS);
                *network.unheard.lock().unwrap() = unheard.to_vec();
                if first == First::Lost {
                    heard_from = network.datagrams.lock().unwrap().len();
                }
                assert_eq!(network.joins_of(2), 2, "CONTROL: it joined again, {case}");
            } else {
                // It says no word of its going, as one killed says none.
                network.unheard.lock().unwrap().push((2, 1));
                SessionDrive::close(&*node);
                turns.for_ms(away_ms);
                if moves {
                    network.moved.lock().unwrap().push(2);
                }
                *network.unheard.lock().unwrap() = unheard.to_vec();
                node = (turns.open_again(&network, 2, stated(2))).expect("the member joins");
            }
            turns.for_ms(SETTLES_MS);
            for told in taken() {
                let turned = told.windows(2).all(|two| two[0] != two[1]);
                assert!(turned, "told twice, {case}: {told:?}");
                assert_eq!(
                    told.last(),
                    Some(&holds.is_some()),
                    "at rest, {case}: {told:?}"
                );
                assert!(told.len() <= 3, "told gone once, {case}: {told:?}");
                // Silent since the beacon before it went, so the longer of these may be past the lease.
                if holds == Some(First::Heard) && away_ms + JOIN_MS < LEASE_MS {
                    assert_eq!(told, [true], "{case}");
                }
                if holds.is_some() && away_ms > LEASE_MS {
                    assert_eq!(told, [true, false, true], "{case}");
                }
            }
            if holds.is_some() && asks_lost {
                let sent = network.datagrams.lock().unwrap();
                for key in KEYS {
                    let of_it = sent[heard_from..].iter().filter(|(from, _)| *from == 2);
                    let says = says_behind_a_join(of_it.map(|(_, sent)| &sent[..]), key);
                    assert!(says, "{key} to one that asks for none, {case}");
                }
            }
            SessionDrive::close(&*node);
            SessionDrive::close(&*watcher);
        }
    });
}

/// Every value a node puts as its group comes back goes behind the tokens it holds: one put as its JOIN
/// left and those after it, whether or not its declarations go at a pace, and the values are heard in
/// their order, each once. Where its socket takes nothing behind that JOIN and then a datagram at a
/// time, a value that may be dropped is given up within its wait, and each token is said once ahead of
/// the first that leaves. The CONTROLs
/// are the JOIN, and a node that holds no token, whose first value waits for nothing and goes right
/// behind it. Turned red by a group whose sends are let go before its tokens were said
/// (`GroupTx::join_at_once`), by tokens said at the pace (`GroupNotes::tell_tokens_first`), or by a put
/// that waits for the session's reader to say them (`Session::tell_first`). Run under each seed of
/// `SEEDS`.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_group_tokens_first,
    wz_owes_answers
))]
#[test]
fn a_value_put_as_a_group_returns_goes_behind_the_tokens_its_node_holds() {
    use wz_capi_port::SubscriberSink;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::replay_pacing::ReplayPacing;
    use wz_session_core::sink::SampleRef;

    use super::group_stack::Fate;

    const KEYS: [&str; 3] = ["demo/alive/1", "demo/alive/2", "demo/alive/3"];
    const VALUE: &str = "demo/value";
    const PUTS: u8 = 12;
    /// How long a droppable put waits for the room of its socket.
    const DROP_WAIT_US: u64 = 10_000;
    let paces = [None, ReplayPacing::new(1, 300)];
    let paces = &paces[..1 + usize::from(ReplayPacing::REACHABLE)];
    let mut cases = Vec::new();
    for paced in paces {
        for congestion in [CongestionControl::Block, CongestionControl::Drop] {
            cases.extend([
                (*paced, congestion, true, false),
                (*paced, congestion, false, false),
            ]);
        }
        cases.extend([true, false].map(|holds| (*paced, CongestionControl::Drop, holds, true)));
    }
    each_seed(|seed| {
        let mut wrong = Vec::new();
        for &(pacing, congestion, holds, full) in &cases {
            let case = format!(
                "{congestion:?}, paced {}, holds {holds}, full {full}, seed {seed:#x}",
                pacing.is_some()
            );
            let turns = Turns::new(seed);
            turns.spend_idle_waits();
            let network = Arc::new(Network::default());
            let [hears, node] = [1, 2].map(|member| {
                let mut config = member_config(member, GROUP).under(rejoined_after(10));
                config.tx_queue.wait_before_drop_us = DROP_WAIT_US;
                turns
                    .open(&network, member, config)
                    .expect("the member joins")
            });
            let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
            let into = Arc::clone(&heard);
            let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                into.lock().unwrap().extend_from_slice(sample.payload);
            });
            let ask = ListenerAsk::subscriber(Locality::Any, sink);
            hears
                .declare_entity_on_wire(VALUE, WireKey::literal(), None, ask)
                .expect("a session with ids left declares");
            for key in KEYS.iter().filter(|_| holds) {
                says(&node, key);
            }
            turns.for_ms(OPENING_MS);
            node.set_replay_pacing(pacing)
                .expect("a build that reaches a pace takes one");
            let put = move |node: &WorldMember, value: u8| {
                let options = PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(congestion);
                let _ = node.publish_on_wire_all(VALUE, &WireKey::literal(), &[value], &options);
            };

            let sent = network.datagrams.lock().unwrap().len();
            let came = Arc::new(std::sync::atomic::AtomicBool::new(false));
            node.takes.after_bring_up.set(Box::new({
                let (came, session) = (Arc::clone(&came), EngineHold::downgrade(&node));
                move || {
                    if let Some(node) = session.upgrade().filter(|_| !full) {
                        put(&node, 0);
                    }
                    came.store(true, Ordering::SeqCst);
                }
            }));
            if full {
                let room = Arc::downgrade(&network);
                *network.fate.lock().unwrap() = Some(Box::new(move |from, _| {
                    if let Some(network) = room.upgrade().filter(|_| from == 2) {
                        network.full.lock().unwrap().push(2);
                    }
                    Fate::Carried
                }));
            }
            network.cut(2);
            turns.until("the node to join again", || came.load(Ordering::SeqCst));
            if full {
                for value in 0..3 {
                    network.full.lock().unwrap().clear();
                    network.writable(2);
                    let from_us = turns.now_us();
                    put(&node, value);
                    let took_us = turns.now_us() - from_us;
                    if took_us > DROP_WAIT_US {
                        wrong.push(format!("{value} took {took_us} us: {case}"));
                    }
                    turns.turn();
                }
                *network.fate.lock().unwrap() = None;
                network.full.lock().unwrap().clear();
                network.writable(2);
            }
            let first = if full { 3 } else { 1 };
            for value in first..PUTS {
                put(&node, value);
                turns.turn();
            }
            turns.for_ms(2_000);

            let said = said_since(&network, sent);
            let at = |what: &str| said.iter().position(|said| said == what);
            let value = at("value").expect("the values leave");
            assert!(
                at("join").is_some_and(|join| join < value),
                "CONTROL: {case}"
            );
            let ahead = said[..value].iter().map(String::as_str);
            let held = KEYS.into_iter().filter(|_| holds);
            if !ahead.filter(|said| *said != "join").eq(held) {
                wrong.push(format!("{said:?}: {case}"));
            }
            let heard = heard.lock().unwrap().clone();
            let every: Vec<u8> = (first..PUTS).collect();
            if !heard.ends_with(&every) || (!full && heard.len() != usize::from(PUTS)) {
                wrong.push(format!("heard {heard:?}: {case}"));
            }
            for session in [hears, node] {
                SessionDrive::close(&*session);
            }
        }
        assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
    });
}

/// What member 2 of `network` said past the first `sent` datagrams, in order: a JOIN as `join`, a value as
/// `value`, a get as `get`, a reply as `reply`, a token by its key and the end of one as `gone`.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_group_tokens_first,
    wz_owes_answers
))]
fn said_since(network: &Network, sent: usize) -> Vec<String> {
    let mut said = Vec::new();
    for (from, datagram) in &network.datagrams.lock().unwrap()[sent..] {
        if *from != 2 {
            continue;
        }
        if read_join(datagram).is_some() {
            said.push("join".to_owned());
        }
        walk_datagram(datagram, |message| match message {
            Some(NetworkMessage::Push(_)) => said.push("value".to_owned()),
            Some(NetworkMessage::Request(_)) => said.push("get".to_owned()),
            Some(NetworkMessage::Response(_)) => said.push("reply".to_owned()),
            Some(NetworkMessage::Declare(declare)) => match &declare.body {
                DeclareVariantIn::CodecZenohDeclToken(token) => {
                    let (_, key) = id_and_suffix(&token.keyexpr.body);
                    said.extend(key.map(str::to_owned));
                }
                DeclareVariantIn::CodecZenohUndeclToken(_) => said.push("gone".to_owned()),
                _ => {}
            },
            _ => {}
        });
    }
    said
}

/// A node that holds a token on each of `KEYS`, back in its group and met again by the member that stayed,
/// whose socket took its JOINs alone so far: that member, the node, and how many datagrams were sent as
/// it left. Each declares first what `declares` has it.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_group_tokens_first,
    wz_owes_answers
))]
fn back_with_its_tokens_owed<const N: usize>(
    turns: &Turns,
    network: &Arc<Network>,
    keys: [&str; N],
    declares: impl FnOnce(&WorldMember, &EngineHold<WorldMember>),
) -> ([EngineHold<WorldMember>; 2], usize) {
    use std::sync::atomic::AtomicBool;

    use super::group_stack::Fate;

    let [stays, node] = [1, 2].map(|member| {
        let mut config = member_config(member, GROUP).under(rejoined_after(10));
        config.tx_queue.wait_before_drop_us = 10_000;
        (turns.open(network, member, config)).expect("the member joins")
    });
    declares(&stays, &node);
    for key in keys {
        says(&node, key);
    }
    turns.for_ms(OPENING_MS);
    let sent = network.datagrams.lock().unwrap().len();
    let came = Arc::new(AtomicBool::new(false));
    node.takes.after_bring_up.set(Box::new({
        let came = Arc::clone(&came);
        move || came.store(true, Ordering::SeqCst)
    }));
    let room = Arc::downgrade(network);
    *network.fate.lock().unwrap() = Some(Box::new(move |from, _| {
        if let Some(network) = room.upgrade().filter(|_| from == 2) {
            network.full.lock().unwrap().push(2);
        }
        Fate::Carried
    }));
    network.cut(2);
    turns.until("the node to join again", || came.load(Ordering::SeqCst));
    turns.for_ms(OPENING_MS);
    ([stays, node], sent)
}

/// Have the socket of member 2 of `network` take every datagram from here on.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_group_tokens_first,
    wz_owes_answers
))]
fn has_room_again(network: &Network) {
    *network.fate.lock().unwrap() = None;
    network.full.lock().unwrap().clear();
    network.writable(2);
}

/// A get a node makes as its group comes back says the tokens that node holds itself, and goes behind
/// them: the socket that took nothing behind the JOIN takes datagrams again as the get is made, and the
/// step that would say them may be its caller's. The CONTROL is the get that leaves. Turned red by a get
/// that waits for the group's step to say them (`Groups::let_group_send`). Run under each seed of
/// `SEEDS`.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_group_tokens_first,
    wz_owes_answers
))]
#[test]
fn a_get_made_as_a_group_returns_says_the_tokens_its_node_holds_first() {
    use wz_capi_port::{GetOf, GetOrder, ReplyCallback};
    use wz_session_core::locality::Locality;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::reply_sink::ReplyRef;

    const KEYS: [&str; 3] = ["demo/alive/1", "demo/alive/2", "demo/alive/3"];
    /// More rounds than a get that finds room at once goes.
    const ROUNDS: u8 = 16;

    /// Have the get `node` makes next go round `left` times at most.
    fn goes_round(left: u8, node: crate::EngineHandle<WorldMember>) {
        let Some(session) = node.upgrade() else {
            return;
        };
        session.takes.mid_issue.set(Box::new(move || {
            assert!(left > 0, "the get waits for what its caller's step says");
            goes_round(left - 1, node);
        }));
    }
    each_seed(|seed| {
        let turns = Turns::new(seed);
        turns.spend_idle_waits();
        let network = Arc::new(Network::default());
        let (sessions, sent) = back_with_its_tokens_owed(&turns, &network, KEYS, |_, _| {});
        has_room_again(&network);
        let node = &sessions[1];
        goes_round(ROUNDS, EngineHold::downgrade(node));
        let mut opts = QueryOptions::get().with_congestion_control(CongestionControl::Block);
        opts.allowed_destination = Locality::Remote;
        opts.timeout_ms = 1_000;
        let issued = node.issue_get(
            &GetOrder::plain("demo/asked", &WireKey::literal(), GetOf::Query(opts.ask())),
            None,
            ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
        );
        assert_eq!(issued, Ok(1), "CONTROL: it leaves, seed {seed:#x}");
        let mut said = said_since(&network, sent);
        said.retain(|said| said != "join");
        let expected = ["demo/alive/1", "demo/alive/2", "demo/alive/3", "get"];
        assert_eq!(said, expected, "seed {seed:#x}");
        for session in sessions {
            SessionDrive::close(&*session);
        }
    });
}

/// How many messages `session` counts lost.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "link-facts",
    wz_group_tokens_first,
    wz_owes_answers
))]
fn lost_by(session: &WorldMember) -> u64 {
    wz_capi_port::SessionApi::session_link_counts(session).messages_lost_this_life
}

/// A value the program puts as its node's group comes back, in a session its own steps drive, waits for
/// none of them: it says the tokens that node holds itself and goes behind them where the socket takes them,
/// and is refused where it does not, counted lost once. The CONTROL is the answer of each. Turned red by a
/// put refused before the tokens are said (`Session::groups_told_first`). Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "app-transport",
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_group_tokens_first,
    wz_owes_answers
))]
#[test]
fn a_value_its_program_puts_as_a_group_returns_goes_behind_the_tokens_its_node_holds() {
    use wz_capi_port::FanoutError;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;

    each_seed(|seed| {
        for room in [true, false] {
            let case = format!("room {room}, seed {seed:#x}");
            let turns = Turns::new(seed);
            turns.spend_idle_waits();
            let network = Arc::new(Network::default());
            let keys = ["demo/alive/1", "demo/alive/2"];
            let (sessions, sent) = back_with_its_tokens_owed(&turns, &network, keys, |_, _| {});
            let node = &sessions[1];
            node.driven_by_program();
            if room {
                has_room_again(&network);
            }
            #[cfg(feature = "link-facts")]
            let lost = lost_by(node);
            let options = PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Drop);
            let key = WireKey::literal();
            let answer = node.publish_on_wire_all("demo/value", &key, &[1], &options);
            let mut said = said_since(&network, sent);
            said.retain(|said| said != "join");
            if room {
                assert_eq!(answer, Ok(0), "CONTROL: a group took it, {case}");
                assert_eq!(said, ["demo/alive/1", "demo/alive/2", "value"], "{case}");
            } else {
                assert_eq!(answer, Err(FanoutError::HeldConduit), "CONTROL: {case}");
                assert_eq!(said, [""; 0], "{case}");
            }
            #[cfg(feature = "link-facts")]
            assert_eq!(lost_by(node) - lost, u64::from(!room), "{case}");
            for session in sessions {
                SessionDrive::close(&*session);
            }
        }
    });
}

/// A value a subscriber's callback puts as its node's group comes back waits for no room, so it says the
/// tokens that node holds itself and goes behind them where the socket takes them, and is given up where
/// it does not, counted lost once. One laid down ahead of it, whose caller was told it went, leaves behind the tokens in both.
/// The CONTROL is the callback that runs. Turned red by a put that waits for none and leaves the tokens to
/// the group's step (`Session::groups_until_room`), and by one laid down that is dropped with it
/// (`GroupTx::send_laid`). Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_group_tokens_first,
    wz_owes_answers
))]
#[test]
fn a_value_a_callback_puts_as_a_group_returns_goes_behind_the_tokens_its_node_holds() {
    use wz_capi_port::{FanoutError, SubscriberSink};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::sink::SampleRef;

    const KEYS: [&str; 3] = ["demo/alive/1", "demo/alive/2", "demo/alive/3"];
    const VALUE: &str = "demo/value";
    const TELLS: &str = "demo/tells";

    fn put(session: &WorldMember, key: &str, value: u8) -> Result<usize, FanoutError> {
        let options = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(CongestionControl::Drop);
        session.publish_on_wire_all(key, &WireKey::literal(), &[value], &options)
    }
    each_seed(|seed| {
        for room in [true, false] {
            let case = format!("room {room}, seed {seed:#x}");
            let turns = Turns::new(seed);
            turns.spend_idle_waits();
            let network = Arc::new(Network::default());
            let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
            let answered: Arc<Mutex<Option<Result<usize, FanoutError>>>> = Arc::default();
            let (sessions, sent) =
                back_with_its_tokens_owed(&turns, &network, KEYS, |stays, node| {
                    let into = Arc::clone(&heard);
                    let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        into.lock().unwrap().extend_from_slice(sample.payload);
                    });
                    let ask = ListenerAsk::subscriber(Locality::Any, sink);
                    (stays.declare_entity_on_wire(VALUE, WireKey::literal(), None, ask))
                        .expect("a session with ids left declares");
                    let (answered, network) = (Arc::clone(&answered), Arc::clone(&network));
                    let session = EngineHold::downgrade(node);
                    let sink = SubscriberSink::shared(move |_: &SampleRef<'_>| {
                        if room {
                            has_room_again(&network);
                        }
                        let answer = put(&session.upgrade().expect("it is open"), VALUE, 1);
                        *answered.lock().unwrap() = Some(answer);
                    });
                    let ask = ListenerAsk::subscriber(Locality::Any, sink);
                    (node.declare_entity_on_wire(TELLS, WireKey::literal(), None, ask))
                        .expect("a session with ids left declares");
                });
            let lays = cfg!(all(feature = "threads", wz_lays_on_groups));
            #[cfg(all(feature = "threads", wz_lays_on_groups))]
            {
                let node: &WorldMember = &sessions[1];
                let laid = node.holding_the_group_place_as_its_read(|| {
                    let _ = super::sim::as_another_thread(|| put(node, VALUE, 0));
                });
                assert!(laid.is_some(), "{case}");
            }
            #[cfg(feature = "link-facts")]
            let lost = lost_by(&sessions[1]);
            #[cfg(feature = "transport-stats")]
            let dropped = sessions[1].transport_stats().tx.n_dropped;
            let _ = put(&sessions[0], TELLS, 0);
            turns.turn();
            turns.turn();
            let answer = answered.lock().unwrap().expect("CONTROL: the callback ran");
            let taken = if room {
                Ok(0)
            } else {
                Err(FanoutError::HeldConduit)
            };
            assert_eq!(answer, taken, "{case}");
            has_room_again(&network);
            turns.for_ms(OPENING_MS);
            let said = said_since(&network, sent);
            let value = said.iter().position(|said| said == "value");
            let ahead = said[..value.unwrap_or(said.len())].iter();
            let ahead = ahead.map(String::as_str).filter(|said| *said != "join");
            // Where no value leaves, what follows is the same tokens said once more, as at any coming.
            let times = if value.is_some() { 1 } else { 2 };
            let keys = KEYS.into_iter().cycle().take(times * KEYS.len());
            assert!(ahead.eq(keys), "{said:?}: {case}");
            assert_eq!(value.is_some(), lays || room, "{said:?}: {case}");
            let expected = [(0, lays), (1, room)].into_iter().filter(|(_, goes)| *goes);
            let expected: Vec<u8> = expected.map(|(value, _)| value).collect();
            assert_eq!(*heard.lock().unwrap(), expected, "{said:?}: {case}");
            #[cfg(feature = "link-facts")]
            assert_eq!(lost_by(&sessions[1]) - lost, u64::from(!room), "{case}");
            #[cfg(feature = "transport-stats")]
            assert_eq!(
                sessions[1].transport_stats().tx.n_dropped - dropped,
                usize::from(!room),
                "{case}"
            );
            for session in sessions {
                SessionDrive::close(&*session);
            }
        }
    });
}

/// What a node says again as its group came back is what it holds then: a token it took back since
/// it said its tokens first is said no more and stays told gone, and one it declared since is told there
/// once. The CONTROL is the token it held throughout, said as it was declared and once each time, and
/// told once. Turned red by a second time that says what the first did
/// (`GroupNotes::say_tokens_owed`), or by an answer to its watcher's asks that names none
/// (`docs/group-token-knowledge.md`, rule 5). Run under each seed of `SEEDS`.
#[cfg(feature = "liveliness")]
#[test]
fn a_node_says_again_the_tokens_it_holds_then() {
    const JOIN_MS: u64 = 1_000;
    const KEPT: &str = "demo/alive/kept";
    const TAKEN_BACK: &str = "demo/alive/back";
    const SINCE: &str = "demo/alive/since";
    each_seed(|seed| {
        for moves in [false, true] {
            let case = format!("moves {moves}, seed {seed:#x}");
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let members = open_members(&turns, &network, 2, 0, JOIN_MS);
            let told =
                [KEPT, TAKEN_BACK, SINCE].map(|key| watch_alive_with(&members[0], key, false));
            turns.for_ms(JOIN_MS);
            says(&members[1], KEPT);
            let back = members[1]
                .declare_entity_on_wire(
                    TAKEN_BACK,
                    WireKey::literal(),
                    None,
                    ListenerAsk::token(()),
                )
                .expect("the engine has liveliness");
            turns.for_ms(3 * JOIN_MS);
            let said = || [KEPT, TAKEN_BACK, SINCE].map(|key| said_unasked(&network, 2, key));
            assert_eq!(said(), [1, 1, 0], "CONTROL: {case}");
            if moves {
                network.moves(2);
            } else {
                network.cut(2);
            }
            turns.for_ms(JOIN_MS / 2);
            assert_eq!(said(), [2, 2, 0], "the first time, {case}");
            members[1].undeclare_entity(back.id);
            says(&members[1], SINCE);
            turns.for_ms(12 * JOIN_MS);
            assert_eq!(said(), [3, 2, 2], "{case}");
            let told = told.each_ref().map(|told| told.lock().unwrap().clone());
            assert_eq!(told, [vec![true], vec![true, false], vec![true]], "{case}");
            for session in &members {
                SessionDrive::close(&**session);
            }
        }
    });
}

/// A member whose interface went and came back within its lease is heard from another address, where
/// it says its tokens again itself: none is told gone with the lease of the address it left, nor there
/// again, whether or not its subscriber asked for history, and it is asked for none, as an ask of the
/// group may end another node. The CONTROLs are its JOINs at each address, and that its next token is
/// told. Turned red by a join that says no token (`Groups::ask_group`). Run under each seed of
/// `SEEDS`.
#[test]
fn a_member_whose_address_went_and_came_keeps_its_tokens() {
    const JOIN_MS: u64 = 1_000;
    const NEXT: &str = "demo/alive/next";
    each_seed(|seed| {
        for history in [false, true] {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let members = open_members(&turns, &network, 2, 0, JOIN_MS);
            turns.for_ms(JOIN_MS);
            let (_, heard) = watch_with(&members[0], history);
            turns.for_ms(JOIN_MS);
            assert_eq!(heard.lock().unwrap().contains(&key_of(2)), history);
            heard.lock().unwrap().clear();
            for time in 1..=2 {
                network.moves(2);
                turns.for_ms(12 * JOIN_MS);
                assert_eq!(network.joins_of(2), 1 + time, "CONTROL: it joined again");
                let told = heard.lock().unwrap().clone();
                assert_eq!(told, [""; 0], "time {time}, history {history}");
            }
            says(&members[1], NEXT);
            turns.for_ms(JOIN_MS);
            assert_eq!(*heard.lock().unwrap(), [NEXT], "CONTROL: told");
            SessionDrive::close(&*members[1]);
            SessionDrive::close(&*members[0]);
        }
    });
}

/// A member that dies and comes back within its lease under another id, as a program started again
/// is, is another member: where it takes the address it had, the member that died is told gone as the
/// new one says its first JOIN, before it is told come, with its token, and what it declared matches
/// no more; where it comes from a port of its own, the one that died goes at its lease, and the key
/// both said a token on is told gone of neither. Where the one that died is heard at a second address
/// too, it stands there and its token with it, neither told gone. The CONTROL is the member that comes
/// back under the id it had, told of neither way, nor its token. Turned red by
/// a row that goes on under another id (`MulticastDispatcher::meet_join_seated`). Run under each seed
/// of `SEEDS`.
#[cfg(all(
    feature = "connectivity",
    feature = "filter-listeners",
    feature = "push"
))]
#[test]
fn a_member_that_comes_back_under_another_id_is_another_member() {
    use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
    use wz_session_core::frame_encode::encode_frame_with_declare;
    use wz_session_core_test_support as fx;

    use super::group_wire::hand_in_from;

    const DIED: u8 = 9;
    const CAME: u8 = 8;
    const AT: &str = "udp/192.0.2.9:7447";
    const BESIDE: &str = "udp/192.0.2.9:7448";
    const TOKEN: &str = "demo/alive/program";
    const LEASE_MS: u64 = 10_000;
    each_seed(|seed| {
        for (came, from, stands) in [
            (CAME, AT, false),
            (CAME, AT, true),
            (CAME, BESIDE, false),
            (DIED, AT, false),
        ] {
            let case = format!("id {came} from {from}, stands {stands}, seed {seed:#x}");
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            // What is told, of tokens and of members, in one order: whether it came, and whose.
            let told: Arc<Mutex<Vec<(bool, String)>>> = Arc::default();
            let into = Arc::clone(&told);
            let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                let alive = sample.kind == LivelinessSampleKind::Put;
                into.lock().unwrap().push((alive, "token".to_owned()));
            });
            session
                .declare_entity_on_wire(
                    "demo/alive/**",
                    WireKey::literal(),
                    None,
                    ListenerAsk::liveliness_subscriber(false, sink),
                )
                .expect("the engine has liveliness");
            let into = Arc::clone(&told);
            session
                .watch_faces(FaceEventSink::of_arc(Arc::new(
                    move |kind: FaceEventKind, face: &FaceSnapshot| {
                        // A node is told of once, at whichever address it stands.
                        if kind.of_face() {
                            let whose = face.zid[0].to_string();
                            into.lock().unwrap().push((kind.is_arrival(), whose));
                        }
                    },
                )))
                .expect("an open session watches its faces");
            let matches = watch_matching(&session, "demo/values");
            turns.for_ms(50);
            // A program that starts: its JOIN, its token, and a subscriber where `subscribes`.
            let starts = |member: u8, from: &str, subscribes: bool| {
                hand_in_from(&network, 1, from, &beacon(member));
                turns.for_ms(5);
                let token = fx::decl_token(4, 0, Some(TOKEN));
                let subscriber = fx::decl_subscriber(5, 0, Some("demo/values"));
                let said = [
                    fx::declare_envelope_decl_token(token),
                    fx::declare(subscriber),
                ];
                let count = if subscribes { 2 } else { 1 };
                for (frame, said) in (0..).zip(said).take(count) {
                    let datagram = encode_frame_with_declare(frame, fx::stamped(said), true);
                    hand_in_from(&network, 1, from, &datagram);
                    turns.for_ms(5);
                }
            };
            let taken = || core::mem::take(&mut *told.lock().unwrap());
            let of = |came: bool, whose: &str| (came, whose.to_owned());
            let (died, back) = (DIED.to_string(), came.to_string());
            starts(DIED, AT, true);
            assert_eq!(taken(), [of(true, &died), of(true, "token")], "{case}");
            assert_eq!(matches.lock().unwrap().last(), Some(&true), "{case}");
            if stands {
                starts(DIED, BESIDE, true);
                assert_eq!(taken(), [], "{case}");
            }
            turns.for_ms(1_000);
            starts(came, from, false);
            let anew = came != DIED;
            let mut expected = Vec::new();
            if anew && from == AT && !stands {
                expected.extend([of(false, "token"), of(false, &died)]);
            }
            if anew {
                expected.extend([of(true, &back), of(true, "token")]);
            }
            let mut now = taken();
            // The token of a member that goes and the member are told in either order.
            let gone = now.iter().take_while(|(came, _)| !came).count();
            now[..gone].sort();
            let goes = expected.iter().take_while(|(came, _)| !came).count();
            expected[..goes].sort();
            assert_eq!(now, expected, "{case}");
            let ended = anew && from == AT && !stands;
            assert_eq!(matches.lock().unwrap().last(), Some(&!ended), "{case}");
            if from == BESIDE {
                for _ in 0..6 {
                    turns.for_ms(LEASE_MS / 5);
                    hand_in_from(&network, 1, from, &super::group_wire::beacon_at(came, 1));
                }
                // The other says a token on the key still, which is alive while one does.
                assert_eq!(taken(), [of(false, &died)], "at the lease, {case}");
                assert_eq!(matches.lock().unwrap().last(), Some(&false), "{case}");
            }
            SessionDrive::close(&*session);
        }
    });
}

/// A key that several members say is told gone as the last of them says it no more: a member whose
/// word that it takes its token back was lost, or that died and came back at once under the id it
/// had, from the port it had or another, whose tokens got the ids they had or others, or that says
/// the key no more, leaves the key alive where another member says it, and is told nothing of. The
/// CONTROLs are the same with no other member: the token its member says no more is told gone, once, and one said again stands; and the key told gone at last, as every member closes. Turned red by a
/// token its node did not say again told gone whoever else says its key
/// (`pinned::still_said`), or by a member that began again at its address asked for nothing
/// (`group_member.scxml`). Run under each seed of `SEEDS`.
#[test]
fn a_key_several_members_say_is_told_gone_as_the_last_says_it_no_more() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum How {
        LostUndeclaration,
        /// It came back: from another port, its tokens under other ids, and with the key's.
        Restart {
            moves: bool,
            shifts: bool,
            says: bool,
        },
    }
    const JOIN_MS: u64 = 2_500;
    const KEY: &str = "demo/alive/shared";
    let mut hows = vec![How::LostUndeclaration];
    for moves in [false, true] {
        for (shifts, says) in [(false, true), (true, true), (false, false)] {
            hows.push(How::Restart {
                moves,
                shifts,
                says,
            });
        }
    }
    each_seed(|seed| {
        let cases = hows
            .iter()
            .flat_map(|how| [1_000, 4 * JOIN_MS].map(|lease_ms| (*how, lease_ms)))
            .flat_map(|(how, lease_ms)| [true, false].map(|others| (how, lease_ms, others)));
        for (how, lease_ms, others) in cases {
            let case = format!("{how:?}, lease {lease_ms}, others {others}, seed {seed:#x}");
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let opens = |member: u8, again: bool, shifts: bool, holds: bool| {
                let mut config = member_config(member, GROUP);
                config.groups[0].profile.join_interval_ms = JOIN_MS;
                config.groups[0].profile.lease_ms = lease_ms;
                // One that opens again is a session of its own, whose life is none before it.
                let session = if again {
                    turns.open_again(&network, member, config)
                } else {
                    turns.open(&network, member, config)
                }
                .expect("the member joins");
                let says = |key: &str| {
                    let token = ListenerAsk::token(());
                    session
                        .declare_entity_on_wire(key, WireKey::literal(), None, token)
                        .expect("the engine has liveliness")
                        .id
                };
                if shifts {
                    says("demo/another");
                }
                let row = holds.then(|| says(KEY));
                (session, row)
            };
            let (first, _) = opens(1, false, false, false);
            let told = watch_alive(&first, KEY);
            let taken = || core::mem::take(&mut *told.lock().unwrap());
            let stands = others.then(|| opens(3, false, false, true));
            let (session, row) = opens(2, false, false, true);
            turns.for_ms(3 * JOIN_MS);
            assert_eq!(taken().last(), Some(&true), "CONTROL: {case}");
            // None hears what it says last.
            network.unheard.lock().unwrap().extend([(2, 1), (2, 3)]);
            let last = if let How::Restart {
                moves,
                shifts,
                says,
            } = how
            {
                SessionDrive::close(&*session);
                turns.for_ms(100);
                if moves {
                    network.moved.lock().unwrap().push(2);
                }
                network.unheard.lock().unwrap().clear();
                opens(2, true, shifts, says).0
            } else {
                session.undeclare_entity(row.expect("it said the key"));
                turns.for_ms(5);
                network.unheard.lock().unwrap().clear();
                session
            };
            turns.for_ms(8 * JOIN_MS);
            let now = taken();
            let says = matches!(how, How::Restart { says: true, .. });
            if others {
                assert!(!now.contains(&false), "{case}: {now:?}");
            } else if says {
                assert_ne!(now.last(), Some(&false), "CONTROL: {case}: {now:?}");
            } else {
                assert_eq!(now, [false], "CONTROL: {case}");
            }
            SessionDrive::close(&*last);
            if let Some((other, _)) = stands {
                SessionDrive::close(&*other);
            }
            turns.for_ms(8 * JOIN_MS);
            if others || says {
                assert_eq!(taken().last(), Some(&false), "CONTROL: at last, {case}");
            }
            SessionDrive::close(&*first);
        }
    });
}

/// What a node declared stands while the node does, at whichever address: one whose interface went and
/// came back at another is told of neither way, nor what its subscribers match, nor its tokens, but for
/// the one link that came and the one that went. What it holds no more is told gone once, as it ends its
/// answer at the address it stands at, which it is asked for as it is met there. One that died and came
/// back at once under the id it had, from a port of its own or the one it had, is one node all along as a
/// transport, and what it declared before is told gone at once and what it declares now told there
/// (`docs/group-token-knowledge.md`, rule 10). One away for longer than its lease is told gone with all it
/// declared, and come again, what it holds no more until it ends its answer (row 2). Turned red by an
/// address whose declarations end with it (`MulticastDispatcher::departs`), by a life that goes on taken for
/// another (`member_join.scxml`), or by an address told as a transport of its own
/// (`GroupFace::announced_in`). Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "connectivity",
    feature = "filter-listeners",
    feature = "push"
))]
#[test]
fn what_a_node_declared_stands_while_the_node_does_at_any_address() {
    use wz_capi_port::SubscriberSink;
    use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
    use wz_session_core::locality::Locality;
    use wz_session_core::sink::SampleRef;

    const JOIN_MS: u64 = 2_500;
    const KEY: &str = "demo/alive/node";
    const VALUES: &str = "demo/values";
    each_seed(|seed| {
        for (lease_ms, aways) in [(1_000, &[100, 300, 600, 2_000][..]), (10_000, &[600])] {
            // Away for that long, or died and back at once: from a port of its own, or the one it had.
            let moves = aways.iter().map(|away_ms| (*away_ms, None));
            let ways = moves.chain([(100, Some(true)), (100, Some(false))]);
            for (away_ms, restarts, holds) in
                ways.flat_map(|(away_ms, restarts)| [true, false].map(|h| (away_ms, restarts, h)))
            {
                let case = format!(
                    "lease {lease_ms}, away {away_ms}, restarts {restarts:?}, holds {holds}, \
                     seed {seed:#x}"
                );
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let opens = |member: u8, declares: bool, again: bool| {
                    let mut config = member_config(member, GROUP).under(rejoined_after(10));
                    config.groups[0].profile.join_interval_ms = JOIN_MS;
                    config.groups[0].profile.lease_ms = lease_ms;
                    let session = if again {
                        turns.open_again(&network, member, config)
                    } else {
                        turns.open(&network, member, config)
                    }
                    .expect("the member joins");
                    let rows = declares.then(|| {
                        let sink = SubscriberSink::shared(|_: &SampleRef<'_>| {});
                        let values = ListenerAsk::subscriber(Locality::Any, sink);
                        let token = ListenerAsk::token(());
                        [(KEY, token), (VALUES, values)].map(|(key, ask)| {
                            session
                                .declare_entity_on_wire(key, WireKey::literal(), None, ask)
                                .expect("a session with ids left declares")
                                .id
                        })
                    });
                    (session, rows)
                };
                let (first, _) = opens(1, false, false);
                let told = watch_alive(&first, KEY);
                let matches = watch_matching(&first, VALUES);
                // Whether each change was of the transport, and whether it came.
                let faces: Arc<Mutex<Vec<(bool, bool)>>> = Arc::default();
                let into = Arc::clone(&faces);
                first
                    .watch_faces(FaceEventSink::of_arc(Arc::new(
                        move |kind: FaceEventKind, _: &FaceSnapshot| {
                            let change = (kind.of_face(), kind.is_arrival());
                            into.lock().unwrap().push(change);
                        },
                    )))
                    .expect("an open session watches its faces");
                turns.for_ms(50);
                let (mut node, rows) = opens(2, true, false);
                turns.for_ms(3 * JOIN_MS);
                assert_eq!(*told.lock().unwrap(), [true], "CONTROL: {case}");
                assert_eq!(*matches.lock().unwrap(), [true], "CONTROL: {case}");
                assert_eq!(*faces.lock().unwrap(), [(true, true)], "CONTROL: {case}");
                let stays = restarts == Some(false);
                if restarts.is_some() {
                    // It says no word of its going, as one killed says none.
                    network.unheard.lock().unwrap().push((2, 1));
                    SessionDrive::close(&*node);
                    turns.for_ms(away_ms);
                    if !stays {
                        network.moved.lock().unwrap().push(2);
                    }
                    network.unheard.lock().unwrap().clear();
                    node = opens(2, holds, true).0;
                } else {
                    network.cut_off.lock().unwrap().push(2);
                    network.moves(2);
                    for row in rows.into_iter().flatten().filter(|_| !holds) {
                        node.undeclare_entity(row);
                    }
                    turns.for_ms(away_ms);
                    network.cut_off.lock().unwrap().clear();
                }
                let within = away_ms < lease_ms;
                if within {
                    turns.for_ms(100);
                    // The history of the faces, while a node that moved stands at both addresses.
                    let stands = [FaceEventKind::Up, FaceEventKind::LinkUp];
                    let kinds: Vec<_> = (0..)
                        .map_while(|at| first.announced_face_link_at(at))
                        .map(|(kind, _)| kind)
                        .collect();
                    assert_eq!(kinds, stands[..2 - usize::from(stays)], "{case}");
                    let at_once: &[bool] = match (holds, restarts) {
                        (true, None) => &[true],
                        (true, Some(_)) => &[true, false, true],
                        (false, _) => &[true, false],
                    };
                    assert_eq!(*told.lock().unwrap(), at_once, "at once, {case}");
                }
                turns.for_ms(16 * JOIN_MS);
                let expected: &[bool] = match (holds, within && restarts.is_none()) {
                    (true, true) => &[true],
                    (false, true) => &[true, false],
                    (true, false) => &[true, false, true],
                    // Its next life declares none.
                    (false, false) if restarts.is_some() => &[true, false],
                    // What the lease alone told gone is there as the node is heard again, ahead of the
                    // answer that leaves it out.
                    (false, false) => &[true, false, true, false],
                };
                assert_eq!(*told.lock().unwrap(), expected, "{case}");
                assert_eq!(*matches.lock().unwrap(), expected, "{case}");
                // The new address comes before the one it left goes.
                let changes = if within {
                    [(true, true), (false, true), (false, false)]
                } else {
                    [(true, true), (true, false), (true, true)]
                };
                let changes = &changes[..if stays { 1 } else { 3 }];
                assert_eq!(*faces.lock().unwrap(), changes, "{case}");
                SessionDrive::close(&*node);
                turns.for_ms(JOIN_MS);
                assert_eq!(told.lock().unwrap().last(), Some(&false), "at last, {case}");
                assert_eq!(
                    faces.lock().unwrap().last(),
                    Some(&(true, false)),
                    "at last, {case}"
                );
                SessionDrive::close(&*first);
            }
        }
    });
}

/// A token whose one datagram the group loses is told at its member's next JOIN, which states a
/// number past it, and once, by one ask for the tokens that stand (`docs/group-token-knowledge.md`, row
/// 1 and rule 3). It is so right after the two opened and once they stood, whether or not the
/// subscriber asked for history, and at a JOIN each second and at zenoh-pico's interval alike. The
/// CONTROL is nothing told before that JOIN. Turned red by a JOIN's number read past (`MulticastDispatcher::meet_join_seated`),
/// or by one lost before the member answered read as one that stood before the session joined
/// (`group_member.scxml`, `partial`). Run under
/// each seed of `SEEDS`.
#[test]
fn a_token_whose_datagram_is_lost_is_told_at_the_next_join() {
    const LOST: &str = "demo/alive/lost";
    each_seed(|seed| {
        for (join_ms, stands, history) in [1_000, 2_500].into_iter().flat_map(|join_ms| {
            [(false, false), (false, true), (true, false), (true, true)]
                .map(|(stands, history)| (join_ms, stands, history))
        }) {
            let stood_ms = if stands { 3 * join_ms + 300 } else { 0 };
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let members = open_members(&turns, &network, 2, 0, join_ms);
            turns.for_ms(stood_ms);
            let (_, heard) = watch_with(&members[0], history);
            turns.for_ms(50);
            heard.lock().unwrap().clear();
            network.unheard.lock().unwrap().push((2, 1));
            members[1]
                .declare_entity_on_wire(LOST, WireKey::literal(), None, ListenerAsk::token(()))
                .expect("the engine has liveliness");
            turns.for_ms(5);
            network.unheard.lock().unwrap().clear();
            let case = format!("JOINs each {join_ms} ms, stood {stood_ms} ms, history {history}");
            assert_eq!(*heard.lock().unwrap(), [""; 0], "CONTROL: {case}");
            let asks = standing_tokens_asks(&network);
            turns.for_ms(join_ms + 100);
            assert_eq!(*heard.lock().unwrap(), [LOST], "{case}");
            turns.for_ms(8 * join_ms);
            assert_eq!(*heard.lock().unwrap(), [LOST], "once, {case}");
            assert_eq!(standing_tokens_asks(&network), asks + 1, "{case}");
            for session in &members {
                SessionDrive::close(&**session);
            }
        }
    });
}

/// A session with a liveliness subscriber on each of thirty-two keys, two of them with a chunk that
/// begins with `@`, which no wildcard stands for, is told the token on each once, though the group lost
/// all thirty-two: a member's next JOIN has the session ask, and no key of it is one too many. So it is
/// whether the subscribers asked for history or not, and where the first answer is lost too. The
/// CONTROL is nothing told while the member is not heard. Turned red by an ask for the tokens of a part
/// of the subscribers' keys, or for none on the keys apart. Run under each seed of `SEEDS`.
#[test]
fn the_tokens_lost_on_each_of_many_keys_are_told() {
    const JOIN_MS: u64 = 1_000;
    let mut keys: Vec<String> = (0..30).map(|nth| format!("demo/many/{nth}")).collect();
    keys.extend(["demo/@one/many", "@two/many"].map(String::from));
    each_seed(|seed| {
        for (history, answer_lost) in [(false, false), (true, false), (false, true), (true, true)] {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let members = open_members(&turns, &network, 2, 0, JOIN_MS);
            turns.for_ms(3 * JOIN_MS + 300);
            let told: Vec<_> = keys
                .iter()
                .map(|key| watch_alive_with(&members[0], key, history))
                .collect();
            turns.for_ms(50);
            let of_each = || -> Vec<Vec<bool>> {
                told.iter()
                    .map(|told| told.lock().unwrap().clone())
                    .collect()
            };
            let case = format!("history {history}, answer lost {answer_lost}");
            network.unheard.lock().unwrap().push((2, 1));
            for key in &keys {
                says(&members[1], key);
            }
            turns.for_ms(5);
            assert_eq!(
                of_each(),
                vec![Vec::<bool>::new(); keys.len()],
                "CONTROL: {case}"
            );
            network.unheard.lock().unwrap().clear();
            if answer_lost {
                // Till the session asked, so its JOIN is heard and what the ask brings is not.
                let asks = asks_of(&network, 1);
                for _ in 0..2 * JOIN_MS {
                    if asks_of(&network, 1) > asks {
                        break;
                    }
                    turns.for_ms(1);
                }
                assert!(asks_of(&network, 1) > asks, "CONTROL: asked, {case}");
                network.unheard.lock().unwrap().push((2, 1));
                turns.for_ms(JOIN_MS / 2);
                network.unheard.lock().unwrap().clear();
            }
            turns.for_ms(8 * JOIN_MS);
            assert_eq!(of_each(), vec![vec![true]; keys.len()], "{case}");
            for session in &members {
                SessionDrive::close(&**session);
            }
        }
    });
}

/// A token whose end the group lost, one on its key told gone after it, and a third there, whose own
/// datagram the group loses too or not: the subscriber is told the key alive last, as the third stands.
/// So it is whether or not one came and went between. The CONTROLs are the ends told before. Turned red
/// by the third held as the first under another id, which tells nothing (`RemoteDeclPeer::heard`),
/// as only one its member said in a life that is over is. Run under each seed of `SEEDS`.
#[test]
fn a_token_on_the_key_of_one_whose_end_was_lost_is_told() {
    const KEY: &str = "demo/alive/again";
    const JOIN_MS: u64 = 1_000;
    each_seed(|seed| {
        for (between, comes) in [(true, true), (true, false), (false, true), (false, false)] {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let members = open_members(&turns, &network, 2, 0, JOIN_MS);
            turns.for_ms(3 * JOIN_MS + 300);
            let told = watch_alive(&members[0], KEY);
            turns.for_ms(50);
            let says = |heard: bool| {
                if !heard {
                    network.unheard.lock().unwrap().push((2, 1));
                }
                let token = members[1]
                    .declare_entity_on_wire(KEY, WireKey::literal(), None, ListenerAsk::token(()))
                    .expect("the engine has liveliness");
                turns.for_ms(5);
                network.unheard.lock().unwrap().clear();
                token.id
            };
            let first = says(true);
            assert_eq!(*told.lock().unwrap(), [true], "CONTROL: the first is told");
            network.unheard.lock().unwrap().push((2, 1));
            members[1].undeclare_entity(first);
            turns.for_ms(5);
            network.unheard.lock().unwrap().clear();
            if between {
                let second = says(true);
                members[1].undeclare_entity(second);
                turns.for_ms(5);
            }
            let ended = told.lock().unwrap().last() == Some(&false);
            assert_eq!(
                ended, between,
                "CONTROL: the second's end is told, the first's not"
            );
            says(comes);
            turns.for_ms(8 * JOIN_MS);
            let told = told.lock().unwrap();
            assert_eq!(
                told.last(),
                Some(&true),
                "between {between}, comes {comes}: {told:?}"
            );
            for session in &members {
                SessionDrive::close(&**session);
            }
        }
    });
}

/// A subscriber that asks for the tokens that stand is told them though the group loses the one
/// datagram of its ask, or of the answer, whether it is declared as its session joins or once that
/// stood: soon, and once. One that asks for none is told nothing of what stood where nothing was lost,
/// and once at most by an ask made again: of a member that may leave its group for an ask of the tokens
/// that stand they are asked for as those to come are, whose answer names no ask. The CONTROLs are the
/// same with nothing lost, where the group is asked but once by each: as the session joins and as it
/// meets those that stood, for their tokens too where the subscriber's ask left before that, and by the
/// subscriber. Turned red by an ask whose end nobody waits for (`GroupTx::note_heeds`), by one made again
/// though it was answered, as where the answer is read ahead of the note of its ask
/// (`group_step::tell_heeds`), or by none made again (`group_member.scxml`, `Awaited`). Run under each seed
/// of `SEEDS`.
#[test]
fn a_history_whose_ask_the_group_lost_is_asked_for_again() {
    use super::group_stack::Fate;
    const JOIN_MS: u64 = 1_000;
    const ASK: (u8, &str) = (2, "demo/alive/**");
    const ANSWER: (u8, &str) = (1, "demo/alive/1");
    each_seed(|seed| {
        for (stands, loses) in [false, true]
            .into_iter()
            .flat_map(|stands| [None, Some(ASK), Some(ANSWER)].map(|loses| (stands, loses)))
        {
            let case = format!("stands {stands}, loses {loses:?}");
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let first = open_members(&turns, &network, 1, 0, JOIN_MS);
            turns.for_ms(3 * JOIN_MS + 300);
            let mut config = member_config(2, GROUP);
            config.groups[0].profile.join_interval_ms = JOIN_MS;
            config.groups[0].profile.lease_ms = JOIN_MS * 4;
            let late = turns.open(&network, 2, config).expect("the member joins");
            if stands {
                turns.for_ms(3 * JOIN_MS + 300);
            }
            let left = Arc::new(Mutex::new(loses));
            let lost = Arc::clone(&left);
            *network.fate.lock().unwrap() = Some(Box::new(move |member, datagram| {
                let mut lost = lost.lock().unwrap();
                let bears =
                    |text: &str| datagram.windows(text.len()).any(|at| at == text.as_bytes());
                if lost.is_some_and(|(of, text)| of == member && bears(text)) {
                    *lost = None;
                    Fate::Lost
                } else {
                    Fate::Carried
                }
            }));
            // Its ask is the first that bears the key.
            let (_, heard) = watch(&late);
            let (_, unasked) = watch_with(&late, false);
            turns.for_ms(JOIN_MS + JOIN_MS / 2);
            assert_eq!(*left.lock().unwrap(), None, "CONTROL: {case}");
            assert_eq!(*heard.lock().unwrap(), [key_of(1)], "{case}");
            turns.for_ms(8 * JOIN_MS);
            assert_eq!(*heard.lock().unwrap(), [key_of(1)], "once, {case}");
            let most = usize::from(loses.is_some());
            assert!(unasked.lock().unwrap().len() <= most, "{case}");
            let asks = asks_that_stand_of(&network, 2);
            // One of what is not a token is made as the session joins and one as it meets the first, and
            // the subscriber's is one. Met behind the subscriber's ask, the first is asked for its tokens
            // beside the rest, which a lost ask of the subscriber's is made again by. An answer that was
            // lost shows as a hole, for which both are asked again.
            let met = if stands { 1 } else { 2 };
            let again = match loses {
                Some(ANSWER) => 2,
                Some(_) if stands => 2,
                _ => 0,
            };
            assert_eq!(asks, 2 + met + again, "{case}");
            for session in [&first[0], &late] {
                SessionDrive::close(&**session);
            }
        }
    });
}

/// A member whose socket took nothing for longer than its lease, so that the others let go of it,
/// says a JOIN ahead of the first value it has room for, made before the member steps again: every
/// value is heard, behind the one JOIN, which is said again 200 ms on. So where it kept putting all the while and where it did not,
/// where a beacon came due meanwhile and where the KeepAlives alone did. The CONTROL is the member
/// let go of. Turned red by a JOIN the socket refused that waits for the next step
/// (`GroupTx::join_if_awaited`), or by a KeepAlive refused that owes none (`GroupTx::own_sends`). Run
/// under each seed of `SEEDS`.
#[cfg(all(feature = "push", feature = "group-host"))]
#[test]
fn a_member_that_was_silent_for_its_lease_joins_ahead_of_its_first_value() {
    use wz_capi_port::PeerLists;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sink::SampleRef;
    const LEASE_MS: u64 = 4_000;
    each_seed(|seed| {
        for (join_ms, puts_on) in [
            (LEASE_MS / 4, false),
            (LEASE_MS / 4, true),
            (LEASE_MS * 10, false),
            (LEASE_MS * 10, true),
        ] {
            let case = format!("a JOIN each {join_ms} ms, puts all the while {puts_on}");
            let turns = Turns::new(seed);
            turns.spend_idle_waits();
            let network = Arc::new(Network::default());
            let opened = [1, 2].map(|member| {
                let mut config = member_config(member, GROUP);
                config.groups[0].profile.join_interval_ms = join_ms;
                config.groups[0].profile.lease_ms = LEASE_MS;
                turns
                    .open(&network, member, config)
                    .expect("the member joins")
            });
            let [said, hears] = &opened;
            let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
            let into = Arc::clone(&heard);
            let sink = wz_capi_port::SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                into.lock().unwrap().extend_from_slice(sample.payload);
            });
            hears
                .declare_entity_on_wire(
                    "demo/value",
                    WireKey::literal(),
                    None,
                    ListenerAsk::subscriber(Locality::Any, sink),
                )
                .expect("a session with ids left declares");
            let options = PublishOptions::put().with_locality(Locality::Remote);
            let put = |value: u8| {
                said.publish_on_wire_all("demo/value", &WireKey::literal(), &[value], &options)
            };
            turns.until("the members to meet", || {
                opened.iter().all(|m| m.group_member_zids().len() == 1)
            });
            turns.for_ms(LEASE_MS / 2);
            network.full.lock().unwrap().push(1);
            let mut let_go = false;
            for _ in 0..(2 * LEASE_MS).div_ceil(TURN_MS) {
                if puts_on {
                    let _ = put(0);
                }
                turns.turn();
                let_go |= said.group_member_zids().is_empty();
            }
            assert!(hears.group_member_zids().is_empty(), "CONTROL: {case}");
            assert_eq!(let_go, puts_on, "CONTROL: {case}");
            heard.lock().unwrap().clear();
            let since = network.datagrams.lock().unwrap().len();
            network.full.lock().unwrap().clear();
            network.writable(1);
            for value in 1..=3 {
                put(value).expect("a put the group has room for");
            }
            let joins = || joins_alone(&network, 1, since);
            assert_eq!(joins(), 1, "{case}");
            turns.for_ms(LEASE_MS / 8);
            assert_eq!(*heard.lock().unwrap(), [1, 2, 3], "{case}");
            assert_eq!(joins(), 2, "{case}");
            for session in &opened {
                SessionDrive::close(&**session);
            }
        }
    });
}

/// A group's lease in the scenes of a node silent past it.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_group_tokens_first,
    wz_owes_answers
))]
const SILENT_LEASE_MS: u64 = 4_000;

/// How long their puts that may be dropped wait for room.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_group_tokens_first,
    wz_owes_answers
))]
const SILENT_DROP_US: u64 = 10_000;

/// A node that holds a token on each of `keys`, whose socket took nothing for longer than its lease at the
/// address it had and takes datagrams again from here on, before the node steps: the member that stayed
/// and let go of it, the node, and how many datagrams were sent as its room came. Each declares first what
/// `declares` has it, which may open more members, and the one that stayed does `tells` as the silence ends.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_group_tokens_first,
    wz_owes_answers
))]
fn silent_past_its_lease(
    turns: &Turns,
    network: &Arc<Network>,
    keys: &[&str],
    declares: impl FnOnce(&WorldMember, &EngineHold<WorldMember>),
    tells: impl FnOnce(&WorldMember),
) -> ([EngineHold<WorldMember>; 2], usize) {
    use wz_capi_port::PeerLists;

    let [stays, node] = [1, 2].map(|member| {
        let mut config = member_config(member, GROUP);
        config.tx_queue.wait_before_drop_us = SILENT_DROP_US;
        config.groups[0].profile.join_interval_ms = SILENT_LEASE_MS / 4;
        config.groups[0].profile.lease_ms = SILENT_LEASE_MS;
        (turns.open(network, member, config)).expect("the member joins")
    });
    declares(&stays, &node);
    for key in keys {
        says(&node, key);
    }
    turns.until("the members to meet", || {
        !stays.group_member_zids().is_empty() && !node.group_member_zids().is_empty()
    });
    turns.for_ms(OPENING_MS);
    let met = stays.group_member_zids().len();
    network.full.lock().unwrap().push(2);
    turns.for_ms(2 * SILENT_LEASE_MS);
    assert_eq!(
        stays.group_member_zids().len(),
        met - 1,
        "CONTROL: let go of"
    );
    tells(&stays);
    let sent = network.datagrams.lock().unwrap().len();
    network.full.lock().unwrap().clear();
    network.writable(2);
    ([stays, node], sent)
}

/// A get that ends a node's silence past its lease, whose send the JOIN goes ahead of, leaves behind the
/// tokens the node holds, blocking or droppable. The CONTROL is that it was issued. Turned red by a JOIN
/// that ends such a silence and has nothing wait for the tokens (`GroupTx::join_at_once`), or by a get that
/// gives a group up where its own JOIN has it wait. Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_group_tokens_first,
    wz_owes_answers
))]
#[test]
fn a_get_that_ends_a_silence_past_the_lease_goes_behind_the_tokens_its_node_holds() {
    use wz_capi_port::{GetOf, GetOrder, ReplyCallback};
    use wz_session_core::locality::Locality;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::reply_sink::ReplyRef;

    const KEYS: [&str; 2] = ["demo/alive/1", "demo/alive/2"];
    each_seed(|seed| {
        for congestion in [CongestionControl::Block, CongestionControl::Drop] {
            let case = format!("{congestion:?}, seed {seed:#x}");
            let turns = Turns::new(seed);
            turns.spend_idle_waits();
            let network = Arc::new(Network::default());
            let (sessions, sent) =
                silent_past_its_lease(&turns, &network, &KEYS, |_, _| {}, |_| {});
            let mut opts = QueryOptions::get().with_congestion_control(congestion);
            opts.allowed_destination = Locality::Remote;
            opts.timeout_ms = 1_000;
            let issued = sessions[1].issue_get(
                &GetOrder::plain("demo/asked", &WireKey::literal(), GetOf::Query(opts.ask())),
                None,
                ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
            );
            assert_eq!(issued, Ok(1), "CONTROL: it leaves, {case}");
            let mut said = said_since(&network, sent);
            said.retain(|said| said != "join");
            assert_eq!(said, ["demo/alive/1", "demo/alive/2", "get"], "{case}");
            for session in sessions {
                SessionDrive::close(&*session);
            }
        }
    });
}

/// What a node says first once its socket takes datagrams again, silent for longer than its lease at the
/// address it had, so that the others let go of it, is the JOIN they know it anew by, the tokens it holds
/// and then its first value: one its program puts before the node steps again, one a callback puts in
/// that step, and one put behind it. The value is sent, heard once and counted lost nowhere. The
/// CONTROLs are the node let go of, and a node that holds no token, whose value goes right behind the
/// JOIN. Turned red by a JOIN that ends such a silence and has nothing wait for the tokens
/// (`GroupTx::join_at_once`), or by a put that sends that JOIN and is dropped behind it
/// (`GroupTx::settle_join`). Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_group_tokens_first,
    wz_owes_answers
))]
#[test]
fn a_node_silent_past_its_lease_says_its_tokens_ahead_of_its_first_value() {
    use wz_capi_port::{FanoutError, SubscriberSink};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::sink::SampleRef;

    const KEYS: [&str; 2] = ["demo/alive/1", "demo/alive/2"];
    const VALUE: &str = "demo/value";
    const TELLS: &str = "demo/tells";

    /// Who ends the silence.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Ends {
        Program,
        Callback,
        Step,
    }

    fn put(session: &WorldMember, key: &str, congestion: CongestionControl) -> Option<FanoutError> {
        let options = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(congestion);
        let sent = session.publish_on_wire_all(key, &WireKey::literal(), &[1], &options);
        sent.err()
    }
    each_seed(|seed| {
        let mut wrong = Vec::new();
        for (ends, congestion, holds) in [Ends::Program, Ends::Callback, Ends::Step]
            .into_iter()
            .flat_map(|ends| {
                [CongestionControl::Drop, CongestionControl::Block].map(|of| (ends, of))
            })
            .flat_map(|(ends, of)| [true, false].map(|holds| (ends, of, holds)))
        {
            let case = format!("{ends:?}, {congestion:?}, holds {holds}, seed {seed:#x}");
            let turns = Turns::new(seed);
            turns.spend_idle_waits();
            let network = Arc::new(Network::default());
            let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
            let answered: Arc<Mutex<Option<Option<FanoutError>>>> = Arc::default();
            let keys = if holds { &KEYS[..] } else { &[] };
            let declares = |stays: &WorldMember, node: &EngineHold<WorldMember>| {
                let into = Arc::clone(&heard);
                let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    into.lock().unwrap().extend_from_slice(sample.payload);
                });
                let ask = ListenerAsk::subscriber(Locality::Any, sink);
                (stays.declare_entity_on_wire(VALUE, WireKey::literal(), None, ask))
                    .expect("a session with ids left declares");
                let (told, session) = (Arc::clone(&answered), EngineHold::downgrade(node));
                let sink = SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    let node = session.upgrade().expect("it is open");
                    *told.lock().unwrap() = Some(put(&node, VALUE, congestion));
                });
                let ask = ListenerAsk::subscriber(Locality::Any, sink);
                (node.declare_entity_on_wire(TELLS, WireKey::literal(), None, ask))
                    .expect("a session with ids left declares");
            };
            let tells = |stays: &WorldMember| {
                if ends == Ends::Callback {
                    let sent = put(stays, TELLS, CongestionControl::Block);
                    assert_eq!(sent, None, "CONTROL: {case}");
                }
            };
            let ([stays, node], sent) =
                silent_past_its_lease(&turns, &network, keys, declares, tells);
            #[cfg(feature = "link-facts")]
            let lost = lost_by(&node);
            let answer = match ends {
                Ends::Program => put(&node, VALUE, congestion),
                Ends::Callback => {
                    turns.turn();
                    answered.lock().unwrap().take().expect("CONTROL: it ran")
                }
                Ends::Step => {
                    turns.turn();
                    put(&node, VALUE, congestion)
                }
            };
            turns.for_ms(SILENT_LEASE_MS / 2);

            let said = said_since(&network, sent);
            let value = said.iter().position(|said| said == "value");
            let ahead = said[..value.unwrap_or(said.len())].iter();
            let held = keys.iter().copied();
            let ordered = said.first().is_some_and(|said| said == "join")
                && ahead
                    .map(String::as_str)
                    .filter(|said| *said != "join")
                    .eq(held);
            #[cfg(feature = "link-facts")]
            let lost = lost_by(&node) - lost;
            #[cfg(not(feature = "link-facts"))]
            let lost = 0;
            let heard = heard.lock().unwrap().clone();
            if !ordered || answer.is_some() || heard != [1] || lost != 0 {
                wrong.push(format!(
                    "{said:?}, answered {answer:?}, heard {heard:?}, lost {lost}: {case}"
                ));
            }
            for session in [stays, node] {
                SessionDrive::close(&*session);
            }
        }
        assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
    });
}

/// A reply a callback makes in the step that ends its node's silence past the lease leaves once, behind
/// the JOIN and the tokens the node holds. The CONTROLs are a node that holds none, and the query, which a
/// group with a third member is asked. Turned red by a JOIN that
/// ends such a silence and has nothing wait for the tokens (`GroupTx::join_at_once`), or by a reply lost
/// behind it. Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_group_tokens_first,
    wz_owes_answers
))]
#[test]
fn a_reply_that_ends_a_silence_past_the_lease_goes_behind_the_tokens_its_node_holds() {
    use wz_capi_port::{GetOf, GetOrder, ReplyCallback};
    use wz_session_core::locality::Locality;
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::query_sink::{AnswerParts, QueryRef, ReplyOut};
    use wz_session_core::reply_sink::ReplyRef;

    const KEYS: [&str; 2] = ["demo/alive/1", "demo/alive/2"];
    const SERVED: &str = "demo/served";
    each_seed(|seed| {
        for keys in [&KEYS[..], &[]] {
            let case = format!("{keys:?}, seed {seed:#x}");
            let turns = Turns::new(seed);
            turns.spend_idle_waits();
            let network = Arc::new(Network::default());
            let third = Mutex::new(None);
            let declares = |_: &WorldMember, node: &EngineHold<WorldMember>| {
                let opened = turns.open(&network, 3, member_config(3, GROUP));
                *third.lock().unwrap() = Some(opened.expect("the member joins"));
                let answer = |query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
                    (out.send(AnswerParts::keyed(query.keyexpr, b"served")))
                        .expect("a reply on the query's own key");
                };
                let sink = super::answering(node, answer);
                let ask = ListenerAsk::queryable(Locality::Remote, false, false, sink);
                (node.declare_entity_on_wire(SERVED, WireKey::literal(), None, ask))
                    .expect("the engine has queryables");
            };
            let asks = |stays: &WorldMember| {
                let mut opts = QueryOptions::get();
                opts.allowed_destination = Locality::Remote;
                opts.timeout_ms = 1_000;
                let issued = stays.issue_get(
                    &GetOrder::plain(SERVED, &WireKey::literal(), GetOf::Query(opts.ask())),
                    None,
                    ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
                );
                assert_eq!(issued, Ok(1), "CONTROL: {case}");
            };
            let (sessions, sent) = silent_past_its_lease(&turns, &network, keys, declares, asks);
            turns.for_ms(SILENT_LEASE_MS / 2);
            let mut said = said_since(&network, sent);
            assert_eq!(said.first().map(String::as_str), Some("join"), "{case}");
            said.retain(|said| said != "join");
            let mut expected = keys.to_vec();
            expected.push("reply");
            // The tokens are said once more behind a beacon to come, for a member that lost them.
            said.truncate(expected.len());
            assert_eq!(said, expected, "{case}");
            let third = third.lock().unwrap().take();
            for session in sessions.into_iter().chain(third) {
                SessionDrive::close(&*session);
            }
        }
    });
}

/// A reply leaves once, at whichever of its reads of the clock its node finds itself kept from running for
/// longer than its lease: one that says the JOIN itself is held back by no token behind it. The CONTROL is
/// how many reads were tried. Turned red by a reply its own JOIN holds back (`GroupTx::goes_once`).
#[cfg(all(
    wz_group_beside,
    wz_keeps_between,
    feature = "keep-alive-after-send",
    feature = "listen",
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "query-replies-with-final",
    wz_group_tokens_first,
    wz_owes_answers
))]
#[test]
fn a_reply_leaves_at_whichever_read_of_the_clock_a_silence_past_the_lease_ends() {
    use wz_capi_port::{GetOf, GetOrder, PeerLists, ReplyCallback};
    use wz_session_core::locality::Locality;
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::query_sink::{AnswerParts, QueryRef, ReplyOut};
    use wz_session_core::reply_sink::ReplyRef;

    const SERVED: &str = "demo/served";
    let turns = Turns::new(wz_host_test_support::seeds::SEEDS[0]);
    let network = Arc::new(Network::default());
    let sessions = [1, 2].map(|member| {
        (turns.open(&network, member, member_config(member, GROUP))).expect("the member joins")
    });
    let [asks, node] = &sessions;
    says(node, "demo/alive/1");
    // What the program was told of each: the end of an answer short of one says so by an Err of its own.
    let told = Arc::new(Mutex::new(Vec::new()));
    let into = Arc::clone(&told);
    let answer = move |query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
        let sent = out.send(AnswerParts::keyed(query.keyexpr, b"served"));
        into.lock().unwrap().push(sent);
    };
    let sink = super::answering(node, answer);
    let ask = ListenerAsk::queryable(Locality::Remote, false, false, sink);
    (node.declare_entity_on_wire(SERVED, WireKey::literal(), None, ask))
        .expect("the engine has queryables");
    let (mut reads, mut wrong) = (0, Vec::new());
    loop {
        turns.until("the members to meet", || {
            sessions.iter().all(|of| of.group_member_zids().len() == 1)
        });
        // Nothing under way, and the get before this one over.
        turns.for_ms(1_700);
        let sent = network.datagrams.lock().unwrap().len();
        let mut opts = QueryOptions::get();
        opts.allowed_destination = Locality::Remote;
        opts.timeout_ms = 1_000;
        let issued = asks.issue_get(
            &GetOrder::plain(SERVED, &WireKey::literal(), GetOf::Query(opts.ask())),
            None,
            ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
        );
        assert_eq!(issued, Ok(1), "CONTROL: {reads}");
        let came = turns.turns_stalled(6, reads, 25_000);
        turns.for_ms(200);
        let said = said_since(&network, sent);
        let told = core::mem::take(&mut *told.lock().unwrap());
        if told != [Ok(())] || said.iter().filter(|said| *said == "reply").count() != 1 {
            wrong.push((reads, told, said));
        }
        if !came {
            break;
        }
        reads += 1;
    }
    assert!(reads > 10, "CONTROL: {reads}");
    assert!(wrong.is_empty(), "of {reads}: {wrong:?}");
    for session in sessions {
        SessionDrive::close(&*session);
    }
}

/// A token declared in a silence past its node's lease, which the full socket refused, is said once, by the
/// put that ends the silence, and its end as it is undeclared before the node steps: the group holds what
/// was said ahead of a value as told. Turned red by a walk that says a token the group was never told and
/// leaves it untold (`replay::tell_group_again`), whose end no member hears, or which the row says anew.
/// Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_group_tokens_first,
    wz_owes_answers
))]
#[test]
fn a_token_declared_in_a_silence_past_the_lease_is_said_once_and_ended() {
    use wz_session_core::publish_options::PublishOptions;

    const KEYS: [&str; 2] = ["demo/alive/1", "demo/alive/2"];
    const NEW: &str = "demo/alive/3";
    each_seed(|seed| {
        for ends in [true, false] {
            let case = format!("undeclared {ends}, seed {seed:#x}");
            let turns = Turns::new(seed);
            turns.spend_idle_waits();
            let network = Arc::new(Network::default());
            let (held, row) = (Mutex::new(None), Mutex::new(None));
            let (sessions, sent) = silent_past_its_lease(
                &turns,
                &network,
                &KEYS,
                |_, node| *held.lock().unwrap() = Some(EngineHold::downgrade(node)),
                |_| {
                    let node = held.lock().unwrap().take().expect("it was lent");
                    let node = node.upgrade().expect("it is open");
                    let ask = ListenerAsk::token(());
                    let token = node.declare_entity_on_wire(NEW, WireKey::literal(), None, ask);
                    *row.lock().unwrap() = Some(token.expect("the engine has liveliness").id);
                },
            );
            let node = &sessions[1];
            let options = PublishOptions::put();
            (node.publish_on_wire_all("demo/value", &WireKey::literal(), &[1], &options))
                .expect("it is sent");
            let mut expected = vec!["join", KEYS[0], KEYS[1], NEW, "value"];
            assert_eq!(said_since(&network, sent), expected, "{case}");
            if ends {
                node.undeclare_entity(row.lock().unwrap().take().expect("it was declared"));
                // An end is said behind its declaration, for a member that lost that.
                expected.extend([NEW, "gone"]);
            }
            turns.for_ms(OPENING_MS);
            expected.retain(|said| *said != "join");
            let mut said = said_since(&network, sent);
            said.retain(|said| said != "join");
            // Every token that stands is said once more behind a beacon to come, for a member that lost it.
            said.truncate(expected.len());
            assert_eq!(said, expected, "{case}");
            for session in sessions {
                SessionDrive::close(&*session);
            }
        }
    });
}

/// A put that may be dropped, made in a silence past its node's lease, whose socket has room only as the
/// put's wait ends: the JOIN goes, and the put, which has no wait left for the tokens behind it, is told
/// dropped and counted so once, and the next goes behind them. The CONTROL is the time the put took.
/// Turned red by a put offered the link behind the JOIN that held it back, counted there and again as it
/// is given up (`GroupTx::settle_join`). Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_group_tokens_first,
    wz_owes_answers
))]
#[test]
fn a_put_given_up_behind_the_join_that_ends_a_silence_is_counted_once() {
    use wz_capi_port::FanoutError;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;

    const KEYS: [&str; 2] = ["demo/alive/1", "demo/alive/2"];
    each_seed(|seed| {
        let turns = Turns::new(seed);
        turns.spend_idle_waits();
        let network = Arc::new(Network::default());
        let (sessions, sent) = silent_past_its_lease(&turns, &network, &KEYS, |_, _| {}, |_| {});
        let node = &sessions[1];
        network.full.lock().unwrap().push(2);
        turns.room_comes_after(SILENT_DROP_US, &network, 2);
        let put = || {
            let options = PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Drop);
            node.publish_on_wire_all("demo/value", &WireKey::literal(), &[1], &options)
        };
        #[cfg(feature = "link-facts")]
        let lost = lost_by(node);
        #[cfg(feature = "transport-stats")]
        let dropped = node.transport_stats().tx.n_dropped;
        let from_us = turns.now_us();
        let given_up = put();
        assert_eq!(
            turns.now_us() - from_us,
            SILENT_DROP_US,
            "CONTROL: {seed:#x}"
        );
        assert_eq!(given_up, Err(FanoutError::HeldConduit), "{seed:#x}");
        #[cfg(feature = "link-facts")]
        assert_eq!(lost_by(node) - lost, 1, "{seed:#x}");
        #[cfg(feature = "transport-stats")]
        assert_eq!(
            node.transport_stats().tx.n_dropped - dropped,
            1,
            "{seed:#x}"
        );
        assert_eq!(said_since(&network, sent), ["join"], "{seed:#x}");
        assert_eq!(put(), Ok(0), "{seed:#x}");
        let said = said_since(&network, sent);
        let expected = ["join", "demo/alive/1", "demo/alive/2", "value"];
        assert_eq!(said, expected, "{seed:#x}");
        for session in sessions {
            SessionDrive::close(&*session);
        }
    });
}

/// A zenoh-pico node that lost what it opened with: its frames name an address no session knows.
#[cfg(all(feature = "connectivity", feature = "query", feature = "queryable"))]
struct Unmet {
    /// Whose id it has, and the address it sends from.
    id: u8,
    from: String,
    /// The next number of its reliable channel.
    next: u8,
    /// The sessions it heard a JOIN of, before which it drops what one sends
    /// (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
    /// `_Z_INFO("Dropping _Z_FRAME from unknown peer");`).
    knows: Vec<u8>,
    /// Up to where of the group's datagrams it read.
    at: usize,
    /// Whether the network loses what it says.
    unheard: bool,
}

#[cfg(all(feature = "connectivity", feature = "query", feature = "queryable"))]
impl Unmet {
    /// The key of its queryable, and what it answers.
    const ASKED: &'static str = "demo/asked";
    const ANSWER: &'static [u8] = b"answer";

    /// Node `id` as it opens at `from`, which hears the group from here on.
    fn opens(network: &Network, id: u8, from: String) -> Self {
        Self {
            id,
            from,
            next: 2,
            knows: Vec::new(),
            at: network.datagrams.lock().unwrap().len(),
            unheard: false,
        }
    }

    /// Hand `datagram` to each session.
    fn hands(&self, network: &Network, datagram: &[u8]) {
        if self.unheard {
            return;
        }
        let joined = network.joined.lock().unwrap();
        let sessions: Vec<_> = joined.iter().map(|joined| joined.member).collect();
        drop(joined);
        for session in sessions {
            hand_in_from(network, session, &self.from, datagram);
        }
    }

    /// Say `said` in the frame that is its next.
    fn says(&mut self, network: &Network, said: impl FnOnce(u64) -> Vec<u8>) {
        self.hands(network, &said(u64::from(self.next)));
        self.next += 1;
    }

    /// Take what the sessions sent since and answer it: an Interest by a JOIN ahead of what it declares
    /// (`vendor/zenoh-pico/src/session/interest.c` @ `// Push a join in case it's a new node`), and a
    /// query by its answer, which names no JOIN.
    fn turn(&mut self, network: &Network) {
        use wz_session_core::frame_encode::{
            encode_frame_with_declare, encode_frame_with_response, encode_frame_with_response_final,
        };
        use wz_session_core_test_support as fx;
        let (mut interests, mut queries) = (Vec::new(), Vec::new());
        {
            let datagrams = network.datagrams.lock().unwrap();
            for (from, datagram) in &datagrams[self.at..] {
                walk_datagram(datagram, |message| match message {
                    None => self.knows.push(*from),
                    Some(_) if !self.knows.contains(from) => {}
                    Some(NetworkMessage::Interest(asked)) if asked.c() || asked.f() => {
                        interests.push(asked.interest_id);
                    }
                    Some(NetworkMessage::Request(asked)) => queries.push(asked.rid),
                    Some(_) => {}
                });
            }
            self.at = datagrams.len();
        }
        for id in interests {
            self.hands(network, &beacon_at(self.id, self.next));
            let queryable = fx::decl_queryable(1, 0, Some(Self::ASKED));
            let declares = fx::declare_envelope_decl_queryable(queryable);
            self.says(network, |sn| encode_frame_with_declare(sn, declares, true));
            let ends = fx::declare_envelope_decl_final_with_interest(id);
            self.says(network, |sn| encode_frame_with_declare(sn, ends, true));
        }
        for id in queries {
            let key = wz_session_core::wire_key::WireKey::literal(Self::ASKED).expect("a key");
            let reply =
                wz_session_core::response_build::ResponseReplyBuilder::new(id, key, Self::ANSWER)
                    .build()
                    .expect("a reply");
            self.says(network, |sn| encode_frame_with_response(sn, reply, true));
            let ends = wz_session_core::query::response_final_for(id);
            self.says(network, |sn| {
                encode_frame_with_response_final(sn, ends, true)
            });
        }
    }
}

/// A node of zenoh-pico whose first JOIN and declarations a network lost answers what a session asks
/// its group, where another member stands, from an address the session holds no member at, and its next
/// JOIN is an interval of 2,500 ms behind the first. Its frames have the session ask the group again,
/// behind a JOIN of its own, and the node answers any Interest by a JOIN first: it is a member, and each
/// get it is asked is answered, soon after its first frame, whenever the session's own beacon falls. The
/// CONTROLs are that the session knows the other member alone before that frame, and how often one came
/// well ahead of the node's next JOIN. Turned red by a frame of no member dropped with nothing asked
/// (`MulticastDispatcher::admit_head_of`), or by an ask the group is not asked as no member owes one
/// (`MulticastDispatcher::takes_ask`). Run under each seed of `SEEDS`.
#[cfg(all(feature = "connectivity", feature = "query", feature = "queryable"))]
#[test]
fn a_node_whose_join_was_lost_is_drawn_out_by_the_frames_it_sends() {
    is_drawn_out(None);
}

/// [`a_node_whose_join_was_lost_is_drawn_out_by_the_frames_it_sends`] of a node that was a member until
/// its network was cut for 300 ms, beside no other: it opens again at another address while its row of
/// before stands, by the id it had and, as zenoh-pico does where no id is set, by another.
#[cfg(all(feature = "connectivity", feature = "query", feature = "queryable"))]
#[test]
fn a_member_that_returns_with_its_join_lost_is_drawn_out_by_the_frames_it_sends() {
    is_drawn_out(Some(STOCK));
    is_drawn_out(Some(STOCK - 1));
}

/// The node is met beside another member, or where `was`, the member of that id it was before, stands at
/// the address it left.
#[cfg(all(feature = "connectivity", feature = "query", feature = "queryable"))]
fn is_drawn_out(was: Option<u8>) {
    use wz_capi_port::{GetOf, PeerLists};
    use wz_session_core::locality::Locality;
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::reply_sink::ReplyKind;
    const JOIN_MS: u64 = 2_500;
    const CUT_MS: u64 = 300;
    const LOST_MS: u64 = 200;
    /// How long after the node's first frame it is a member.
    const DRAWN_MS: u64 = 200;
    /// How long a get waits, and up to when one is asked: it ends ahead of the node's next JOIN.
    const GET_MS: u32 = 300;
    const ASKS_UNTIL_MS: u64 = JOIN_MS - 100 - GET_MS as u64;
    each_seed(|seed| {
        let mut wrong = Vec::new();
        let mut came = 0;
        for past_beacon_ms in (0..JOIN_MS).step_by(500) {
            let case = format!("was {was:?}, {past_beacon_ms}, seed {seed:#x}");
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let count = if was.is_some() { 1 } else { 2 };
            let members = (1..=count).map(|member| {
                let mut config = member_config(member, GROUP);
                config.groups[0].profile.join_interval_ms = JOIN_MS;
                config.groups[0].profile.lease_ms = 4 * JOIN_MS;
                turns.open(&network, member, config).expect("it joins")
            });
            let members: Vec<_> = members.collect();
            let session = &members[0];
            turns.for_ms(2 * JOIN_MS + past_beacon_ms);
            if let Some(was) = was {
                // It said all it holds, so nothing of it is asked for again.
                let mut member = Unmet::opens(&network, was, "udp/192.0.3.1:7447".to_owned());
                member.hands(&network, &beacon_at(was, member.next));
                for _ in 0..2 * JOIN_MS {
                    turns.turn_of(3, 1);
                    member.turn(&network);
                }
                turns.for_ms(CUT_MS);
            }
            // What the node says before, and what is said to it, is lost.
            turns.for_ms(LOST_MS);
            let mut node = Unmet::opens(&network, STOCK, super::group_stack::source(STOCK));
            let mut ask = QueryOptions::get();
            ask.allowed_destination = Locality::Remote;
            ask.timeout_ms = GET_MS;
            // One that returned by its id is the node that was there.
            let known = if was == Some(STOCK) { 1 } else { 2 };
            let mut first = None;
            let mut gets = Vec::new();
            for ms in LOST_MS..JOIN_MS - 100 {
                if ms % 50 == 0 && ms < ASKS_UNTIL_MS {
                    let of = GetOf::Query(ask.ask());
                    gets.push((ms, get(session, Unmet::ASKED, of)));
                }
                turns.turn_of(3, 1);
                let was = node.next;
                node.turn(&network);
                if was == 2 && node.next != 2 {
                    first = Some(ms);
                    let knows = session.group_member_zids().len();
                    assert_eq!(knows, 1, "CONTROL: {case}");
                }
                if first.is_some_and(|first| ms == first + DRAWN_MS)
                    && session.group_member_zids().len() != known
                {
                    wrong.push(format!("no member: {case}"));
                }
            }
            turns.turn_of(3, 1);
            for member in &members {
                SessionDrive::close(&**member);
            }
            let Some(first) = first.filter(|first| first + DRAWN_MS < ASKS_UNTIL_MS) else {
                continue;
            };
            came += 1;
            // What a get heard stays as its session closed.
            for (ms, heard) in gets.iter().filter(|(ms, _)| *ms > first + DRAWN_MS) {
                let heard = heard.lock().unwrap().0.clone();
                // By another id the member it was stands for its lease, and answers nothing in the time.
                let mut all = vec![(ReplyKind::Put, Unmet::ANSWER.to_vec())];
                if was.is_some_and(|was| was != STOCK) {
                    all.push((ReplyKind::Err, b"Timeout".to_vec()));
                }
                if heard != all {
                    wrong.push(format!("{ms}, first {first}, {heard:?}: {case}"));
                }
            }
        }
        assert!(came >= 3, "CONTROL: {came}, seed {seed:#x}");
        assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
    });
}

/// A member of zenoh-pico whose network was cut for 300 ms opens again at another address, and the group
/// loses what it says for 200 ms, its JOIN and its declarations in it. It reads nothing of a session it
/// heard no JOIN of, and says nothing of itself before its own next JOIN, which does not come here. What
/// the session asks goes behind a JOIN once the member it was leaves a get with no word, so each get
/// asked from [`ANSWERED_MS`] after its return on is answered, whenever the session's own beacon falls,
/// and though it hears nothing either until the first such JOIN went. It returns by the id it had and, as
/// zenoh-pico does where no id is set, by another. The CONTROLs are that it answers before the cut, and
/// how often the session's next beacon is further away than that. Turned red by a get asked behind no
/// JOIN where an earlier one went unanswered (`MulticastDispatcher::asks_members`), or by one JOIN alone.
/// Run under each seed of `SEEDS`.
#[cfg(all(feature = "connectivity", feature = "query", feature = "queryable"))]
#[test]
fn a_member_back_from_a_cut_answers_soon_whenever_the_next_beacon_is() {
    use wz_capi_port::GetOf;
    use wz_session_core::locality::Locality;
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::reply_sink::ReplyKind;
    const JOIN_MS: u64 = 2_500;
    const CUT_MS: u64 = 300;
    const LOST_MS: u64 = 200;
    const DEAF_MS: u64 = 300;
    const ANSWERED_MS: u64 = 900;
    const ASKS_EACH_MS: u64 = 100;
    const ASKS_UNTIL_MS: u64 = 2_000;
    /// How long a get waits: by another id the member it was owes each an end for its lease.
    const GET_MS: u32 = 1_000;
    let mut ask = QueryOptions::get();
    ask.allowed_destination = Locality::Remote;
    ask.timeout_ms = GET_MS;
    let answers = |heard: &Heard| {
        let heard = heard.lock().unwrap();
        heard.0.iter().any(|(kind, _)| *kind == ReplyKind::Put)
    };
    let scenes = [STOCK, STOCK - 1].into_iter().flat_map(|was| {
        [0, DEAF_MS].into_iter().flat_map(move |deaf_ms| {
            (0..JOIN_MS)
                .step_by(250)
                .map(move |past_ms| (was, deaf_ms, past_ms))
        })
    });
    let scenes: Vec<_> = scenes.collect();
    each_seed(|seed| {
        let (mut wrong, mut far) = (Vec::new(), 0);
        for &(was, deaf_ms, past_ms) in &scenes {
            let case = format!("was {was}, deaf {deaf_ms}, {past_ms}, seed {seed:#x}");
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let mut config = member_config(1, GROUP);
            config.groups[0].profile.join_interval_ms = JOIN_MS;
            config.groups[0].profile.lease_ms = 4 * JOIN_MS;
            let session = turns.open(&network, 1, config).expect("it joins");
            let asks = || get(&session, Unmet::ASKED, GetOf::Query(ask.ask()));
            let mut member = Unmet::opens(&network, was, "udp/192.0.3.1:7447".to_owned());
            member.hands(&network, &beacon_at(was, member.next));
            let (mut beacons, mut beacon_ms) = (0, 0);
            let mut before = Vec::new();
            let asks_from_ms = 2 * JOIN_MS + past_ms;
            let cut_from_ms = asks_from_ms + JOIN_MS / 2;
            for ms in 0..cut_from_ms {
                if ms >= asks_from_ms && ms % ASKS_EACH_MS == 0 && before.len() < 5 {
                    before.push(asks());
                }
                turns.turn_of(3, 1);
                member.turn(&network);
                let left = network.beacons.lock().unwrap().len();
                if left != beacons {
                    (beacons, beacon_ms) = (left, ms);
                }
            }
            assert!(before.iter().all(answers), "CONTROL: {case}");
            turns.for_ms(CUT_MS);
            far += usize::from(beacon_ms + JOIN_MS > cut_from_ms + CUT_MS + ANSWERED_MS);
            let mut node = Unmet::opens(&network, STOCK, super::group_stack::source(STOCK));
            let mut gets = Vec::new();
            for ms in 0..ASKS_UNTIL_MS + u64::from(GET_MS) + 100 {
                if ms < ASKS_UNTIL_MS && ms % ASKS_EACH_MS == 0 {
                    gets.push((ms, asks()));
                }
                turns.turn_of(3, 1);
                node.unheard = ms < LOST_MS;
                if ms < deaf_ms {
                    node.at = network.datagrams.lock().unwrap().len();
                }
                node.turn(&network);
            }
            SessionDrive::close(&*session);
            let late = gets
                .iter()
                .filter(|(ms, heard)| *ms >= ANSWERED_MS && !answers(heard))
                .map(|(ms, _)| *ms)
                .collect::<Vec<_>>();
            if !late.is_empty() {
                wrong.push(format!("{late:?}: {case}"));
            }
        }
        assert!(far * 2 >= scenes.len(), "CONTROL: {far}, seed {seed:#x}");
        assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
    });
}

/// A get goes behind a JOIN of the session's own where a member left one unanswered, and behind none
/// where each is answered: in a group asked every 200 ms, a member that answers has the session say as
/// many JOINs as its interval has it say, and one that is gone no more than a few beside them until its
/// lease ends, as each waits twice as long as the one before. The CONTROL is that the first is answered
/// all along. Turned red by a JOIN ahead of each get (`MulticastDispatcher::asks_members`), or by one that
/// waits no longer than the one before.
#[cfg(all(feature = "connectivity", feature = "query", feature = "queryable"))]
#[test]
fn a_member_that_answers_no_get_has_a_few_joins_said() {
    use wz_capi_port::GetOf;
    use wz_session_core::locality::Locality;
    use wz_session_core::query_options::QueryOptions;
    const JOIN_MS: u64 = 2_500;
    const LEASE_MS: u64 = 4 * JOIN_MS;
    /// One at twice [`JOIN_APART_MS`] of silence, and at each double of it within the lease.
    const AHEAD: usize = 6;
    const ASKS_EACH_MS: u64 = 200;
    let mut ask = QueryOptions::get();
    ask.allowed_destination = Locality::Remote;
    ask.timeout_ms = 1_000;
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let mut config = member_config(1, GROUP);
        config.groups[0].profile.join_interval_ms = JOIN_MS;
        config.groups[0].profile.lease_ms = LEASE_MS;
        let session = turns.open(&network, 1, config).expect("it joins");
        let mut member = Unmet::opens(&network, STOCK, super::group_stack::source(STOCK));
        member.hands(&network, &beacon_at(STOCK, member.next));
        for _ in 0..2 * JOIN_MS {
            turns.turn_of(3, 1);
            member.turn(&network);
        }
        let mut joins = [0; 2];
        for (joins, answers) in joins.iter_mut().zip([true, false]) {
            let begun = network.beacons.lock().unwrap().len();
            for ms in 0..LEASE_MS - 100 {
                if ms % ASKS_EACH_MS == 0 {
                    let _ = get(&session, Unmet::ASKED, GetOf::Query(ask.ask()));
                }
                turns.turn_of(3, 1);
                if answers {
                    let said = member.next;
                    member.turn(&network);
                    let heard = ms % ASKS_EACH_MS != 0 || member.next > said;
                    assert!(heard, "CONTROL: {ms}");
                }
            }
            *joins = network.beacons.lock().unwrap().len() - begun;
        }
        SessionDrive::close(&*session);
        let by_interval = (LEASE_MS / JOIN_MS) as usize;
        assert!(joins[0] <= by_interval, "{joins:?}, seed {seed:#x}");
        assert!(joins[1] > by_interval, "{joins:?}, seed {seed:#x}");
        assert!(joins[1] <= by_interval + AHEAD, "{joins:?}, seed {seed:#x}");
    });
}

/// What a node no member is at says of a get the group was asked.
#[cfg(all(feature = "query", feature = "queryable"))]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Unheard {
    /// A reply, in a frame of the reliable channel or of the other, behind another message of its
    /// frame or another frame of its datagram, or in fragments.
    Reply,
    BestEffort,
    Behind,
    InTheNext,
    InParts,
    /// A token, of a liveliness get.
    #[cfg(feature = "liveliness-get")]
    Token,
    /// That it holds none, or none that answers.
    #[cfg(feature = "liveliness-get")]
    NoToken,
    NoReply,
    /// A reply to another member's get.
    OfAnother,
    /// A reply to a get asked of the member that stands alone.
    #[cfg(feature = "get-to-peer")]
    Addressed,
}

#[cfg(all(feature = "query", feature = "queryable"))]
impl Unheard {
    const ALL: &'static [Self] = &[
        Self::Reply,
        Self::BestEffort,
        Self::Behind,
        Self::InTheNext,
        Self::InParts,
        #[cfg(feature = "liveliness-get")]
        Self::Token,
        #[cfg(feature = "liveliness-get")]
        Self::NoToken,
        Self::NoReply,
        Self::OfAnother,
        #[cfg(feature = "get-to-peer")]
        Self::Addressed,
    ];

    fn of_tokens(self) -> bool {
        #[cfg(feature = "liveliness-get")]
        return matches!(self, Self::Token | Self::NoToken);
        #[cfg(not(feature = "liveliness-get"))]
        false
    }

    fn loses_a_reply(self) -> bool {
        #[cfg(feature = "liveliness-get")]
        if self == Self::Token {
            return true;
        }
        matches!(
            self,
            Self::Reply | Self::BestEffort | Self::Behind | Self::InTheNext | Self::InParts
        )
    }

    /// The datagrams it sends, the get naming itself `asked`.
    fn datagrams(self, asked: u32) -> Vec<Vec<u8>> {
        use wz_session_core::frame_encode::{
            encode_frame_with_declare, encode_frame_with_response, encode_frame_with_response_final,
        };
        use wz_session_core_test_support as fx;
        /// What a frame of a number in one byte begins with, its records behind.
        const HEAD: usize = 2;
        let of = if self == Self::OfAnother {
            !asked
        } else {
            asked
        };
        let key = wz_session_core::wire_key::WireKey::literal("demo/asked").expect("a key");
        let reply = wz_session_core::response_build::ResponseReplyBuilder::new(of, key, b"answer")
            .build()
            .expect("a reply");
        let reply = encode_frame_with_response(2, reply, self != Self::BestEffort);
        match self {
            Self::Reply | Self::BestEffort | Self::OfAnother => vec![reply],
            #[cfg(feature = "get-to-peer")]
            Self::Addressed => vec![reply],
            Self::Behind | Self::InTheNext => {
                let declares = fx::declare_envelope_decl_queryable(fx::decl_queryable(
                    1,
                    0,
                    Some("demo/asked"),
                ));
                let ahead = encode_frame_with_declare(2, declares, true);
                let behind = if self == Self::Behind { HEAD } else { 0 };
                vec![[&ahead[..], &reply[behind..]].concat()]
            }
            Self::InParts => {
                // Fragment, reliable: with more to come and the extension that says it is the first,
                // then the last.
                let (first, last) = reply[HEAD..].split_at(8);
                vec![
                    [&[0x06 | 0x20 | 0x40 | 0x80, 2, 0x02][..], first].concat(),
                    [&[0x06 | 0x20, 3][..], last].concat(),
                ]
            }
            Self::NoReply => {
                let ends = wz_session_core::query::response_final_for(asked);
                vec![encode_frame_with_response_final(2, ends, true)]
            }
            #[cfg(feature = "liveliness-get")]
            Self::Token => {
                let token = fx::decl_token(1, 0, Some("demo/asked"));
                let says = fx::declare_envelope_decl_token_with_interest(token, asked.into());
                vec![encode_frame_with_declare(2, says, true)]
            }
            #[cfg(feature = "liveliness-get")]
            Self::NoToken => {
                let ends = fx::declare_envelope_decl_final_with_interest(asked.into());
                vec![encode_frame_with_declare(2, ends, true)]
            }
        }
    }
}

/// An answer that comes from an address no member is at is read by nobody, and who asked is told that
/// one was lost, once, before the get ends with the Final of the member that stands: so of a query and of
/// a liveliness get, whichever channel it came by, behind another message, and in fragments. The
/// CONTROLs are a node there that ends its answer and had none, one that answers another member's get,
/// and one that answers a get asked of the member alone, whose frame was the last read, of which nothing
/// is told, and the get before the member's Final, which stands. Turned red by an
/// answer let go of with its frame (`multicast_rx::member_frame_in_place`), or with its fragment
/// (`multicast_dispatch::ingest_multicast_fragment_in_place`), or
/// by the member last read taken for who sent it (`DirectSink::of_answered`). Run under each seed of `SEEDS`.
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn an_answer_from_an_address_of_no_member_is_told_lost_to_who_asked() {
    use wz_capi_port::GetOf;
    use wz_session_core::frame_encode::{
        encode_frame_with_declare, encode_frame_with_response_final,
    };
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::reply_sink::ReplyKind;
    use wz_session_core_test_support as fx;
    const MEMBER: u8 = 2;
    /// Longer than the scene takes, so no get ends by its time.
    const GET_MS: u32 = 5_000;
    each_seed(|seed| {
        let mut wrong = Vec::new();
        for &says in Unheard::ALL {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let config = member_config(1, GROUP);
            let asker = turns.open(&network, 1, config).expect("it joins");
            turns.for_ms(OPENING_MS);
            hand_in(&network, 1, MEMBER, &beacon_at(MEMBER, 0));
            turns.for_ms(OPENING_MS);
            let since = network.datagrams.lock().unwrap().len();
            let mut ask = QueryOptions::get();
            #[cfg(feature = "get-to-peer")]
            if says == Unheard::Addressed {
                ask = ask
                    .with_target_peer([MEMBER; 4])
                    .with_node_fallback(wz_session_core::peer_target::NodeFallback::Groups);
            }
            ask.allowed_destination = wz_session_core::locality::Locality::Remote;
            ask.timeout_ms = GET_MS;
            let of = if says.of_tokens() {
                #[cfg(feature = "liveliness-get")]
                {
                    GetOf::tokens(GET_MS)
                }
                #[cfg(not(feature = "liveliness-get"))]
                unreachable!("a get of a build that has none")
            } else {
                GetOf::Query(ask.ask())
            };
            let heard = get(&asker, "demo/asked", of);
            turns.for_ms(5);
            let mut asked = None;
            for (_, datagram) in &network.datagrams.lock().unwrap()[since..] {
                walk_datagram(datagram, |message| match message {
                    Some(NetworkMessage::Request(request)) if !says.of_tokens() => {
                        asked = Some(request.rid);
                    }
                    Some(NetworkMessage::Interest(interest)) if says.of_tokens() => {
                        asked = Some(u32::try_from(interest.interest_id).expect("an id"));
                    }
                    _ => {}
                });
            }
            let asked = asked.expect("the get left");
            // The last read of a member is of this one, which has not ended its answer.
            let other = wz_session_core::query::response_final_for(!asked);
            let other = encode_frame_with_response_final(0, other, true);
            hand_in(&network, 1, MEMBER, &other);
            turns.for_ms(1);
            for datagram in says.datagrams(asked) {
                hand_in(&network, 1, STOCK, &datagram);
                turns.for_ms(1);
            }
            assert!(!heard.lock().unwrap().1, "CONTROL: {says:?}: owed yet");
            let ends = if says.of_tokens() {
                let ends = fx::declare_envelope_decl_final_with_interest(asked.into());
                encode_frame_with_declare(1, ends, true)
            } else {
                let ends = wz_session_core::query::response_final_for(asked);
                encode_frame_with_response_final(1, ends, true)
            };
            hand_in(&network, 1, MEMBER, &ends);
            turns.for_ms(5);
            let told = wz_session_core::policy::SessionPolicy::defaults().get_tells_cut_short();
            let lost = told && says.loses_a_reply();
            let all = vec![(ReplyKind::Err, b"Reply lost".to_vec()); usize::from(lost)];
            let heard = heard.lock().unwrap().clone();
            if heard != (all, true) {
                wrong.push(format!("{says:?}, seed {seed:#x}: {heard:?}"));
            }
            SessionDrive::close(&*asker);
        }
        assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
    });
}

/// Frames that come all the while from an address no member is at, or each from another, as of nodes the
/// group refuses or of none, have a session ask its group a few times and then once in a lease at the
/// most, each time behind one JOIN, however many the frames and the addresses; and eight members that hear
/// them all ask together no more than twice that, as the others take the first ask for theirs but for one
/// that drew the same time. Each ask has every member say what it declares. The CONTROL is that they ask
/// at all, and that without such a frame none does. Turned red by an ask for each address or frame, by a
/// pause that widens no further (`MulticastDispatcher::takes_ask`), or by an ask of another member's that
/// leaves this one wanted (`MulticastDispatcher::another_asks`). Run under each seed of `SEEDS`.
#[cfg(feature = "interest-answer")]
#[test]
fn frames_of_no_member_have_a_group_asked_once_in_a_lease_at_the_most() {
    use wz_session_core::frame_encode::encode_frame_with_declare;
    use wz_session_core_test_support as fx;
    const LEASE_MS: u64 = 4_000;
    const LEASES: u64 = 6;
    /// The first, and those a part of a lease apart.
    const SOON: usize = 3;
    each_seed(|seed| {
        for (count, addresses) in [(1, 0), (1, 1), (1, 200), (8, 1), (8, 200)] {
            let case = format!("{count} members, {addresses} addresses, seed {seed:#x}");
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            network.keeps.store(true, Ordering::SeqCst);
            // No beat of a member's own falls in what the test reads.
            let members = (1..=count)
                .map(|member| {
                    let mut config = member_config(member, GROUP);
                    config.groups[0].profile.join_interval_ms = 20 * LEASE_MS;
                    config.groups[0].profile.lease_ms = LEASE_MS;
                    turns.open(&network, member, config).expect("it joins")
                })
                .collect::<Vec<_>>();
            turns.for_ms(OPENING_MS + LEASE_MS);
            let told = || {
                let each = 1..=count;
                let asks: usize = each.clone().map(|member| asks_of(&network, member)).sum();
                let joins: usize = each.map(|member| network.beacons_of(member)).sum();
                [asks, joins]
            };
            let before = told();
            for turn in 0..LEASES * LEASE_MS / TURN_MS {
                if let Some(nth) = turn.checked_rem(addresses) {
                    let from = format!("udp/192.0.3.{}:7447", nth + 1);
                    let frame = encode_frame_with_declare(
                        turn % 100,
                        fx::declare_envelope_decl_subscriber(fx::decl_subscriber(
                            1,
                            0,
                            Some("demo/of-none"),
                        )),
                        true,
                    );
                    for member in 1..=count {
                        hand_in_from(&network, member, &from, &frame);
                    }
                }
                turns.turn();
            }
            let now = told();
            let [asks, joins] = [now[0] - before[0], now[1] - before[1]];
            let case = format!("{asks} asks, {joins} JOINs, {case}");
            let most = if addresses == 0 {
                0
            } else {
                (SOON + LEASES as usize) * if count == 1 { 1 } else { 2 }
            };
            assert!(asks <= most, "{case}");
            assert!(joins <= most, "{case}");
            assert!(asks >= most.min(SOON), "CONTROL: {case}");
            for session in &members {
                SessionDrive::close(&**session);
            }
        }
    });
}

/// The JOIN a member says behind a silence of its lease, by which the others let go of it, is said again
/// soon, 200, 600 and 1,400 ms on: where a network loses the first of them, the values it puts are heard
/// from the next on, and not from its beacon on, which is ten leases away here. So where its socket took
/// nothing for that long and where no thread ran it, and whether its next step says the JOIN or a put
/// does. The CONTROLs are the member let go of, that it let go of none itself, whose return it would
/// answer, and that nothing is heard while the JOIN is lost. Turned red by a JOIN said once there
/// (`GroupTx::join_at_once`), or by a silence forgotten while the socket refuses the JOIN that ends it
/// (`GroupHost::dues_stand`). Run under each seed of `SEEDS`.
#[cfg(all(feature = "push", feature = "group-host"))]
#[test]
fn the_join_behind_a_members_silence_is_said_again_soon() {
    use wz_capi_port::PeerLists;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sink::SampleRef;
    const LEASE_MS: u64 = 4_000;
    /// How long the words behind the silence are lost, and when the next JOIN has come.
    const LOST_MS: u64 = 150;
    const HEARD_MS: u64 = 300;
    each_seed(|seed| {
        let mut wrong = Vec::new();
        for (stood, puts_first) in [(false, false), (false, true), (true, false), (true, true)] {
            let case = format!("stood {stood}, a put first {puts_first}, seed {seed:#x}");
            let turns = Turns::new(seed);
            turns.spend_idle_waits();
            let network = Arc::new(Network::default());
            let opened = [1, 2].map(|member| {
                let mut config = member_config(member, GROUP);
                config.groups[0].profile.join_interval_ms = LEASE_MS * 10;
                config.groups[0].profile.lease_ms = LEASE_MS;
                turns
                    .open(&network, member, config)
                    .expect("the member joins")
            });
            let [said, hears] = &opened;
            let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
            let into = Arc::clone(&heard);
            let sink = wz_capi_port::SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                into.lock().unwrap().extend_from_slice(sample.payload);
            });
            let ask = ListenerAsk::subscriber(Locality::Any, sink);
            hears
                .declare_entity_on_wire("demo/value", WireKey::literal(), None, ask)
                .expect("a session with ids left declares");
            let options = PublishOptions::put().with_locality(Locality::Remote);
            let put = |value: u8| {
                let _ =
                    said.publish_on_wire_all("demo/value", &WireKey::literal(), &[value], &options);
            };
            turns.for_ms(OPENING_MS + LEASE_MS / 2);
            if stood {
                turns.for_ms_without(0, 2 * LEASE_MS);
            } else {
                network.full.lock().unwrap().push(1);
                turns.for_ms(2 * LEASE_MS);
            }
            assert!(hears.group_member_zids().is_empty(), "CONTROL: {case}");
            network.unheard.lock().unwrap().push((1, 2));
            network.full.lock().unwrap().clear();
            network.writable(1);
            if puts_first {
                put(0);
            }
            for ms in 0..HEARD_MS + 300 {
                turns.turn_of(1, 1);
                assert_eq!(said.group_member_zids().len(), 1, "CONTROL: {ms}, {case}");
                if ms == LOST_MS {
                    assert_eq!(*heard.lock().unwrap(), [0; 0], "CONTROL: {case}");
                    network.unheard.lock().unwrap().clear();
                }
                if ms >= HEARD_MS && ms % 100 == 0 {
                    put(u8::try_from(ms / 100).expect("a few puts"));
                }
            }
            turns.turn();
            let heard = heard.lock().unwrap().clone();
            if heard != [3, 4, 5] {
                wrong.push(format!("heard {heard:?}: {case}"));
            }
            for session in &opened {
                SessionDrive::close(&**session);
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    });
}

/// A member no thread ran for longer than its lease, so that the others let go of it, says a JOIN
/// ahead of the first value it puts, made before the member steps again: every value is heard, behind
/// one JOIN, and the steps behind them send no second for 200 ms. The CONTROL is the member let go of. Turned red
/// by a put judged by no clock in the form whose sends share a lock (`GroupTx::join_if_awaited`), or
/// by a step that judges the silence by its own dues alone (`GroupHost::let_go_ms`). Run under each
/// seed of `SEEDS`.
#[cfg(feature = "push")]
#[test]
fn a_member_stopped_past_its_lease_joins_ahead_of_its_first_value() {
    use wz_capi_port::PeerLists;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sink::SampleRef;
    const LEASE_MS: u64 = 4_000;
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let opened = [1, 2].map(|member| {
            let mut config = member_config(member, GROUP);
            // No beacon but the first comes due in the test.
            config.groups[0].profile.join_interval_ms = LEASE_MS * 10;
            config.groups[0].profile.lease_ms = LEASE_MS;
            turns
                .open(&network, member, config)
                .expect("the member joins")
        });
        let [said, hears] = &opened;
        let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
        let into = Arc::clone(&heard);
        let sink = wz_capi_port::SubscriberSink::shared(move |sample: &SampleRef<'_>| {
            into.lock().unwrap().extend_from_slice(sample.payload);
        });
        hears
            .declare_entity_on_wire(
                "demo/value",
                WireKey::literal(),
                None,
                ListenerAsk::subscriber(Locality::Any, sink),
            )
            .expect("a session with ids left declares");
        turns.until("the members to meet", || {
            opened.iter().all(|m| m.group_member_zids().len() == 1)
        });
        turns.for_ms(LEASE_MS / 2);
        turns.for_ms_without(0, LEASE_MS + LEASE_MS / 2);
        assert!(
            hears.group_member_zids().is_empty(),
            "CONTROL: it is let go of (seed {seed:#x})"
        );
        let since = network.beacons.lock().unwrap().len();
        let options = PublishOptions::put().with_locality(Locality::Remote);
        for value in 1..=3 {
            said.publish_on_wire_all("demo/value", &WireKey::literal(), &[value], &options)
                .expect("a put the group has room for");
        }
        let joins = || {
            let beacons = network.beacons.lock().unwrap();
            beacons[since..].iter().filter(|of| **of == 1).count()
        };
        turns.for_ms(190);
        assert_eq!(*heard.lock().unwrap(), [1, 2, 3], "seed {seed:#x}");
        assert_eq!(joins(), 1, "seed {seed:#x}");
        turns.for_ms(LEASE_MS / 8 - 190);
        assert_eq!(joins(), 2, "seed {seed:#x}");
        for session in &opened {
            SessionDrive::close(&**session);
        }
    });
}

/// A session that joins a group a member stands in, and is not heard by it for some of its JOINs,
/// tells a subscriber that asked for no history nothing of the token that stood, however late the
/// member answers, and each token declared since once. Where one of these was lost before that
/// answer, both it and the one that stood are told, once: the answer names the two alike, and
/// zenoh-pico tells either so of every token it did not know. The group is asked once more for the
/// loss, at the member's next JOIN.
/// The CONTROL is the member that lost nothing. Turned red by an answer that is news with nothing lost
/// (`group_member.scxml`, `partial`). Run under each seed of `SEEDS`.
#[test]
fn what_stood_is_told_late_where_its_member_lost_something_alone() {
    const JOIN_MS: u64 = 1_000;
    const FRESH: &str = "demo/alive/fresh";
    const LOST: &str = "demo/alive/lost";
    each_seed(|seed| {
        let mut asks = Vec::new();
        for lost in [false, true] {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let mut opened = Vec::new();
            for member in 1..=2 {
                let mut config = member_config(member, GROUP);
                config.groups[0].profile.join_interval_ms = JOIN_MS;
                config.groups[0].profile.lease_ms = JOIN_MS * 4;
                let session = turns
                    .open(&network, member, config)
                    .expect("the member joins");
                opened.push(session);
                if member == 1 {
                    says(&opened[0], &key_of(1));
                    turns.for_ms(3 * JOIN_MS);
                    // The one that stands hears nothing of the one that opens.
                    network.unheard.lock().unwrap().push((2, 1));
                }
            }
            let (_, heard) = watch_with(&opened[1], false);
            // The member that stands says a JOIN, and none hears the session's ask.
            turns.for_ms(JOIN_MS + 100);
            says(&opened[0], FRESH);
            turns.for_ms(5);
            if lost {
                network.unheard.lock().unwrap().push((1, 2));
                says(&opened[0], LOST);
                turns.for_ms(5);
            }
            *network.unheard.lock().unwrap() = vec![(2, 1)];
            assert_eq!(*heard.lock().unwrap(), [FRESH], "CONTROL: lost {lost}");
            turns.for_ms(JOIN_MS + 100);
            network.unheard.lock().unwrap().clear();
            turns.for_ms(12 * JOIN_MS);
            let mut told = heard.lock().unwrap().clone();
            told.sort_unstable();
            let mut expected = vec![FRESH.to_owned()];
            if lost {
                expected.extend([key_of(1), LOST.to_owned()]);
            }
            expected.sort_unstable();
            assert_eq!(told, expected, "lost {lost}");
            asks.push(asks_of(&network, 2));
            for session in &opened {
                SessionDrive::close(&**session);
            }
        }
        assert!(
            asks[1] <= asks[0] + 1,
            "asks with nothing lost, and with: {asks:?}"
        );
    });
}

/// A member that comes to a group after a subscriber was declared, and whose value is heard before
/// anything it declared is, as one that tells its declarations late has it, is asked for its own
/// history first: the older value of its cache is handed before the newer one, and each once, though
/// its token is told behind them, at its next JOIN. The CONTROL is the value of the member the
/// subscriber was declared beside, handed at once. Turned red by a member that came since read as one
/// asked with the group (`Session::may_declare`). Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "advanced",
    feature = "query",
    feature = "queryable",
    feature = "push"
))]
#[test]
fn a_late_members_value_heard_before_its_token_waits_for_its_history() {
    use wz_ext_pubsub::advanced_contract::AdvancedContract;
    use wz_ext_pubsub::advanced_ke::publisher_adv_ke;
    use wz_ext_pubsub::advanced_subscriber::{
        AdvancedSubscriberOptions, EngineSubscriber, HistoryConfig,
    };
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::query_sink::{AnswerParts, ReplyMeta};
    use wz_session_core::sample::SourceInfo;

    const JOIN_MS: u64 = 1_000;
    let publish = |member: &WorldMember, id: u8, number: u32, payload: &[u8]| {
        let options = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_source_info(SourceInfo::new(&[id; 4], 7, number));
        member
            .publish_on_wire_all("demo/data", &WireKey::literal(), payload, &options)
            .expect("a put the group carries");
    };
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let mut members = open_members(&turns, &network, 2, 0, JOIN_MS);
        turns.for_ms(3 * JOIN_MS);
        let heard: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let into = Arc::clone(&heard);
        let options = AdvancedSubscriberOptions::default()
            .with_history(HistoryConfig::new().detect_late_publishers());
        let _subscriber =
            EngineSubscriber::declare(&members[1], "demo/data", options, move |sample| {
                into.lock()
                    .unwrap()
                    .push(sample.with_view(|view| view.payload.to_vec()));
            })
            .expect("the subscriber declares on the cooperative engine");
        turns.for_ms(200);
        publish(&members[0], 1, 5, b"standing");
        turns.for_ms(50);
        assert_eq!(
            *heard.lock().unwrap(),
            [b"standing"],
            "CONTROL: seed {seed:#x}"
        );

        let mut config = member_config(3, GROUP);
        config.groups[0].profile.join_interval_ms = JOIN_MS;
        config.groups[0].profile.lease_ms = JOIN_MS * 4;
        let late = turns
            .open(&network, 3, config)
            .expect("the late member joins");
        turns.for_ms(50);
        let mut node = String::new();
        AdvancedContract::default().write_zid(&[3; 4], &mut node);
        let cache = publisher_adv_ke("demo/data", &node, "7", None);
        network.unheard.lock().unwrap().push((3, 2));
        late.declare_entity_on_wire(
            &cache,
            WireKey::literal(),
            None,
            ListenerAsk::queryable(
                Locality::Remote,
                false,
                false,
                super::answering(&late, |_query, out| {
                    let source = SourceInfo::new(&[3; 4], 7, 0);
                    out.send(AnswerParts::keyed_meta(
                        "demo/data",
                        b"older",
                        ReplyMeta::new().with_source_info(Some(&source)),
                    ))
                    .expect("a reply the query accepts");
                }),
            ),
        )
        .expect("the engine has queryables");
        says(&late, &cache);
        turns.for_ms(5);
        network.unheard.lock().unwrap().clear();
        publish(&late, 3, 1, b"newer");
        turns.until("the late member's value", || {
            heard.lock().unwrap().len() >= 2
        });
        turns.for_ms(4 * JOIN_MS);
        assert_eq!(
            *heard.lock().unwrap(),
            [b"standing".to_vec(), b"older".to_vec(), b"newer".to_vec()],
            "seed {seed:#x}"
        );
        members.push(late);
        for session in &members {
            SessionDrive::close(&**session);
        }
    });
}

/// A node that comes to stand at a second address of the group beside its first, as one with two
/// interfaces does, is heard at each: every value it puts from either is delivered in its order on
/// the key its number names at that address, before the first address says a JOIN again and past the
/// lease of either, and the numbers of one address drop nothing of the other's. So it is of a node
/// that numbers its keys and tokens once, whose tokens are told once, and gone as the last of its
/// addresses goes quiet for its lease, whichever goes first; and of one that numbers them for each
/// address apart, as zenoh does for each group it joins. The CONTROL is what it puts from the first
/// address alone. Turned red by a member met at another address let go of at the one it stood at
/// (`MulticastDispatcher::meet_join_seated`), by its rows read under one tag
/// (`MulticastDispatcher::sender_at`), or by the numbers of one address not found at the other
/// (`id_map::said_elsewhere`). Run under each seed of `SEEDS`.
#[cfg(feature = "push")]
#[test]
fn a_node_that_stands_at_two_addresses_is_heard_at_both() {
    use wz_capi_port::SubscriberSink;
    use wz_session_core::frame_encode::{encode_frame_with_declare, encode_frame_with_push};
    use wz_session_core::locality::Locality;
    use wz_session_core::push_build::build_push_aliased;
    use wz_session_core::sink::SampleRef;
    use wz_session_core_test_support as fx;

    use super::group_wire::{beacon_at, hand_in_from};

    const NODE: u8 = 9;
    const KEY_ID: u16 = 7;
    const FROM: [&str; 2] = ["udp/192.0.2.9:7447", "udp/198.51.100.9:7447"];
    const BEAT_MS: u64 = 500;
    /// A JOIN each quarter of the lease the node states.
    const JOIN_BEATS: u32 = 5;
    /// More than the lease.
    const LONG: u32 = 25;
    each_seed(|seed| {
        for (stays, apart) in [(0, false), (1, false), (0, true), (1, true)] {
            // The key its number names at each address, and its tokens in the order of their ids.
            let keys = [0, usize::from(apart)].map(|key| ["demo/two/a", "demo/two/b"][key]);
            let mut tokens = [
                [key_of(NODE), key_of(NODE + 1)],
                [key_of(NODE), key_of(NODE + 1)],
            ];
            if apart {
                tokens[1].reverse();
            }
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let session = turns
                .open(&network, 1, member_config(1, GROUP))
                .expect("the member joins");
            let values = Arc::new(Mutex::new(Vec::new()));
            let into = Arc::clone(&values);
            let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                let put = (sample.keyexpr.to_owned(), sample.payload.to_vec());
                into.lock().unwrap().push(put);
            });
            session
                .declare_entity_on_wire(
                    "demo/two/**",
                    WireKey::literal(),
                    None,
                    ListenerAsk::subscriber(Locality::Any, sink),
                )
                .expect("a session with ids left declares");
            // Whether each was told alive, and its key.
            let told: Arc<Mutex<Vec<(bool, String)>>> = Arc::default();
            let into = Arc::clone(&told);
            let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                let alive = sample.kind == LivelinessSampleKind::Put;
                into.lock()
                    .unwrap()
                    .push((alive, sample.keyexpr.to_owned()));
            });
            session
                .declare_entity_on_wire(
                    "demo/alive/**",
                    WireKey::literal(),
                    None,
                    ListenerAsk::liveliness_subscriber(false, sink),
                )
                .expect("the engine has liveliness");
            let mut next = [0u8; 2];
            let mut sends = |at: usize, frame: &dyn Fn(u64) -> Vec<u8>| {
                hand_in_from(&network, 1, FROM[at], &frame(next[at].into()));
                next[at] += 1;
                next[at]
            };
            let joins = |at: usize, next: u8| {
                hand_in_from(&network, 1, FROM[at], &beacon_at(NODE, next));
            };
            let mut sent = Vec::new();
            let mut said = [0u8; 2];
            for (beats, addresses) in [
                (3, &[0][..]),
                (LONG, &[0, 1]),
                (LONG, core::slice::from_ref(&stays)),
            ] {
                for beat in 0..beats {
                    for &at in addresses {
                        if said[at] == 0 {
                            joins(at, 0);
                            let token = |id: u64, key: &str| {
                                fx::declare_envelope_decl_token(fx::decl_token(id, 0, Some(key)))
                            };
                            for said_there in [
                                fx::declare(fx::decl_kexpr(KEY_ID.into(), keys[at])),
                                token(4, &tokens[at][0]),
                                token(5, &tokens[at][1]),
                            ] {
                                // One that numbers its keys once says none again where it
                                // opens its transport anew.
                                let of_key = matches!(
                                    said_there.body,
                                    wz_session_core::transport_profile::owned::DeclareOwnedVariant::CodecZenohDeclKexpr(
                                        _
                                    )
                                );
                                if of_key && at == 1 && !apart {
                                    continue;
                                }
                                said[at] = sends(at, &|sn| {
                                    let said = fx::stamped(said_there.clone());
                                    encode_frame_with_declare(sn, said, true)
                                });
                            }
                        } else if beat % JOIN_BEATS == JOIN_BEATS - 1 {
                            joins(at, said[at]);
                        }
                        let value = [at as u8, said[at]];
                        said[at] = sends(at, &|sn| {
                            let put = build_push_aliased(KEY_ID, None, &value).expect("a put");
                            encode_frame_with_push(sn, put, true)
                        });
                        sent.push((keys[at].to_owned(), value.to_vec()));
                    }
                    turns.for_ms(BEAT_MS);
                    assert_eq!(
                        *values.lock().unwrap(),
                        sent,
                        "beat {beat} at {addresses:?}, then at {stays}, {apart}"
                    );
                }
                let case = format!("at {addresses:?}, then at {stays}, {apart}");
                let told = told.lock().unwrap();
                assert!(told.iter().all(|(alive, _)| *alive), "{case}: {told:?}");
                // Two ids are two tokens, each told of.
                if !apart {
                    let once = tokens[0].clone().map(|key| (true, key));
                    assert_eq!(*told, once, "{case}");
                }
            }
            turns.for_ms(u64::from(LONG) * BEAT_MS);
            let mut ended = told.lock().unwrap().clone();
            ended.retain(|(alive, _)| !alive);
            ended.sort_unstable();
            let gone = [key_of(NODE + 1), key_of(NODE)].map(|key| (false, key));
            assert_eq!(ended, gone, "gone from both, once");
            SessionDrive::close(&*session);
        }
    });
}

/// How many gets the tests of a full group ask past the one kept: no more than the group has places to
/// keep the end of.
#[cfg(all(
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_owes_answers
))]
const PAST: usize = if cfg!(feature = "group-host") {
    200
} else {
    24
};

/// How many of them come in each turn.
#[cfg(all(
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_owes_answers
))]
const A_TURN: usize = 5;

/// Two members of a group, the second with one row for the Finals of its queries, taken by a query it
/// keeps, so it refuses each asked of it past that one.
#[cfg(all(
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_owes_answers
))]
struct Refusing {
    turns: Turns,
    network: Arc<Network>,
    first: EngineHold<WorldMember>,
    second: EngineHold<WorldMember>,
    kept: Arc<Mutex<Vec<wz_capi_port::QueryRow>>>,
    /// The samples the second heard.
    samples: Arc<Mutex<usize>>,
    // Of the query kept, which does not end.
    _held: Arc<()>,
}

#[cfg(all(
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_owes_answers
))]
impl Refusing {
    /// The longest payload of a reply of the second.
    const REPLY: usize = 64;

    fn of(seed: u64) -> Self {
        use wz_capi_port::{PeerLists, QblId, QueryRow, QueryableSink, SubscriberSink};
        use wz_session_core::limit_binding::Quota;
        use wz_session_core::locality::Locality;
        use wz_session_core::query_sink::QueryRef;
        use wz_session_core::sink::SampleRef;

        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        // The ends leave in more datagrams at once than a link of the world queues.
        network.keeps.store(true, Ordering::SeqCst);
        let first = turns
            .open(&network, 1, member_config(1, GROUP))
            .expect("the first joins");
        let limits = super::entity_tables::lowered(|l| {
            l.select_max_pending_finals(Quota::at_most(1))?;
            l.select_max_reply_payload_bytes(Quota::at_most(Self::REPLY))
        });
        let config = member_config(2, GROUP).under(limits);
        let second = turns.open(&network, 2, config).expect("the second joins");
        let kept: Arc<Mutex<Vec<QueryRow>>> = Arc::default();
        let slot = Arc::clone(&kept);
        let reach = EngineHold::downgrade(&second);
        let keeps = QueryableSink::shared(
            move |_query: &QueryRef<'_>, row: QueryRow, _queryable: QblId| {
                let engine = reach.upgrade().expect("the session answering its query");
                let held = engine.keep_query(row).expect("room to keep the query");
                slot.lock().unwrap().extend(held);
            },
        );
        second
            .declare_entity_on_wire(
                "demo/group/**",
                WireKey::literal(),
                None,
                ListenerAsk::queryable(Locality::Remote, false, false, keeps),
            )
            .expect("the engine has queryables in this build");
        let samples: Arc<Mutex<usize>> = Arc::default();
        let into = Arc::clone(&samples);
        second
            .declare_entity_on_wire(
                "demo/said",
                WireKey::literal(),
                None,
                ListenerAsk::subscriber(
                    Locality::Remote,
                    SubscriberSink::shared(move |_: &SampleRef<'_>| *into.lock().unwrap() += 1),
                ),
            )
            .expect("a session with ids left declares");
        turns.until("the members to meet", || {
            [&first, &second]
                .iter()
                .all(|member| member.group_member_zids().len() == 1)
        });
        let held = Self::asks(&first, 0);
        turns.until("the second to keep a query", || {
            kept.lock().unwrap().len() == 1
        });
        Self {
            turns,
            network,
            first,
            second,
            kept,
            samples,
            _held: held,
        }
    }

    /// A get of `session` on its `at`th key, which ends as what this answers is held once.
    fn asks(session: &WorldMember, at: usize) -> Arc<()> {
        use wz_capi_port::{GetOf, GetOrder, ReplyCallback};
        use wz_session_core::locality::Locality;
        use wz_session_core::query_options::QueryOptions;
        use wz_session_core::reply_sink::ReplyRef;

        let heard = Arc::new(());
        let into = Arc::clone(&heard);
        let mut opts = QueryOptions::get();
        opts.allowed_destination = Locality::Remote;
        opts.timeout_ms = 60_000;
        let issued = session.issue_get(
            &GetOrder::plain(
                &format!("demo/group/{at}"),
                &WireKey::literal(),
                GetOf::Query(opts.ask()),
            ),
            None,
            ReplyCallback::shared(move |_view: &ReplyRef<'_>| {
                let _ = &into;
            }),
        );
        assert_eq!(issued, Ok(1), "one leg: the group");
        heard
    }

    /// `member` puts a sample.
    fn puts(member: &WorldMember, key: &str) {
        let options = wz_session_core::publish_options::PublishOptions::put()
            .with_locality(wz_session_core::locality::Locality::Remote);
        let _ = member.publish_on_wire_all(key, &WireKey::literal(), b"said", &options);
    }

    /// `count` gets asked while the second member's socket takes no datagram, [`A_TURN`] a turn, the
    /// first putting a sample behind each.
    fn ask_while_full(&self, count: usize) -> Vec<Arc<()>> {
        self.network.full.lock().unwrap().push(2);
        let mut heard = Vec::new();
        for at in 0..count {
            heard.push(Self::asks(&self.first, 2 + at));
            Self::puts(&self.first, "demo/said");
            if at % A_TURN == A_TURN - 1 {
                self.turns.turn();
            }
        }
        self.turns.for_ms(4 * TURN_MS);
        heard
    }

    /// The second member's socket takes datagrams again, and its link is told so: its session reads that
    /// at the next turn.
    fn takes_again(&self) {
        self.network.full.lock().unwrap().clear();
        self.network.writable(2);
    }

    /// [`Self::takes_again`], and the turns pass.
    fn has_room(&self) {
        self.takes_again();
        self.turns.for_ms(500);
    }

    /// The messages of each datagram the second sent past the first `sent` of the network, that
    /// carries one.
    fn said_past(&self, sent: usize) -> Vec<Vec<NetworkMessage>> {
        let datagrams = self.network.datagrams.lock().unwrap();
        datagrams[sent..]
            .iter()
            .filter(|(member, _)| *member == 2)
            .map(|(_, datagram)| {
                let mut said = Vec::new();
                walk_datagram(datagram, |message| said.extend(message));
                said
            })
            .filter(|said| !said.is_empty())
            .collect()
    }

    /// How many datagrams the network carried.
    fn sent(&self) -> usize {
        self.network.datagrams.lock().unwrap().len()
    }

    /// How many of `heard` ended.
    fn ended(heard: &[Arc<()>]) -> usize {
        heard
            .iter()
            .filter(|heard| Arc::strong_count(heard) == 1)
            .count()
    }

    fn close(self) {
        for row in std::mem::take(&mut *self.kept.lock().unwrap()) {
            self.second.release_query(row);
        }
        SessionDrive::close(&*self.first);
        SessionDrive::close(&*self.second);
    }
}

/// Each member that asks a query of a group's member with no row for it left hears that query end,
/// however many are refused while the member's group socket takes nothing, once the socket takes
/// datagrams again: no get waits out its own timeout. Their ends leave together, many in each datagram,
/// and the group is read on meanwhile, every sample another member puts heard. The CONTROL is a get
/// refused with room and ended at once, and that none ends while the socket is full. Turned red by an
/// end with no place to be kept in (`owed_finals::OWED_FINALS`), by one datagram for each end
/// (`OwedFinals::together`), and by a read that stops while the group owes one
/// (`DirectSink::stops_for_room`).
#[cfg(all(
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_owes_answers
))]
#[test]
fn every_query_refused_while_the_groups_socket_is_full_ends_once_it_has_room() {
    each_seed(|seed| {
        let group = Refusing::of(seed);
        let with_room = [Refusing::asks(&group.first, 1)];
        group.turns.until("CONTROL: the refused get to end", || {
            Refusing::ended(&with_room) == 1
        });

        let heard = group.ask_while_full(PAST);
        assert_eq!(
            (
                group.second.queries_refused(),
                Refusing::ended(&heard),
                *group.samples.lock().unwrap()
            ),
            (PAST as u64 + 1, 0, PAST),
            "read on, every sample heard, and CONTROL: nothing leaves, seed {seed:#x}"
        );
        let sent = group.sent();
        group.has_room();
        assert_eq!(
            Refusing::ended(&heard),
            PAST,
            "each get refused ended, seed {seed:#x}"
        );
        let carried = group
            .said_past(sent)
            .iter()
            .filter(|said| {
                said.iter()
                    .any(|of| matches!(of, NetworkMessage::ResponseFinal(_)))
            })
            .count();
        assert!(
            carried * 8 <= PAST,
            "{carried} datagrams for {PAST} ends, seed {seed:#x}"
        );
        group.close();
    });
}

/// The replies the maker of one says come after it.
#[cfg(all(wz_replies_together, feature = "push", wz_owes_answers))]
pub(super) struct Next<'a> {
    pub(super) answers: Vec<wz_session_core::query_sink::AnswerParts<'a>>,
    pub(super) went: std::cell::Cell<usize>,
}

#[cfg(all(wz_replies_together, feature = "push", wz_owes_answers))]
impl wz_session_core::query_sink::AnswersAfter for Next<'_> {
    fn each(&self, each: &mut dyn FnMut(&wz_session_core::query_sink::AnswerParts<'_>) -> bool) {
        let _ = self.answers.iter().all(each);
    }

    fn went(&self, count: usize) {
        self.went.set(count);
    }
}

/// A reply to a member's query leaves in one datagram with those its maker sends after it, up to the
/// first that does not go as it goes: of another key, of another QoS, to be stamped by the node, or
/// longer than the session lets a reply be. One that is to leave at once leaves alone, as does each
/// where the datagram holds no other, and one a full socket refuses takes none with it. The CONTROL is a
/// reply whose maker names none. Turned red by one that rides under the first's key or QoS as its own
/// was, by one past the bound sent, and by a count of others than those that left
/// (`GroupTx::replies`).
#[cfg(all(wz_replies_together, feature = "push", wz_owes_answers))]
#[test]
fn the_replies_after_one_leave_with_it_as_far_as_they_go_as_it_goes() {
    use wz_session_core::query_sink::{AnswerParts, QueryAnswer, ReplyError, ReplyFrom, ReplyMeta};
    use wz_session_core::sample::QosLevel;

    const KEY: &str = "demo/group/0";
    let long = [7; Refusing::REPLY + 1];
    let urgent = QosLevel::from_parts(
        wz_session_core::qos::Priority::RealTime,
        wz_session_core::qos::CongestionControl::Drop,
        false,
    );
    let express = QosLevel::from_parts(
        wz_session_core::qos::Priority::Data,
        wz_session_core::qos::CongestionControl::Drop,
        true,
    );
    fn of<'a>(key: &'a str, payload: &'a [u8], qos: QosLevel) -> AnswerParts<'a> {
        AnswerParts::keyed_meta(key, payload, ReplyMeta::new().with_qos(Some(qos)))
    }
    let alike = of(KEY, b"next", QosLevel::DEFAULT);
    let apart = [
        of("demo/group/other", b"next", QosLevel::DEFAULT),
        of(KEY, b"next", urgent),
        of(KEY, b"next", QosLevel::DEFAULT).of_program(),
        of(KEY, &long, QosLevel::DEFAULT),
    ];
    let mut cases = vec![
        (alike, Vec::new(), 0),
        (alike, vec![alike; 3], 3),
        (
            of(KEY, b"next", express),
            vec![of(KEY, b"next", express)],
            0,
        ),
    ];
    for one in apart {
        cases.push((alike, vec![one, alike], 0));
        cases.push((alike, vec![alike, one, alike], 1));
    }
    each_seed(|seed| {
        let group = Refusing::of(seed);
        let row = group.kept.lock().unwrap()[0];
        let says = |first: AnswerParts<'_>, after: &Next<'_>| {
            let answer = first.before(after);
            let from = ReplyFrom::default();
            (group.second).reply_query(row, KEY, &QueryAnswer::Sample(&answer), from)
        };
        let replies = |sent: usize| -> Vec<usize> {
            let said = group.said_past(sent);
            let of = |said: &Vec<_>| {
                let reply = |of: &&NetworkMessage| matches!(of, NetworkMessage::Response(_));
                said.iter().filter(reply).count()
            };
            said.iter().map(of).filter(|count| *count > 0).collect()
        };
        for (at, (first, answers, with)) in cases.iter().enumerate() {
            let after = Next {
                answers: answers.clone(),
                went: std::cell::Cell::new(0),
            };
            let sent = group.sent();
            assert_eq!(says(*first, &after), Ok(()), "case {at}, seed {seed:#x}");
            assert_eq!(
                (after.went.get(), replies(sent)),
                (*with, vec![1 + with]),
                "case {at}, seed {seed:#x}"
            );
        }

        // As many as the datagram holds, and the rest are left to their maker.
        let many = Next {
            answers: vec![of(KEY, &long[1..], QosLevel::DEFAULT); 4_096],
            went: std::cell::Cell::new(0),
        };
        let sent = group.sent();
        assert_eq!(says(alike, &many), Ok(()));
        let went = many.went.get();
        assert!(went > 1 && went < 4_096, "{went} beside it, seed {seed:#x}");
        assert_eq!(replies(sent), [1 + went], "seed {seed:#x}");

        group.network.full.lock().unwrap().push(2);
        let after = Next {
            answers: vec![alike; 3],
            went: std::cell::Cell::new(0),
        };
        let refused = (0..64).any(|_| {
            after.went.set(0);
            says(alike, &after) == Err(ReplyError::NoRoom)
        });
        assert!(refused && after.went.get() == 0, "seed {seed:#x}");
        group.close();
    });
}

/// A maker that comes back for the rest of its answer to a member is sent, by a session that tells its
/// declarations at a pace, one burst in each interval, those that leave together counted one by one: past
/// it a reply is refused though the socket has room, and the maker runs as the next turn comes, with no
/// other thing due, and not before. A refusal of the socket's ends the turn too, and its maker runs at each
/// after it until the socket takes the reply. The CONTROLs are a maker that does not come back, no reply of
/// which a pace holds, and the same answer with no pace, which one datagram takes whole. Turned red by a
/// turn that counts a datagram for one (`GroupTx::replies`), by a maker not told of its turn
/// (`Session::waits_its_turn`), by a group whose step is not due for it (`Session::wait_for_turn`), and
/// by one that runs before it (`Session::go_on_in_turn`).
#[cfg(all(wz_replies_paced, feature = "push"))]
#[test]
fn an_answer_to_a_group_goes_on_in_the_turns_of_a_paced_session() {
    use std::ffi::c_void;
    use wz_capi_port::{AfterAnswer, Awaited};
    use wz_session_core::query_sink::{AnswerParts, QueryAnswer, ReplyError, ReplyFrom, ReplyMeta};
    use wz_session_core::replay_pacing::ReplayPacing;
    use wz_session_core::sample::QosLevel;

    const KEY: &str = "demo/group/0";
    const BURST: usize = 3;
    const INTERVAL_MS: u64 = 4 * TURN_MS;
    if !ReplayPacing::REACHABLE {
        return;
    }
    unsafe extern "C" fn count(context: *mut c_void) {
        // SAFETY: the count of the test, which outlives its session.
        let runs = unsafe { &*context.cast::<Cell<usize>>() };
        runs.set(runs.get() + 1);
    }
    let reply = || {
        let meta = ReplyMeta::new().with_qos(Some(QosLevel::DEFAULT));
        AnswerParts::keyed_meta(KEY, b"next", meta)
    };
    each_seed(|seed| {
        let runs = Cell::new(0_usize);
        let context = std::ptr::from_ref(&runs).cast_mut().cast();
        let node = AfterAnswer::awaiting(count, context, Awaited::Room);
        let group = Refusing::of(seed);
        let row = group.kept.lock().unwrap()[0];
        // The reply and four after it: what it was answered, and how many left.
        let says = |goes_on: bool| {
            let after = Next {
                answers: vec![reply(); 4],
                went: Cell::new(0),
            };
            let answer = reply().before(&after);
            let from = ReplyFrom {
                goes_on,
                ..ReplyFrom::default()
            };
            let answer = QueryAnswer::Sample(&answer);
            let told = group.second.reply_query(row, KEY, &answer, from);
            told.map(|()| 1 + after.went.get())
        };
        let waits = || {
            // SAFETY: the node and its count outlive the session, closed below.
            unsafe {
                group
                    .second
                    .after_answer(row, std::ptr::NonNull::from(&node))
            }
        };
        assert_eq!(says(true), Ok(5), "CONTROL: no pace, seed {seed:#x}");

        let pace = ReplayPacing::new(BURST, INTERVAL_MS);
        group.second.set_replay_pacing(pace).expect("a pace");
        assert_eq!(says(true), Ok(BURST), "seed {seed:#x}");
        assert_eq!(says(true), Err(ReplyError::NoRoom), "seed {seed:#x}");
        assert_eq!(says(false), Ok(5), "CONTROL: none comes back");
        for turn in 1..=3 {
            assert_eq!(waits(), Ok(()), "turn {turn}, seed {seed:#x}");
            group.turns.for_ms(INTERVAL_MS - 2 * TURN_MS);
            assert_eq!(runs.get(), turn - 1, "not before, seed {seed:#x}");
            group.turns.for_ms(3 * TURN_MS);
            assert_eq!(runs.get(), turn, "as it came, seed {seed:#x}");
            assert_eq!(says(true), Ok(BURST), "turn {turn}, seed {seed:#x}");
        }

        group.turns.for_ms(2 * INTERVAL_MS);
        runs.set(0);
        group.network.full.lock().unwrap().push(2);
        let refused = (0..64).any(|_| {
            let refused = says(true).is_err();
            if !refused {
                group.turns.for_ms(INTERVAL_MS);
            }
            refused
        });
        assert!(refused, "a full socket refuses one, seed {seed:#x}");
        for turn in 1..=2 {
            assert_eq!(waits(), Ok(()));
            group.turns.for_ms(2 * INTERVAL_MS);
            assert_eq!(runs.get(), turn, "each turn, seed {seed:#x}");
            assert_eq!(says(true), Err(ReplyError::NoRoom), "full still");
        }
        assert_eq!(waits(), Ok(()));
        group.takes_again();
        group.turns.for_ms(2 * INTERVAL_MS);
        // The one refused is made again alone, and those after it are of the same turn.
        let took = [says(true), says(true), says(true)];
        let turn = [Ok(1), Ok(BURST - 1), Err(ReplyError::NoRoom)];
        assert_eq!((runs.get(), took), (3, turn), "seed {seed:#x}");
        group.close();
    });
}

/// What the members of a group ask one whose socket is full is answered once the socket takes datagrams
/// again: each history hears each token once, those of one datagram and of more alike, and a node that
/// joined meanwhile hears them and is heard. Nothing of it is counted lost, as nothing answered was let
/// go of. The CONTROL is that the full socket had none of it answered. Turned red by answers that share
/// a datagram told as sent before it left (`GroupTx::together`), by asks let go of with the datagram
/// refused (`answer_awaited`), or by an ask of the group's own noted with it (`Core::ask_returned`). Run
/// under each seed of `SEEDS`.
#[cfg(all(
    feature = "interest-answer",
    feature = "link-facts",
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_owes_answers
))]
#[test]
fn what_a_full_group_was_asked_is_answered_once_it_has_room() {
    const HISTORIES: usize = 4;
    const FULL_MS: u64 = 400;
    let lost = |of: &WorldMember| {
        wz_capi_port::SessionApi::session_link_counts(of).messages_lost_this_life
    };
    each_seed(|seed| {
        for (tokens, joins) in [(1, false), (1, true), (90, false), (90, true)] {
            let case = format!("{tokens} tokens, a node joins {joins}");
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            network.keeps.store(true, Ordering::SeqCst);
            let mut members = open_members(&turns, &network, 2, 0, 1_000);
            let key = |nth| format!("demo/alive/of/the/first/a/key/of/some/length/{nth:04}");
            for nth in 0..tokens {
                says(&members[0], &key(nth));
            }
            let (_, first_heard) = watch(&members[0]);
            turns.for_ms(3_300);
            let before = lost(&members[0]);
            network.full.lock().unwrap().push(1);
            if joins {
                let mut config = member_config(3, GROUP);
                config.groups[0].profile.join_interval_ms = 1_000;
                config.groups[0].profile.lease_ms = 4_000;
                members.push(turns.open(&network, 3, config).expect("the node joins"));
                says(&members[2], &key_of(3));
            }
            let asks = members.last().expect("a member asks");
            let histories: Vec<_> = (0..HISTORIES)
                .map(|_| {
                    let (_, heard) = watch(asks);
                    turns.for_ms(FULL_MS / HISTORIES as u64);
                    heard
                })
                .collect();
            let of_first = |heard: &Arc<Mutex<Vec<String>>>| {
                let heard = heard.lock().unwrap();
                let mut nths: Vec<_> = (0..tokens)
                    .map(|nth| heard.iter().filter(|told| **told == key(nth)).count())
                    .collect();
                nths.dedup();
                nths
            };
            if joins {
                assert_eq!(of_first(&histories[0]), [0], "CONTROL: {case}");
            }
            network.full.lock().unwrap().clear();
            network.writable(1);
            turns.for_ms(6_000);
            for (nth, heard) in histories.iter().enumerate() {
                assert_eq!(of_first(heard), [1], "history {nth}, {case}");
            }
            if joins {
                let told = first_heard.lock().unwrap();
                let third = told.iter().filter(|key| **key == key_of(3)).count();
                assert_eq!(third, 1, "the node is heard, {case}");
            }
            assert_eq!(lost(&members[0]) - before, 0, "counted lost, {case}");
            for session in &members {
                SessionDrive::close(&**session);
            }
        }
    });
}

/// A group whose socket takes a few datagrams more and is full then: a put that may not be dropped, of
/// more than a datagram, is refused to its program, as is one after it, what the other member asks
/// meanwhile is answered once the socket has room, and so is a put taken then heard once. None of it is
/// counted lost: a put refused is told so, and an answer that waits is no loss. The CONTROL is that the
/// puts were refused. Turned red by answers that share a datagram told as sent before it left
/// (`GroupTx::together`), however many datagrams of them had room. Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "interest-answer",
    feature = "link-facts",
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_owes_answers
))]
#[test]
fn a_put_refused_by_a_full_group_and_the_answers_that_wait_are_no_loss() {
    use wz_capi_port::SubscriberSink;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::sink::SampleRef;

    const TOKENS: usize = 90;
    /// Its lease outlives the wait of the puts, in which the first member's JOINs find no room either.
    const JOIN_MS: u64 = 5_000;
    let lost = |of: &WorldMember| {
        wz_capi_port::SessionApi::session_link_counts(of).messages_lost_this_life
    };
    let options = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(CongestionControl::Block);
    let puts = |of: &WorldMember, value: u8| {
        of.publish_on_wire_all("demo/data", &WireKey::literal(), &[value; 2_000], &options)
    };
    each_seed(|seed| {
        for room in [0, 1, 2, 5] {
            let case = format!("room for {room}, seed {seed:#x}");
            let turns = Turns::new(seed);
            turns.spend_idle_waits();
            let network = Arc::new(Network::default());
            network.keeps.store(true, Ordering::SeqCst);
            let members = open_members(&turns, &network, 2, 0, JOIN_MS);
            let key = |nth| format!("demo/alive/of/the/first/a/key/of/some/length/{nth:04}");
            for nth in 0..TOKENS {
                says(&members[0], &key(nth));
            }
            let values: Arc<Mutex<Vec<(usize, u8)>>> = Arc::default();
            let into = Arc::clone(&values);
            let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                let put = (sample.payload.len(), sample.payload[0]);
                into.lock().unwrap().push(put);
            });
            members[1]
                .declare_entity_on_wire(
                    "demo/data",
                    WireKey::literal(),
                    None,
                    ListenerAsk::subscriber(Locality::Any, sink),
                )
                .expect("a session with ids left declares");
            turns.for_ms(3_300);
            let before = lost(&members[0]);

            let fills = |room: usize| {
                let of = Arc::downgrade(&network);
                let left = Mutex::new(room);
                Box::new(move || {
                    let mut left = left.lock().unwrap();
                    *left = left.saturating_sub(1);
                    if let Some(network) = of.upgrade().filter(|_| *left == 0) {
                        network.full.lock().unwrap().push(1);
                    }
                    *left != 0
                })
            };
            if room == 0 {
                network.full.lock().unwrap().push(1);
            } else {
                *network.probe.lock().unwrap() = Some((1, fills(room)));
            }
            let (_, asked_first) = watch(&members[1]);
            turns.for_ms(50);
            let refused = [puts(&members[0], 1), puts(&members[0], 2)];
            assert!(
                refused.iter().any(Result::is_err),
                "CONTROL: {case}: {refused:?}"
            );
            let (_, asked_then) = watch(&members[1]);
            turns.for_ms(100);

            *network.probe.lock().unwrap() = None;
            network.full.lock().unwrap().clear();
            network.writable(1);
            turns.for_ms(6_000);
            assert!(puts(&members[0], 3).is_ok(), "{case}");
            turns.for_ms(200);
            let taken = refused.iter().filter(|put| put.is_ok()).count() + 1;
            let values = values.lock().unwrap();
            assert_eq!(values.len(), taken, "{case}: {values:?}");
            assert_eq!(values.last(), Some(&(2_000, 3)), "{case}");
            for (heard, whose) in [(&asked_first, "first"), (&asked_then, "second")] {
                let heard = heard.lock().unwrap();
                let times: Vec<_> = (0..TOKENS)
                    .map(|nth| heard.iter().filter(|told| **told == key(nth)).count())
                    .collect();
                assert_eq!(times, [1; TOKENS], "the {whose} ask, {case}");
            }
            assert_eq!(lost(&members[0]) - before, 0, "counted lost, {case}");
            for session in &members {
                SessionDrive::close(&**session);
            }
        }
    });
}

/// The ends a group owes leave before what its program puts as the socket takes datagrams again, so a
/// program that puts without a pause takes none of the room they wait for. The CONTROL is the put, which
/// leaves behind them. Turned red by a put sent before the ends owed (`GroupTx::send`).
#[cfg(all(
    feature = "push",
    feature = "query",
    feature = "queryable",
    wz_owes_answers
))]
#[test]
fn what_a_group_owes_leaves_before_what_its_program_puts() {
    each_seed(|seed| {
        let group = Refusing::of(seed);
        let heard = group.ask_while_full(3);
        let sent = group.sent();
        group.takes_again();
        Refusing::puts(&group.second, "demo/own");
        let said: Vec<_> = group.said_past(sent).into_iter().flatten().collect();
        let ends = said
            .iter()
            .take_while(|of| !matches!(of, NetworkMessage::Push(_)))
            .filter(|of| matches!(of, NetworkMessage::ResponseFinal(_)))
            .count();
        assert_eq!(
            ends,
            heard.len(),
            "before the put, seed {seed:#x}: {said:?}"
        );
        assert!(
            matches!(said.last(), Some(NetworkMessage::Push(_))),
            "CONTROL: the put left, seed {seed:#x}"
        );
        group.close();
    });
}

/// Two members of a group about to meet: one that stood, and one that opens beside it and is not
/// heard by it yet, so its first word reaches a node that knows no member at its address.
struct Meeting {
    turns: Turns,
    holder: EngineHold<WorldMember>,
    reader: EngineHold<WorldMember>,
}

impl Meeting {
    /// The two of `seed`, each beaconing at `join_ms`, the holder's token `stood` declared before the
    /// reader opened.
    fn of(seed: u64, join_ms: u64, stood: &str) -> Self {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let open = |member| {
            let mut config = member_config(member, GROUP);
            config.groups[0].profile.join_interval_ms = join_ms;
            config.groups[0].profile.lease_ms = join_ms * 4;
            turns
                .open(&network, member, config)
                .expect("the member joins")
        };
        let holder = open(2);
        says(&holder, stood);
        turns.for_ms(300);
        let reader = open(1);
        Self {
            turns,
            holder,
            reader,
        }
    }

    /// Step `member` alone.
    fn step(member: &WorldMember) {
        SessionDrive::step_once(member, 0).expect("a member no read task steps");
    }

    fn close(self) {
        SessionDrive::close(&*self.reader);
        SessionDrive::close(&*self.holder);
    }
}

/// The keys a liveliness subscriber of `session` is told alive and gone, in order.
fn watch_ends(session: &WorldMember) -> Arc<Mutex<Vec<(LivelinessSampleKind, String)>>> {
    let heard: Arc<Mutex<Vec<(LivelinessSampleKind, String)>>> = Arc::default();
    let into = Arc::clone(&heard);
    let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
        into.lock()
            .unwrap()
            .push((sample.kind, sample.keyexpr.to_owned()));
    });
    session
        .declare_entity_on_wire(
            "demo/alive/**",
            WireKey::literal(),
            None,
            ListenerAsk::liveliness_subscriber(false, sink),
        )
        .expect("the engine has liveliness");
    heard
}

/// A token a node declares while another opens beside it is told to the other's subscriber, which
/// asked for no history, once, whenever in the meeting it is declared: before the node read the
/// other's JOIN, whose answer is the JOIN the other knows it by, and after. No datagram is lost. The
/// CONTROL is the token that stood before the other opened, which is told to none. Turned red by a
/// declaration dropped for the want of a member at its address (`unmet::Unmet`). Run under each
/// seed of `SEEDS`, at a JOIN each second and at zenoh-pico's interval.
#[test]
fn a_token_said_as_two_nodes_meet_is_told_whenever_it_is_said() {
    const STOOD: &str = "demo/alive/stood";
    const SAID: &str = "demo/alive/said";
    const STEP_US: u64 = 20;
    /// When the holder's reader wakes to the other's JOIN.
    const WAKES_US: u64 = 500;
    each_seed(|seed| {
        for join_ms in [1_000, 2_500] {
            for said_us in (0..=1_000).step_by(STEP_US as usize) {
                let met = Meeting::of(seed, join_ms, STOOD);
                let (_, heard) = watch_with(&met.reader, false);
                for at_us in (0..=1_500).step_by(STEP_US as usize) {
                    if at_us == said_us {
                        says(&met.holder, SAID);
                    }
                    Meeting::step(&met.reader);
                    if at_us >= WAKES_US {
                        Meeting::step(&met.holder);
                    }
                    met.turns.passes_us(STEP_US);
                }
                met.turns.for_ms(3 * join_ms);
                assert_eq!(
                    *heard.lock().unwrap(),
                    [SAID],
                    "seed {seed:#x}, JOINs each {join_ms} ms, said at {said_us} us"
                );
                met.close();
            }
        }
    });
}

/// A token that came before the node that said it was met is told to the subscribers that stood as
/// it came, and to one declared since that asked for history, each once, and not to one declared
/// since that asked for none. Turned red by such a token told as one that comes as its member is met
/// (`TokenNews::came_after`). Run under each seed of `SEEDS`.
#[test]
fn a_subscriber_without_history_is_told_no_token_that_came_before_it() {
    const STOOD: &str = "demo/alive/stood";
    const SAID: &str = "demo/alive/said";
    each_seed(|seed| {
        let met = Meeting::of(seed, 1_000, STOOD);
        let (_, before) = watch_with(&met.reader, false);
        Meeting::step(&met.reader);
        says(&met.holder, SAID);
        Meeting::step(&met.reader);
        let (_, since) = watch_with(&met.reader, false);
        let (_, asked) = watch_with(&met.reader, true);
        met.turns.for_ms(3_000);
        assert_eq!(*before.lock().unwrap(), [SAID], "stood, seed {seed:#x}");
        assert_eq!(*since.lock().unwrap(), [""; 0], "since, seed {seed:#x}");
        let mut asked = asked.lock().unwrap().clone();
        asked.sort();
        assert_eq!(asked, [SAID, STOOD], "with history, seed {seed:#x}");
        met.close();
    });
}

/// What a node says before it is met is read in the order it was said: a token it takes back is told
/// alive and gone, and one it leaves is told alone. Turned red by what came first of a node not met
/// read last, or by its retractions dropped (`unmet::Unmet`). Run under each seed of `SEEDS`.
#[test]
fn what_a_node_said_before_it_was_met_is_read_in_its_order() {
    use LivelinessSampleKind::{Delete, Put};
    const STOOD: &str = "demo/alive/stood";
    const TAKEN_BACK: &str = "demo/alive/back";
    const LEFT: &str = "demo/alive/left";
    each_seed(|seed| {
        let met = Meeting::of(seed, 1_000, STOOD);
        let heard = watch_ends(&met.reader);
        let token = met
            .holder
            .declare_entity_on_wire(TAKEN_BACK, WireKey::literal(), None, ListenerAsk::token(()))
            .expect("the engine has liveliness");
        says(&met.holder, LEFT);
        met.holder.undeclare_entity(token.id);
        met.turns.for_ms(3_000);
        assert_eq!(
            *heard.lock().unwrap(),
            [
                (Put, TAKEN_BACK.to_owned()),
                (Put, LEFT.to_owned()),
                (Delete, TAKEN_BACK.to_owned())
            ],
            "seed {seed:#x}"
        );
        met.close();
    });
}

/// A node that opens its transport anew fifty times a second, each time at another address under the id
/// it had, as zenoh-pico does at each declaration that names a key by a number it was not told
/// (`vendor/zenoh-pico/src/session/interest.c` @ `_Z_ERROR_RETURN(_Z_ERR_KEYEXPR_UNKNOWN);`), hears
/// each value put and each query while it stands, and is answered each time it asks: what is said to it
/// goes behind a JOIN, however lately the last left. Each member's JOINs alone in a datagram are no more
/// than the node's openings and its asks, a silent member's too, each opening being at a new address; and
/// none leaves once the node stays, two members answering no JOIN of each other's. The CONTROL is a JOIN each
/// interval of a member that says nothing. Turned red by a message that takes no JOIN ahead
/// (`MulticastDispatcher::tells_owed_join`), by an answer kept for the JOIN's time
/// (`DirectSink::answer_member`), or by more JOINs than one for each opening and ask. Run under
/// each seed of `SEEDS`.
#[cfg(all(
    feature = "interest-answer",
    feature = "push",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn a_node_that_opens_anew_all_the_while_hears_what_is_said_to_it() {
    use wz_session_core::locality::Locality;
    const OPENINGS: u16 = 78;
    const APART_MS: u64 = 20;
    /// One opening in so many the node asks, and one in so many it is asked.
    const NTH: u16 = 8;
    let options =
        wz_session_core::publish_options::PublishOptions::put().with_locality(Locality::Remote);
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        network.keeps.store(true, Ordering::SeqCst);
        let members = open_members(&turns, &network, 2, 0, 60_000);
        turns.for_ms(OPENING_MS);
        let joins = || [1, 2].map(|member| joins_alone(&network, member, 0));
        let lasts_ms = u64::from(OPENINGS) * APART_MS;
        // At most: one an interval, and those the interval widens by.
        let apart = usize::try_from(lasts_ms / JOIN_APART_MS).expect("a few")
            + (JOIN_APART_MS / JOIN_AGAIN_MS).ilog2() as usize
            + 2;
        let mut missed = Vec::new();
        for says in [true, false] {
            let before = joins();
            let mut asked = 0;
            for opening in 0..OPENINGS {
                let mut stock = Stock::opens(&network, true);
                let port = 10_000 + opening + if says { 0 } else { OPENINGS };
                let from = format!("udp/192.0.2.{STOCK}:{port}");
                for member in [1, 2] {
                    hand_in_from(&network, member, &from, &beacon(STOCK));
                }
                turns.turn_of(3, 1);
                let asks = says && opening % NTH == 1;
                let is_asked = says && opening % NTH == 2;
                if says {
                    members[0]
                        .publish_on_wire_all("demo/said", &WireKey::literal(), b"said", &options)
                        .expect("a put the group carries");
                }
                if is_asked {
                    let mut ask = wz_session_core::query_options::QueryOptions::get();
                    ask.allowed_destination = Locality::Remote;
                    ask.timeout_ms = 10;
                    let of = wz_capi_port::GetOf::Query(ask.ask());
                    let _ = get(&members[0], "demo/asked", of);
                }
                turns.turn_of(3, 4);
                if asks {
                    asked += 1;
                    let key = Some((0, Some("demo/alive/**")));
                    let ask = build_interest_exact(1, InterestKinds::TOKENS, true, false, key);
                    let ask = encode_frame_with_interest(0, ask.expect("an Interest"), true);
                    for member in [1, 2] {
                        hand_in_from(&network, member, &from, &ask);
                    }
                }
                for _ in 5..APART_MS {
                    turns.turn_of(3, 1);
                }
                stock.reads(&network);
                let heard = (stock.puts, stock.queries);
                if heard != (usize::from(says), usize::from(is_asked)) {
                    missed.push(format!("opening {opening}: {heard:?}"));
                }
                // The members ask each other too, under ids of their own.
                for told in [&mut stock.tokens, &mut stock.ends] {
                    told.retain(|(id, _)| *id == 1);
                    told.sort_unstable();
                }
                let whole: &[(u64, u8)] = if asks { &[(1, 1), (1, 2)] } else { &[] };
                if stock.tokens != whole || stock.ends != whole {
                    let (tokens, ends) = (&stock.tokens, &stock.ends);
                    missed.push(format!("opening {opening}: {tokens:?} {ends:?}"));
                }
            }
            let said = [0, 1].map(|at| joins()[at] - before[at]);
            let most = usize::from(OPENINGS) + asked;
            assert!(
                said[0] <= most && said[1] <= most,
                "{said:?}, says {says}, seed {seed:#x}"
            );
            assert!(said[1] >= apart / 2, "CONTROL: {said:?}, seed {seed:#x}");
        }
        assert!(missed.is_empty(), "seed {seed:#x}: {missed:#?}");
        turns.for_ms(OPENING_MS);
        let before = joins();
        turns.for_ms(2_000);
        assert_eq!(joins(), before, "the node stays, seed {seed:#x}");
        for session in &members {
            SessionDrive::close(&**session);
        }
    });
}

/// A node that opens its transport again and again beside a member that stays and puts, each time at
/// another port under the id it had and with its numbers from 0, and that takes nothing of the member
/// before a JOIN of it, hears each value put once the member read its first JOIN. It opens anew 5 ms
/// behind that one and says so 5 ms later: no datagram tells the member of the socket that opened
/// meanwhile, so each value it puts then brings the JOIN itself. So whether the member names keys by a
/// list or holds none, as the list that has the node open anew is another's, whether it leaves with a
/// Close or not, and 80 or 400 ms between the rounds. Turned red by a value that leaves apart from the
/// JOIN ahead of it (`GroupTx::lays_join`), and by a JOIN from an address no member stood at that is
/// paced as one from its own (`JoinDebt::owe`). Run under each seed of `SEEDS`.
#[cfg(all(feature = "push", feature = "group-key-form"))]
#[test]
fn a_node_that_opens_twice_in_a_row_hears_what_is_put_since_its_first_join() {
    use wz_session_core_test_support as fx;
    /// The milliseconds of a round, and when in it the node forgets the member and opens again.
    const PUTS_MS: u64 = 60;
    const FORGETS_MS: u64 = 5;
    const AGAIN_MS: u64 = 10;
    let options = wz_session_core::publish_options::PublishOptions::put()
        .with_locality(wz_session_core::locality::Locality::Remote);
    each_seed(|seed| {
        let cases = [(false, 80), (false, 400), (true, 80)];
        for (lists, (closes, rest_ms)) in [false, true]
            .into_iter()
            .flat_map(|lists| cases.map(|case| (lists, case)))
        {
            let case = format!("lists {lists}, closes {closes}, {rest_ms} ms, seed {seed:#x}");
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            network.keeps.store(true, Ordering::SeqCst);
            let member = open_naming(&turns, &network, 1, lists);
            turns.for_ms(1_000);
            let at = |port: u16| format!("udp/192.0.2.{STOCK}:{port}");
            let opens = |port: u16| {
                hand_in_from(&network, 1, &at(port), &beacon(STOCK));
                let said = fx::decl_subscriber(1, 0, Some("demo/said"));
                let said = fx::declare_envelope_decl_subscriber(said);
                let said = wz_session_core::frame_encode::encode_frame_with_declare(0, said, true);
                hand_in_from(&network, 1, &at(port), &said);
            };
            let mut port = 10_000;
            let mut lost = Vec::new();
            for round in 0..20 {
                opens(port);
                let mut stock = Stock::opens(&network, true);
                for ms in 0..PUTS_MS {
                    if ms == FORGETS_MS {
                        stock.known.clear();
                    }
                    if ms == AGAIN_MS {
                        stock.known.clear();
                        if closes {
                            let close = wz_session_core::handshake_encode::encode_multicast_close();
                            hand_in_from(&network, 1, &at(port), &close);
                        }
                        port += 1;
                        opens(port);
                    }
                    turns.turn_of(1, 0);
                    let before = stock.puts;
                    member
                        .publish_on_wire_all("demo/said", &WireKey::literal(), b"v", &options)
                        .expect("a put the group carries");
                    stock.reads(&network);
                    if stock.puts == before {
                        lost.push((round, ms));
                    }
                    turns.turn_of(1, 1);
                }
                port += 1;
                turns.for_ms(rest_ms);
            }
            assert!(lost.is_empty(), "{lost:?} (round, ms) unheard, {case}");
            SessionDrive::close(&*member);
        }
    });
}

/// A node that opens its transport anew at another's declaration of a key by a number it was not told,
/// long after a member met it, hears each value the member puts from that declaration on: the member
/// reads it too, and the values it puts within [`JOIN_APART_MS`] of the first behind it bring the JOIN
/// themselves, ahead of any word of the socket that opened. So whether the member names keys by a list
/// or holds none. The CONTROLs are a declaration of a key in full, which has no node open anew and no
/// value take a JOIN along, and a value put later, which goes alone. Turned red by a member that marks no
/// JOIN to go along at such a declaration (`GroupNotes::hear_numbered`), by one that marks it at each, or
/// by a mark that the end of the time before it takes with it (`GroupTx::lays_join`). Run under each seed
/// of `SEEDS`.
#[cfg(all(feature = "push", feature = "group-key-form"))]
#[test]
fn a_value_put_behind_anothers_declaration_by_number_is_heard_where_its_socket_opens() {
    use wz_session_core_test_support as fx;
    const LISTS: u8 = STOCK + 1;
    /// How long after the declaration the node says that it opened.
    const AGAIN_MS: u64 = 5;
    let declares = |sn: u64, number: u16| {
        let key = if number == 0 { "demo/other" } else { "/other" };
        let said = fx::decl_subscriber_nonlocal(1 + sn, number, Some(key));
        let said = fx::declare_envelope_decl_subscriber(said);
        wz_session_core::frame_encode::encode_frame_with_declare(sn, said, true)
    };
    each_seed(|seed| {
        for lists in [false, true] {
            let case = format!("lists {lists}, seed {seed:#x}");
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            network.keeps.store(true, Ordering::SeqCst);
            let member = open_naming(&turns, &network, 1, lists);
            turns.for_ms(1_000);
            let at = |port: u16| format!("udp/192.0.2.{STOCK}:{port}");
            hand_in(&network, 1, LISTS, &beacon(LISTS));
            hand_in_from(&network, 1, &at(10_000), &beacon(STOCK));
            turns.for_ms(4 * JOIN_APART_MS);
            let alone = |what: &str| {
                let sent = datagrams_of_a_put(&network, &member, b"v");
                let rides = sent.iter().any(|datagram| is_heard_alone(datagram));
                assert!(!sent.is_empty() && !rides, "CONTROL: {what}, {case}");
            };
            alone("before any");
            // Apart by more than the time the values take a JOIN along, and by less.
            for (round, rest_ms) in [4 * JOIN_APART_MS, JOIN_APART_MS - 10, JOIN_APART_MS]
                .into_iter()
                .enumerate()
            {
                let sn = 2 * round as u64;
                if rest_ms != JOIN_APART_MS {
                    hand_in(&network, 1, LISTS, &declares(sn, 0));
                }
                turns.turn_of(1, 0);
                if round == 0 {
                    alone("a key in full");
                }
                hand_in(&network, 1, LISTS, &declares(sn + 1, 7));
                let mut stock = Stock::opens(&network, true);
                turns.turn_of(1, 0);
                for ms in 0..JOIN_APART_MS - 10 {
                    if ms == AGAIN_MS {
                        let port = 10_001 + round as u16;
                        hand_in_from(&network, 1, &at(port), &beacon(STOCK));
                        // The socket that says so hears nothing said before, its own answer but.
                        stock.known.clear();
                    }
                    turns.turn_of(1, 0);
                    let before = stock.puts;
                    let _ = datagrams_of_a_put(&network, &member, b"v");
                    stock.reads(&network);
                    assert_ne!(
                        stock.puts, before,
                        "{ms} ms behind it, round {round}, {case}"
                    );
                    turns.turn_of(1, 1);
                }
                turns.for_ms(rest_ms);
            }
            turns.for_ms(4 * JOIN_APART_MS);
            alone("once the node stays");
            // One read while the values take a JOIN along begins that time anew.
            let sent = || datagrams_of_a_put(&network, &member, b"v");
            for sn in [20, 21] {
                hand_in(&network, 1, LISTS, &declares(sn, 7));
                turns.turn_of(1, 0);
                assert!(
                    sent().iter().any(|sent| is_heard_alone(sent)),
                    "{sn}, {case}"
                );
                turns.for_ms(JOIN_APART_MS * 3 / 5);
            }
            assert!(
                sent().iter().any(|sent| is_heard_alone(sent)),
                "anew, {case}"
            );
            turns.for_ms(JOIN_APART_MS);
            alone("once that time is over");
            SessionDrive::close(&*member);
        }
    });
}

/// Among members that each showed they hold the group's list a declaration by its number has no node
/// open anew, and a value put behind one goes alone. The CONTROL is that the declaration leaves by the
/// number. Turned red by a member that takes a JOIN along there (`GroupNotes::hear_numbered`). Run under
/// each seed of `SEEDS`.
#[cfg(all(feature = "push", feature = "group-key-form"))]
#[test]
fn a_value_put_behind_a_declaration_by_number_goes_alone_among_members_that_hold_the_list() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        network.keeps.store(true, Ordering::SeqCst);
        let opened = [1, 2].map(|member| open_naming(&turns, &network, member, true));
        let [puts, declares] = &opened;
        turns.for_ms(4 * JOIN_APART_MS);
        let since = network.datagrams.lock().unwrap().len();
        let sink =
            wz_capi_port::SubscriberSink::shared(|_: &wz_session_core::sink::SampleRef<'_>| {});
        let ask = ListenerAsk::subscriber(wz_session_core::locality::Locality::Any, sink);
        declares
            .declare_entity_on_wire("demo/listed", WireKey::literal(), None, ask)
            .expect("a session with ids left declares");
        turns.turn();
        let mut numbers = Vec::new();
        for (from, datagram) in &network.datagrams.lock().unwrap()[since..] {
            walk_datagram(datagram, |said| {
                if let (2, Some(NetworkMessage::Declare(declare))) = (*from, said) {
                    if let DeclareVariantIn::CodecZenohDeclSubscriber(of) = &declare.body {
                        numbers.push(id_and_suffix(&of.keyexpr.body).0);
                    }
                }
            });
        }
        assert_eq!(numbers, [1], "CONTROL: by its number, seed {seed:#x}");
        let sent = datagrams_of_a_put(&network, puts, b"v");
        assert!(!sent.is_empty(), "CONTROL: it left, seed {seed:#x}");
        let rides = sent.iter().any(|datagram| is_heard_alone(datagram));
        assert!(!rides, "seed {seed:#x}");
        for session in &opened {
            SessionDrive::close(&**session);
        }
    });
}

/// Member `member`, whose group names keys by a list where `lists` says so, and which says no JOIN of
/// its own while the test runs.
#[cfg(all(feature = "group-key-form", feature = "push"))]
fn open_naming(
    turns: &Turns,
    network: &Arc<Network>,
    member: u8,
    lists: bool,
) -> EngineHold<WorldMember> {
    use wz_session_core::policy::GroupKeyForm;
    use wz_session_core::shared_key_ids::KeyIds;
    let mut config = member_config(member, GROUP);
    config.groups[0].profile.join_interval_ms = 60_000;
    config.groups[0].profile.lease_ms = 240_000;
    let mut policy = crate::engine::resolve_policy(&config);
    let (form, ids) = if lists {
        let ids = KeyIds::new([(1, "demo/listed")]).expect("a valid list");
        (GroupKeyForm::Shared, crate::OpenKeyIds::shared(ids))
    } else {
        (GroupKeyForm::Whole, crate::OpenKeyIds::none())
    };
    policy
        .select_group_key_form(form)
        .expect("the test build's domain holds both");
    turns
        .open_holding_under(network, member, config, policy, ids)
        .expect("the member joins")
}

/// The datagrams `session` sends the group by a put of `payload` on `demo/said`.
#[cfg(all(feature = "group-key-form", feature = "push"))]
fn datagrams_of_a_put(network: &Network, session: &WorldMember, payload: &[u8]) -> Vec<Vec<u8>> {
    let options = wz_session_core::publish_options::PublishOptions::put()
        .with_locality(wz_session_core::locality::Locality::Remote);
    let before = network.datagrams.lock().unwrap().len();
    session
        .publish_on_wire_all("demo/said", &WireKey::literal(), payload, &options)
        .expect("a put the group carries");
    let datagrams = network.datagrams.lock().unwrap();
    (datagrams[before..].iter())
        .map(|(_, datagram)| datagram.clone())
        .collect()
}

/// Whether a node that hears `datagram` and nothing before it takes the value in it: behind a JOIN that
/// states the number of its frame.
#[cfg(all(feature = "group-key-form", feature = "push"))]
fn is_heard_alone(datagram: &[u8]) -> bool {
    let Some((join, len)) = read_join(datagram) else {
        return false;
    };
    let frame = parse_inbound_consuming(&datagram[len..]);
    let Ok((InboundFrame::Frame { sn, .. }, _)) = frame else {
        return false;
    };
    let mut puts = 0;
    walk_datagram(datagram, |message| {
        puts += usize::from(matches!(message, Some(NetworkMessage::Push(_))));
    });
    join.body.next_sn_reliable == sn && puts == 1
}

/// A node beside one that holds the group's list, which opens its transport anew over and over, hears
/// each value a session that names keys by that list or holds none puts within [`JOIN_APART_MS`] of the
/// JOIN that answered it, wherever between two of them its socket opened: each leaves in one datagram with
/// a JOIN that states its number. A node that stood all the while hears each once, and so does a member of
/// this engine. A value put later goes alone, whatever JOIN left meanwhile. Turned red by a value that
/// leaves apart from the JOIN ahead of it
/// (`GroupTx::lays_join`), by a JOIN asked for meanwhile that keeps the values at it
/// (`GroupTx::join_at_once`), or by a JOIN that states another number than its frame's. Run under each
/// seed of `SEEDS`.
#[cfg(all(feature = "group-key-form", feature = "push"))]
#[test]
fn a_value_put_behind_a_node_that_opened_anew_is_heard_wherever_its_socket_opens() {
    use wz_session_core::sink::SampleRef;
    /// How long after the node opened a value is put for certain within the time, or past it.
    const WITHIN_MS: u64 = JOIN_APART_MS - 2 * TURN_MS;
    each_seed(|seed| {
        for lists in [true, false] {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            network.keeps.store(true, Ordering::SeqCst);
            let opened = [1, 2].map(|member| open_naming(&turns, &network, member, lists));
            let [says, hears] = &opened;
            let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
            let into = Arc::clone(&heard);
            let sink = wz_capi_port::SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                into.lock().unwrap().extend_from_slice(sample.payload);
            });
            let any = wz_session_core::locality::Locality::Any;
            hears
                .declare_entity_on_wire(
                    "demo/said",
                    WireKey::literal(),
                    None,
                    ListenerAsk::subscriber(any, sink),
                )
                .expect("a session with ids left declares");
            turns.for_ms(1_000);
            let mut stood = Stock::opens(&network, false);
            stood.at = 0;
            let mut said = Vec::new();
            let mut alone = |within: bool, what: &str| {
                said.push(said.len() as u8);
                let value = &said[said.len() - 1..];
                let sent = datagrams_of_a_put(&network, says, value);
                let is_heard = sent.iter().any(|datagram| is_heard_alone(datagram));
                assert_eq!(is_heard, within, "{what}, lists {lists}, seed {seed:#x}");
                assert!(!sent.is_empty(), "CONTROL: it left, {what}, seed {seed:#x}");
            };
            alone(false, "before the node opened");
            for opening in 0..4 {
                let from = format!("udp/192.0.2.{STOCK}:{}", 10_000 + opening);
                hand_in_from(&network, 1, &from, &beacon(STOCK));
                // The session reads the JOIN, and the value, the first thing it says, takes its own ahead.
                turns.turn_of(1, 0);
                for _ in 0..WITHIN_MS / TURN_MS {
                    alone(true, "while the node opens anew");
                    turns.turn();
                }
                if opening == 2 {
                    says.send_join_on_groups().expect("the group takes a JOIN");
                }
                turns.for_ms(4 * TURN_MS);
                alone(false, "once the node stays");
                turns.for_ms(JOIN_APART_MS);
            }
            turns.for_ms(200);
            stood.reads(&network);
            assert_eq!(stood.puts, said.len(), "a node that stood, seed {seed:#x}");
            assert_eq!(*heard.lock().unwrap(), said, "a member, seed {seed:#x}");
            for session in &opened {
                SessionDrive::close(&**session);
            }
        }
    });
}

/// What a value takes of the group's link is the same while a node opens anew as before: one whose frame
/// leaves no room for the JOIN goes alone, and one past a frame in as many fragments. Turned red by a
/// JOIN that has the message behind it cut or lost (`PlaceState::push_behind`). Run under each seed of
/// `SEEDS`.
#[cfg(all(feature = "group-key-form", feature = "push"))]
#[test]
fn a_value_with_no_room_for_the_join_is_sent_as_it_was() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        network.keeps.store(true, Ordering::SeqCst);
        let session = open_naming(&turns, &network, 1, true);
        turns.for_ms(1_000);
        let put = |len: usize| datagrams_of_a_put(&network, &session, &vec![0x5a; len]);
        // The longest value whose frame is one datagram of the group.
        let whole = (1_000..8_000).find(|len| put(len + 1).len() != 1);
        let whole = whole.expect("a value past a datagram goes in fragments");
        let lengths = [whole, whole - 1, whole + 1, 3 * whole];
        let sent = || lengths.map(|len| put(len).iter().map(Vec::len).collect::<Vec<_>>());
        let before = sent();
        assert_eq!(before[0].len(), 1, "CONTROL: it fills one, seed {seed:#x}");
        assert_eq!(
            before[2].len(),
            2,
            "CONTROL: it goes in two, seed {seed:#x}"
        );
        let from = format!("udp/192.0.2.{STOCK}:10000");
        hand_in_from(&network, 1, &from, &beacon(STOCK));
        turns.turn_of(1, 0);
        assert!(
            put(100).iter().any(|datagram| is_heard_alone(datagram)),
            "CONTROL: a shorter one goes with the JOIN, seed {seed:#x}"
        );
        assert_eq!(sent(), before, "seed {seed:#x}");
        SessionDrive::close(&*session);
    });
}

/// What a program says from a callback on a value goes behind a JOIN where the node that put the value
/// opened anew just before it, at its address or at another, and both are read in one step. Turned red
/// by a member met whose JOIN no message takes ahead before the step ends
/// (`GroupNotes::awaits_join`). Run under each seed of `SEEDS`.
#[cfg(feature = "push")]
#[test]
fn what_a_callback_says_to_a_node_that_opened_anew_goes_behind_a_join() {
    use wz_capi_port::SubscriberSink;
    use wz_session_core::frame_encode::encode_frame_with_push;
    use wz_session_core::locality::Locality;
    use wz_session_core::push_build::build_push_literal;
    const LIVES: u16 = 20;
    each_seed(|seed| {
        for moves in [false, true] {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            network.keeps.store(true, Ordering::SeqCst);
            let members = open_members(&turns, &network, 1, 0, 60_000);
            let weak = EngineHold::downgrade(&members[0]);
            let answers =
                SubscriberSink::shared(move |_: &wz_session_core::sink::SampleRef<'_>| {
                    let options = wz_session_core::publish_options::PublishOptions::put()
                        .with_locality(Locality::Remote);
                    let session = weak.upgrade().expect("the session stands");
                    (session.publish_on_wire_all(
                        "demo/said",
                        &WireKey::literal(),
                        b"said",
                        &options,
                    ))
                    .expect("a put the group carries");
                });
            let ask = ListenerAsk::subscriber(Locality::Remote, answers);
            (members[0].declare_entity_on_wire("demo/heard", WireKey::literal(), None, ask))
                .expect("a row is free");
            turns.for_ms(1_000);
            let mut missed = Vec::new();
            for life in 0..LIVES {
                let mut stock = Stock::opens(&network, true);
                let port = 10_000 + if moves { life } else { 0 };
                let from = format!("udp/192.0.2.{STOCK}:{port}");
                let put = build_push_literal("demo/heard", b"heard").expect("a put");
                let mut opens = beacon(STOCK);
                let put = encode_frame_with_push(0, put, true);
                // In one datagram too, which no step ends inside of.
                if life % 2 == 0 {
                    opens.extend_from_slice(&put);
                    hand_in_from(&network, 1, &from, &opens);
                } else {
                    hand_in_from(&network, 1, &from, &opens);
                    hand_in_from(&network, 1, &from, &put);
                }
                turns.turn_of(6, 1);
                stock.reads(&network);
                if stock.puts != 1 {
                    missed.push(life);
                }
            }
            assert!(
                missed.is_empty(),
                "moves {moves}, seed {seed:#x}: {missed:?}"
            );
            SessionDrive::close(&*members[0]);
        }
    });
}

/// A node that comes back, started again under its id, and whose first words a network drops for a while, with those said to it or alone, is known and heard soon after that: a session's
/// matching listener stands matched, the node hears each value put, and each get is answered, whenever
/// the others' beacons fall, whether the row of its life before stands, ends meanwhile or ended long
/// before, and whether its port may have been another session's. A beacon alone would leave it unknown
/// for up to the time between two. The CONTROLs are the match ahead of its end, and that none of it is
/// heard while the words are dropped. Turned red by a JOIN said once as a session opens
/// (`GroupTx::join_at_once`). Run under each seed of `SEEDS`.
#[cfg(all(
    feature = "connectivity",
    feature = "filter-listeners",
    feature = "push",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn a_node_whose_first_words_are_lost_is_known_and_heard_soon() {
    comes_back_soon(&[&[(2, 1)], &[(2, 1), (1, 2)]]);
}

/// The same of a node that is heard and hears nothing of what it is answered: the JOIN that answers its own
/// is dropped with the rest.
#[cfg(all(
    feature = "connectivity",
    feature = "filter-listeners",
    feature = "push",
    feature = "query",
    feature = "queryable"
))]
#[test]
fn a_node_that_lost_the_answer_to_its_join_hears_the_group_soon() {
    comes_back_soon(&[&[(1, 2)]]);
}

/// The JOIN of a member that is known is answered by none, however often it comes, so what two say as they
/// meet ends. The CONTROL is the member's own beacons. Turned red by a JOIN answered whoever said it
/// (`MulticastDispatcher::take_owed_join`), or said close behind each (`GroupTx::join_at_once`).
#[test]
fn the_join_of_a_member_that_is_known_is_answered_by_none() {
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let members = [(1, 60_000), (2, 100)].map(|(member, join_ms)| {
            let mut config = member_config(member, GROUP);
            config.groups[0].profile.join_interval_ms = join_ms;
            config.groups[0].profile.lease_ms = 180_000;
            turns.open(&network, member, config).expect("it joins")
        });
        turns.for_ms(OPENING_MS);
        let before = [1, 2].map(|member| network.beacons_of(member));
        turns.for_ms(5_000);
        let said =
            [1, 2].map(|member| network.beacons_of(member) - before[usize::from(member) - 1]);
        assert_eq!(said[0], 0, "seed {seed:#x}: {said:?}");
        assert!(said[1] >= 40, "CONTROL: {said:?}, seed {seed:#x}");
        for member in &members {
            SessionDrive::close(&**member);
        }
    });
}

/// What the JOINs said close together come to in a group of 2, 8 and 16: as all start in one instant, each
/// says those of its opening and one for each that joins behind it at the most; as one comes to those that
/// stand, each says the JOIN that answers it and three behind it, and the one that comes those of its
/// opening. Turned red by a count that goes by the members met (`RowCells::come_nearer`).
#[test]
fn a_node_that_comes_has_each_member_say_four_joins_however_many_they_are() {
    const OPENING: usize = 1 + JOINS_BEGUN as usize;
    for count in [2, 8, 16] {
        let turns = Turns::new(1);
        let network = Arc::new(Network::default());
        network.keeps.store(true, Ordering::SeqCst);
        let open = |member| {
            let mut config = member_config(member, GROUP);
            config.groups[0].profile.join_interval_ms = 600_000;
            config.groups[0].profile.lease_ms = 2_400_000;
            turns.open(&network, member, config).expect("it joins")
        };
        let mut members: Vec<_> = (1..count).map(open).collect();
        // Turns as long as leave each of those JOINs its own.
        let pass = |ms: u64| (0..ms / 10).for_each(|_| turns.turn_of(1, 10));
        let said = || -> Vec<usize> {
            let said = network.beacons.lock().unwrap();
            let of = |member| said.iter().filter(|from| **from == member).count();
            (1..=count).map(of).collect()
        };
        pass(OPENING_MS);
        let began = said();
        let within = |(nth, joins): (usize, &usize)| *joins < OPENING + usize::from(count) - nth;
        assert!(began.iter().enumerate().all(within), "{count}: {began:?}");
        members.push(open(count));
        pass(OPENING_MS);
        let came: Vec<usize> = said()
            .iter()
            .zip(&began)
            .map(|(now, then)| now - then)
            .collect();
        let (own, each) = came.split_last().expect("one that comes");
        let answers = usize::from(1 + JOINS_ANSWERED);
        assert_eq!(each, vec![answers; each.len()], "{count}");
        assert!(*own <= OPENING + 1, "{count}: {own}");
        pass(1_000);
        let rest: usize = said().iter().sum();
        assert_eq!(
            rest,
            began.iter().chain(&came).sum::<usize>(),
            "{count}: at rest"
        );
        for member in &members {
            SessionDrive::close(&**member);
        }
    }
}

/// A node, 2, comes back to a session, 1, the words of each pair of `dropped`, from whom to whom, unheard
/// for its first 200 ms.
#[cfg(all(
    feature = "connectivity",
    feature = "filter-listeners",
    feature = "push",
    feature = "query",
    feature = "queryable"
))]
fn comes_back_soon(dropped: &[&[(u8, u8)]]) {
    use wz_capi_port::{GetOf, SubscriberSink};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::query_options::QueryOptions;
    use wz_session_core::query_sink::{AnswerParts, QueryRef, ReplyOut};
    use wz_session_core::reply_sink::ReplyKind;
    use wz_session_core::sink::SampleRef;
    const JOIN_MS: u64 = 2_500;
    const LEASE_MS: u64 = 10_000;
    /// How long the words are dropped, and when the node is known and heard, from its return on.
    const LOST_MS: u64 = 200;
    const KNOWN_MS: u64 = 400;
    const VALUE: &str = "demo/value";
    const ASKED: &str = "demo/asked";
    /// How long the node is down before it starts again: within its lease, and so that the lease ends as
    /// its first words are dropped, or before. One that joins again in the session it had is none of
    /// them: its JOIN goes on from the numbers it said, so no member that holds it tells it from a beat.
    const COMES_MS: [u64; 3] = [50, LEASE_MS - 700, LEASE_MS + 500];
    let config = |member| {
        let mut config = member_config(member, GROUP).under(rejoined_after(100));
        config.groups[0].profile.join_interval_ms = JOIN_MS;
        config.groups[0].profile.lease_ms = LEASE_MS;
        config
    };
    let hears = |node: &EngineHold<WorldMember>, heard: &Arc<Mutex<Vec<u8>>>| {
        let into = Arc::clone(heard);
        let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
            into.lock().unwrap().push(sample.payload[0]);
        });
        let answer = |query: &QueryRef<'_>, out: &mut dyn ReplyOut| {
            let _ = out.send(AnswerParts::keyed(query.keyexpr, b"answer"));
        };
        let answer = super::answering(node, answer);
        for (key, ask) in [
            (VALUE, ListenerAsk::subscriber(Locality::Any, sink)),
            (
                ASKED,
                ListenerAsk::queryable(Locality::Remote, false, false, answer),
            ),
        ] {
            let declared = node.declare_entity_on_wire(key, WireKey::literal(), None, ask);
            declared.expect("a row is free");
        }
    };
    each_seed(|seed| {
        let mut wrong = Vec::new();
        let of_ports = |(down_ms, dropped)| [false, true].map(|again| (down_ms, dropped, again));
        for (down_ms, dropped, again) in (COMES_MS.iter())
            .flat_map(|down_ms| dropped.iter().map(move |dropped| (*down_ms, *dropped)))
            .flat_map(of_ports)
        {
            let _again = again.then(crate::engine::seams::ports_again);
            for past_beacon_ms in (0..JOIN_MS).step_by(500) {
                let case = format!(
                    "{down_ms}, {dropped:?}, again {again}, {past_beacon_ms}, seed {seed:#x}"
                );
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let session = turns.open(&network, 1, config(1)).expect("it joins");
                let mut node = turns.open(&network, 2, config(2)).expect("it joins");
                let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
                hears(&node, &heard);
                let matches = watch_matching(&session, VALUE);
                turns.for_ms(2 * JOIN_MS + past_beacon_ms);
                assert_eq!(*matches.lock().unwrap(), [true], "CONTROL: {case}");
                network.unheard.lock().unwrap().push((2, 1));
                SessionDrive::close(&*node);
                turns.for_ms(down_ms);
                *network.unheard.lock().unwrap() = dropped.to_vec();
                node = (turns.open_again(&network, 2, config(2))).expect("it starts again");
                heard.lock().unwrap().clear();
                hears(&node, &heard);
                let mut ask = QueryOptions::get();
                ask.allowed_destination = Locality::Remote;
                ask.timeout_ms = 300;
                let options = PublishOptions::put().with_locality(Locality::Remote);
                let mut gets = Vec::new();
                for ms in 0..KNOWN_MS + 500 {
                    if ms == LOST_MS {
                        let heard = heard.lock().unwrap().clone();
                        if dropped.contains(&(1, 2)) {
                            assert_eq!(heard, [0; 0], "CONTROL: dropped, {case}");
                        }
                        network.unheard.lock().unwrap().clear();
                    }
                    if ms % 100 == 50 {
                        let value = u8::try_from(ms / 100).expect("a few puts");
                        session
                            .publish_on_wire_all(VALUE, &WireKey::literal(), &[value], &options)
                            .expect("a put the group carries");
                    }
                    if ms == KNOWN_MS {
                        let matched = matches.lock().unwrap().last().copied();
                        if matched != Some(true) {
                            wrong.push(format!("unmatched: {case}"));
                        }
                    }
                    if ms >= KNOWN_MS && ms % 100 == 0 {
                        gets.push(get(&session, ASKED, GetOf::Query(ask.ask())));
                    }
                    turns.turn_of(3, 1);
                }
                let known = u8::try_from(KNOWN_MS / 100).expect("a few puts");
                let mut heard = heard.lock().unwrap().clone();
                heard.retain(|value| *value >= known);
                if heard != [4, 5, 6, 7, 8] {
                    wrong.push(format!("heard {heard:?}: {case}"));
                }
                turns.for_ms(400);
                for asked in gets {
                    let answers = asked.lock().unwrap().0.clone();
                    if !answers.contains(&(ReplyKind::Put, b"answer".to_vec())) {
                        wrong.push(format!("answered {answers:?}: {case}"));
                    }
                }
                if matches.lock().unwrap().last() != Some(&true) {
                    wrong.push(format!("unmatched later: {case}"));
                }
                SessionDrive::close(&*session);
                SessionDrive::close(&*node);
            }
        }
        assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
    });
}
