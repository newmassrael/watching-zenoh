// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The members of a group that open together: each asks the group for what stands and answers the
//! others, and says a JOIN once for each node it meets, not once for each ask. And a member that
//! takes what a group sends by the rules of either upstream, which drops what a node sends before
//! it heard that node's JOIN, has each member's answer whole. Every member is stepped by the test's
//! turns (`group_stack::Turns`), so a build of one thread runs them too.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use wz_capi_port::{EntityRow, ListenerAsk, LivelinessSink, SessionDrive, WireKey};
use wz_codecs::declare::DeclareVariantIn;
use wz_session_core::declare::liveliness_sample::LivelinessSample;
use wz_session_core::frame_encode::encode_frame_with_interest;
use wz_session_core::inbound::{parse_inbound_consuming, InboundFrame};
use wz_session_core::interest_build::{build_interest_exact, InterestKinds};
use wz_session_core::join_decode::read_join;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::wire_id::{EntityId, RequestNames};

use super::group_stack::{member_config, Network, Turns, WorldMember, GROUP};
use super::group_wire::{beacon, hand_in, walk_datagram};
use super::sim::{each_seed, Sim};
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

/// How many times `member` asked the group for all its members declared.
fn asks_of(network: &Network, member: u8) -> usize {
    let mut asks = 0;
    for (from, datagram) in &*network.datagrams.lock().unwrap() {
        if *from != member {
            continue;
        }
        walk_datagram(datagram, |message| {
            if let Some(NetworkMessage::Interest(asked)) = message {
                asks += usize::from(asked.c() && asked.f());
            }
        });
    }
    asks
}

/// Members that open together, at once or some turns apart, each asking the group for what stands,
/// each say no more JOINs in the first second than there are members, and at rest the beats alone,
/// however many the members. A member asks again, once, at the next beat of one that opened after
/// it asked, which heard nothing of that ask; the last to open asks once. The CONTROL is every
/// member's token told to each member. Turned red by a JOIN ahead of every answer
/// (`DirectSink::answer_member`). Run under each seed of `SEEDS`.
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
            turns.for_ms(1_000);
            let opened = said();
            assert!(
                opened.iter().all(|joins| *joins <= usize::from(count)),
                "{count} members {apart_ms} ms apart, the first second: {opened:?}"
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
            let mut expected = vec![2; usize::from(count)];
            expected[usize::from(count) - 1] = 1;
            assert_eq!(asks, expected, "{count} members {apart_ms} ms apart");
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
        }
    }

    /// Take what the group sent since.
    fn reads(&mut self, network: &Network) {
        let datagrams = network.datagrams.lock().unwrap();
        for (from, datagram) in &datagrams[self.at..] {
            if let Some((join, _)) = read_join(datagram) {
                if self.reseeds || !self.known.contains_key(from) {
                    self.known.insert(*from, join.body.next_sn_reliable);
                }
                continue;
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
            walk_datagram(datagram, |message| {
                let Some(NetworkMessage::Declare(declare)) = message else {
                    return;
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
/// its first JOIN, is answered whole by each of eight members, each behind one JOIN; it asks again
/// and is answered with no JOIN more; and once it opened its transport anew at its address, having
/// forgotten every member, it is answered whole behind one JOIN of each. Turned red by an answer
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
            turns.for_ms(1_000);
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
                turns.for_ms(200);
                stock.reads(&network);
                let mut told = (stock.tokens.clone(), stock.ends.clone());
                told.0.retain(|(asked, _)| *asked == id);
                told.1.retain(|(asked, _)| *asked == id);
                told.0.sort_unstable();
                told.1.sort_unstable();
                let each: Vec<(u64, u8)> = (1..=COUNT).map(|member| (id, member)).collect();
                assert_eq!(told, (each.clone(), each), "ask {id}, reseeds {reseeds}");
                let said: Vec<usize> = joins()
                    .iter()
                    .zip(&before)
                    .map(|(now, then)| now - then)
                    .collect();
                assert_eq!(
                    said,
                    [usize::from(opens); COUNT as usize],
                    "ask {id}, reseeds {reseeds}"
                );
            }
            for session in &members {
                SessionDrive::close(&**session);
            }
        }
    });
}

/// A session that joins a group numbers what it declares from the place its zid gives it, and one of
/// a link alone from 1, as zenoh-pico numbers its own. Turned red by a group's session that counts
/// from 1, whose ids another member's meet, or by a link's that counts from its zid, whose ids take
/// more bytes on a wire where nothing meets them. Run under each seed of `SEEDS`.
#[test]
fn a_session_counts_its_entities_from_its_zid_where_it_joins_a_group_alone() {
    /// More ids than an open and the first Interests of a session take.
    const EARLY: EntityId = 16;
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        for session in open_members(&turns, &network, 2, 0, 50) {
            let from = RequestNames::entities_from(session.session_zid().as_slice());
            let (row, _) = watch(&session);
            let id = session.entity_id_of(row).expect("the row stands");
            assert!((from..from + EARLY).contains(&id), "{id} from {from}");
            SessionDrive::close(&*session);
        }

        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let session = sim.open_ip(sim.config());
        let token = session
            .declare_entity_on_wire(&key_of(1), WireKey::literal(), None, ListenerAsk::token(()))
            .expect("the engine has liveliness");
        let id = session.entity_id_of(token.id).expect("the row stands");
        assert!((1..EARLY).contains(&id), "{id}: a link's session");
    });
}

/// A member whose interface went and came back within its lease is heard from another address and
/// says none of its tokens again of itself: each stands, told neither gone nor alive, past the lease
/// of the address it left, whether or not its subscriber asked for history, and is told gone as the
/// member goes. It is so for each time. The CONTROL is the last. Turned red by a member met at
/// another address read as a second one, whose first is let go of with its tokens
/// (`MulticastDispatcher::meet_join_seated`), or by tokens in doubt that are not asked for
/// (`Return::answered`). Run under each seed of `SEEDS`.
#[test]
fn a_member_whose_address_went_and_came_keeps_its_tokens() {
    const JOIN_MS: u64 = 1_000;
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
                assert_eq!(
                    *heard.lock().unwrap(),
                    [""; 0],
                    "time {time}, history {history}"
                );
            }
            SessionDrive::close(&*members[1]);
            turns.for_ms(JOIN_MS);
            assert_eq!(*heard.lock().unwrap(), [key_of(2)], "CONTROL: told gone");
            SessionDrive::close(&*members[0]);
        }
    });
}
