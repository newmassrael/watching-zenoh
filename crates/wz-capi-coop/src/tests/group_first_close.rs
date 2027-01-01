// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session begins in its group with one Close, ahead of its first JOIN in one datagram. A zenoh node
//! keeps a member by the address it is heard from and numbers it on from its last frame, whatever its
//! JOINs state, so a node that starts again at the address of its life before is heard once that member
//! ended.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use wz_capi_port::{ListenerAsk, LivelinessSink, SessionDrive, WireKey};
use wz_codecs::declare::DeclareVariantIn;
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::inbound::{parse_inbound_consuming, InboundFrame};
use wz_session_core::join_decode::read_join;
use wz_session_core::locality::Locality;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::policy::SendWithoutLink;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::wire_const::{T_MID_CLOSE, T_MID_JOIN};

use super::group_stack::{member_config, Fate, Network, Turns, WorldMember, GROUP};
use super::group_wire::{hand_in, walk_datagram};
use super::rejoined_after;
use super::sim::each_seed;
use crate::engine::seams::ports_again;
use crate::EngineHold;

const NODE: u8 = 1;
/// How many values a life sends.
const PUTS: usize = 5;
const REJOIN_MS: usize = 100;
/// The ring of the numbers of the group's frames (`seq_num_res` 2).
const RING: u64 = 0x0fff_ffff;

/// What a zenoh 1.10.2 node keeps of the one address the frames of these tests come from, by the rules
/// it reads each message of a datagram by (`io/zenoh-transport/src/multicast/rx.rs` @
/// `pub(super) fn read_messages(`): a JOIN makes its member or is checked against it, a Close ends it,
/// and a frame is taken by its number.
#[derive(Default)]
struct ZenohNode {
    /// Whether it reads nothing of a datagram behind a Close, as a wz node of the release before does,
    /// whose other rules here are the same.
    ends_at_close: bool,
    /// The last number of each of the member's channels, the reliable one first; `None` while the
    /// address is no member's.
    member: Option<[u64; 2]>,
    /// How many frames it took.
    heard: usize,
    /// How many it dropped for their numbers.
    dropped: usize,
    /// How many came while the address was no member's.
    unheard: usize,
    /// The ids of the tokens the member holds.
    tokens: BTreeSet<u64>,
    /// Whether each token a subscriber of the node is told of came alive.
    told: Vec<bool>,
}

impl ZenohNode {
    fn reads(&mut self, datagram: &[u8]) {
        if let Some((join, _)) = read_join(datagram) {
            let before = |next: u64| next.wrapping_sub(1) & RING;
            // A member it knows is not numbered anew.
            self.member.get_or_insert([
                before(join.body.next_sn_reliable),
                before(join.body.next_sn_best_effort),
            ]);
            return;
        }
        match parse_inbound_consuming(datagram) {
            Ok((InboundFrame::Close { .. }, _)) => {
                self.member = None;
                let held = core::mem::take(&mut self.tokens).len();
                self.told.resize(self.told.len() + held, false);
                if let Some(rest) = datagram.get(2..).filter(|rest| !rest.is_empty()) {
                    if !self.ends_at_close {
                        self.reads(rest);
                    }
                }
            }
            Ok((InboundFrame::Frame { reliable, sn, .. }, _)) => {
                let Some(last) = &mut self.member else {
                    self.unheard += 1;
                    return;
                };
                let last = &mut last[usize::from(!reliable)];
                let gap = sn.wrapping_sub(*last) & RING;
                if gap == 0 || gap > RING >> 1 {
                    self.dropped += 1;
                } else {
                    *last = sn;
                    self.heard += 1;
                    walk_datagram(datagram, |message| self.hears(message));
                }
            }
            _ => {}
        }
    }

    /// A token it holds is no news, by its id and by its key alike (`zenoh/src/api/session.rs` @
    /// `if let Entry::Vacant(e) = state.remote_tokens.entry(m.id) {`).
    fn hears(&mut self, message: Option<NetworkMessage>) {
        if let Some(NetworkMessage::Declare(declare)) = message {
            if let DeclareVariantIn::CodecZenohDeclToken(token) = &declare.body {
                if self.tokens.insert(token.id) {
                    self.told.push(true);
                }
            }
        }
    }
}

/// The kinds of the datagrams `NODE` sent from the `from`th on, each by the id of its first message.
fn kinds(network: &Network, from: usize) -> Vec<u8> {
    let sent = network.datagrams.lock().unwrap();
    let kind = |datagram: &Vec<u8>| datagram.first().map(|head| head & 0x1f);
    sent[from..]
        .iter()
        .filter_map(|sent| kind(&sent.1))
        .collect()
}

fn closes(kinds: &[u8]) -> usize {
    kinds.iter().filter(|kind| **kind == T_MID_CLOSE).count()
}

fn puts(session: &WorldMember) {
    let options = PublishOptions::put().with_locality(Locality::Remote);
    for _ in 0..PUTS {
        session
            .publish_on_wire_all("demo/group/begun", &WireKey::literal(), b"v", &options)
            .expect("the group takes it");
    }
}

/// A node that ends without a word and starts again at its address and under its zid is heard by a
/// zenoh node of its group from its first value on. The CONTROL is what that node does where the Close
/// of the new life is lost: it drops as many frames as the life before sent. Turned red by a first
/// JOIN with no Close ahead of it (`GroupTx::join_at_once`).
#[test]
fn a_node_that_starts_again_at_its_address_is_heard_by_zenoh_at_once() {
    each_seed(|seed| {
        let _again = ports_again();
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let sent = || network.datagrams.lock().unwrap().len();
        let first = turns.open(&network, NODE, member_config(NODE, GROUP));
        let first = first.expect("the node joins");
        turns.for_ms(300);
        puts(&first);
        turns.for_ms(300);
        let end = sent();
        SessionDrive::close(&*first);
        drop(first);
        // Its last word is heard by none.
        let start = sent();
        let again = turns.open_again(&network, NODE, member_config(NODE, GROUP));
        let again = again.expect("the node starts again");
        turns.for_ms(300);
        puts(&again);
        turns.for_ms(300);
        let ends = sent();

        let hears = |loses_close: bool| {
            let mut zenoh = ZenohNode::default();
            let mut before = None;
            let sent = network.datagrams.lock().unwrap();
            for (at, (_, datagram)) in sent[..ends].iter().enumerate() {
                let close = datagram[0] & 0x1f == T_MID_CLOSE;
                if (end..start).contains(&at) {
                    continue;
                }
                let datagram = &datagram[if loses_close && close { 2 } else { 0 }..];
                if at >= start && before.is_none() {
                    before = Some(core::mem::take(&mut zenoh.heard));
                }
                zenoh.reads(datagram);
            }
            (before, zenoh.heard, zenoh.dropped)
        };
        let (before, heard, dropped) = hears(false);
        assert!(
            before >= Some(PUTS),
            "CONTROL: the first life, seed {seed:#x}"
        );
        assert!(
            heard >= PUTS && dropped == 0,
            "{heard}, {dropped}, seed {seed:#x}"
        );
        assert!(hears(true).2 >= PUTS, "CONTROL: seed {seed:#x}");
        SessionDrive::close(&*again);
    });
}

/// The Close goes once in a session's life, ahead of all else it sends: a group joined again after its
/// link was lost goes on as the member it was, at the address it had or, its interface made again, at
/// another. Turned red by one ahead of each join's first JOIN (`RowCells::renew`).
#[test]
fn a_group_joined_again_is_told_no_close() {
    let ways: [fn(&Network, u8); 2] = [Network::cut, Network::moves];
    each_seed(|seed| {
        let _again = ports_again();
        for goes in ways {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let config = member_config(NODE, GROUP).under(rejoined_after(REJOIN_MS));
            let session = turns.open(&network, NODE, config).expect("the node joins");
            turns.for_ms(300);
            let begun = kinds(&network, 0);
            assert_eq!(begun[..2], [T_MID_CLOSE, T_MID_JOIN], "seed {seed:#x}");
            let beacons = network.beacons_of(NODE);
            goes(&network, NODE);
            turns.until("the group to be joined again", || {
                network.joins_of(NODE) == 2 && network.beacons_of(NODE) > beacons
            });
            turns.for_ms(300);
            assert_eq!(closes(&kinds(&network, 0)), 1, "seed {seed:#x}");
            SessionDrive::close(&*session);
        }
    });
}

/// A group whose socket has no room for the Close hears it ahead of any JOIN once there is, and one whose
/// socket has none for the JOIN alone behind it is not told the Close again. Turned red by a session that
/// began though its first datagram did not leave, or by a Close with each try of a JOIN
/// (`GroupTx::join_at_once`).
#[test]
fn the_first_join_waits_for_the_close_which_goes_once() {
    each_seed(|seed| {
        let _again = ports_again();
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        network.full.lock().unwrap().push(NODE);
        network.no_room.lock().unwrap().extend([NODE; 2]);
        let config = member_config(NODE, GROUP);
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_send_without_link(SendWithoutLink::Accept)
            .expect("the test build's domain holds every value");
        let session: EngineHold<WorldMember> = turns
            .open_holding_under(&network, NODE, config, policy, crate::OpenKeyIds::none())
            .expect("the node joins");
        turns.for_ms(300);
        assert_eq!(kinds(&network, 0), [] as [u8; 0], "CONTROL: seed {seed:#x}");
        network.full.lock().unwrap().clear();
        turns.until("the first JOIN", || {
            network.writable(NODE);
            network.beacons_of(NODE) > 0
        });
        assert_eq!(
            *network.no_room.lock().unwrap(),
            [],
            "CONTROL: refused twice"
        );
        let begun = kinds(&network, 0);
        assert_eq!(begun[..2], [T_MID_CLOSE, T_MID_JOIN], "seed {seed:#x}");
        assert_eq!(closes(&begun), 1, "seed {seed:#x}");
        SessionDrive::close(&*session);
    });
}

/// What the Close does to the wz members that hear it, whenever: the token of the new life is told once,
/// behind the end of one the life before said under the same key, and nothing is told of a Close that
/// came late. Turned red by a Close that ends what stands at the address without a look at whose life the
/// JOIN behind it begins (`multicast_rx::group_control`).
#[test]
fn the_first_close_leaves_no_token_of_a_living_node_told_gone() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Heard {
        InTurn,
        BehindJoin,
        BehindToken,
    }
    const WATCHER: u8 = 2;
    const KEY: &str = "demo/alive/begun";
    let says = |session: &WorldMember| {
        session
            .declare_entity_on_wire(KEY, WireKey::literal(), None, ListenerAsk::token(()))
            .expect("the engine has liveliness");
    };
    each_seed(|seed| {
        let _again = ports_again();
        let ways = [Heard::InTurn, Heard::BehindJoin, Heard::BehindToken];
        for (starts_again, close) in ways.into_iter().flat_map(|way| [(false, way), (true, way)]) {
            let case = format!("again {starts_again}, {close:?}, seed {seed:#x}");
            // The life that begins is known by the number its first JOIN heard says, behind a Close or not.
            let expected: &[bool] = match starts_again {
                true => &[true, false, true],
                false => &[true],
            };
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let watcher = turns.open(&network, WATCHER, member_config(WATCHER, GROUP));
            let watcher = watcher.expect("the watcher joins");
            let told: Arc<Mutex<Vec<bool>>> = Arc::default();
            let into = Arc::clone(&told);
            let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                let alive = sample.kind == LivelinessSampleKind::Put;
                into.lock().unwrap().push(alive);
            });
            let ask = ListenerAsk::liveliness_subscriber(false, sink);
            watcher
                .declare_entity_on_wire(KEY, WireKey::literal(), None, ask)
                .expect("the engine has liveliness");
            turns.for_ms(300);
            if starts_again {
                let first = turns.open(&network, NODE, member_config(NODE, GROUP));
                let first = first.expect("the node joins");
                says(&first);
                turns.for_ms(300);
                assert_eq!(*told.lock().unwrap(), [true], "CONTROL: {case}");
                network.unheard.lock().unwrap().push((NODE, WATCHER));
                SessionDrive::close(&*first);
                network.unheard.lock().unwrap().clear();
            }
            let first: Arc<Mutex<Option<Vec<u8>>>> = Arc::default();
            let keeps = Arc::clone(&first);
            *network.fate.lock().unwrap() = Some(Box::new(move |from, datagram| {
                let mut first = keeps.lock().unwrap();
                if from != NODE || datagram[0] & 0x1f != T_MID_CLOSE || first.is_some() {
                    return Fate::Carried;
                }
                *first = Some(datagram.to_vec());
                match close {
                    Heard::InTurn => Fate::Carried,
                    Heard::BehindJoin => Fate::Late,
                    Heard::BehindToken => Fate::Lost,
                }
            }));
            let node = turns.open_again(&network, NODE, member_config(NODE, GROUP));
            let node = node.expect("the node begins");
            says(&node);
            if close == Heard::BehindToken {
                turns.for_ms(300);
                assert_eq!(*told.lock().unwrap(), expected, "CONTROL: {case}");
                let first = first.lock().unwrap().clone().expect("it began with one");
                hand_in(&network, WATCHER, NODE, &first);
            }
            turns.for_ms(12_000);
            let heard = told.lock().unwrap().clone();
            assert_eq!(heard, expected, "{case}");
            SessionDrive::close(&*node);
            SessionDrive::close(&*watcher);
        }
    });
}

/// A session that began with a Close is heard, and its token held, soon after a node read that Close late,
/// by a zenoh node and by a wz node of the release before, which drops what is behind a Close in its
/// datagram: behind the JOIN 50, 100, 200, 400 or 800 ms after the one before it, and then one an interval.
/// Neither is told a token twice, however it read the Close, and a node that read it in its turn missed
/// nothing. Turned red by the JOIN alone behind the first left out, by beacons an interval apart from the
/// first (`GroupTx::beacon_near`), or by tokens said behind fewer JOINs (`GroupTx::say_tokens`), which a
/// build that answers no Interest says behind none.
#[cfg(feature = "interest-answer")]
#[test]
fn a_node_that_reads_the_first_close_late_hears_the_session_again_soon() {
    const EVERY_MS: u64 = 10;
    const LIFE_MS: u64 = 5_000;
    /// How long after the first JOIN the next are due, to the interval of 2,500 ms.
    const JOINS_MS: [u64; 7] = [0, 50, 150, 350, 750, 1_550, 4_050];
    each_seed(|seed| {
        let _again = ports_again();
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let config = || {
            let mut config = member_config(NODE, GROUP);
            config.groups[0].profile.join_interval_ms = 2_500;
            config
        };
        let sent = || network.datagrams.lock().unwrap().len();
        // How many datagrams were sent by each value of the life.
        let lives = |session: &WorldMember, ms: u64| -> Vec<usize> {
            session
                .declare_entity_on_wire(
                    "demo/alive/begun",
                    WireKey::literal(),
                    None,
                    ListenerAsk::token(()),
                )
                .expect("the engine has liveliness");
            let options = PublishOptions::put().with_locality(Locality::Remote);
            let value = |_| {
                turns.for_ms(EVERY_MS);
                session
                    .publish_on_wire_all("demo/group/begun", &WireKey::literal(), b"v", &options)
                    .expect("the group takes it");
                sent()
            };
            (0..ms / EVERY_MS).map(value).collect()
        };
        let first = turns.open(&network, NODE, config());
        let first = first.expect("the node joins");
        lives(&first, 500);
        let end = sent();
        SessionDrive::close(&*first);
        drop(first);
        let start = sent();
        let again = turns.open_again(&network, NODE, config());
        let again = again.expect("the node starts again");
        let by_value = lives(&again, LIFE_MS);
        let begun = kinds(&network, start);
        assert_eq!(begun[..2], [T_MID_CLOSE, T_MID_JOIN], "seed {seed:#x}");
        assert_eq!(closes(&begun), 1, "seed {seed:#x}");
        // Each JOIN alone by the value sent before it.
        let at_ms =
            |nth: usize| EVERY_MS * by_value.partition_point(|sent| *sent <= start + nth) as u64;
        let sent = network.datagrams.lock().unwrap()[start..].to_vec();
        let joined = sent.iter().enumerate();
        let joined = joined.filter(|(_, (_, datagram))| super::is_beacon(datagram));
        let joined: Vec<u64> = joined.map(|(nth, _)| at_ms(nth)).collect();
        let due = |(at, due): (&u64, &u64)| at.abs_diff(*due) <= 2 * EVERY_MS;
        assert!(
            joined.len() == JOINS_MS.len() && joined.iter().zip(&JOINS_MS).all(due),
            "{joined:?}, seed {seed:#x}"
        );

        let datagrams = network.datagrams.lock().unwrap().clone();
        let life = &datagrams[start..];
        for (ends_at_close, lived, late_ms) in
            [false, true].into_iter().flat_map(|release_before| {
                [false, true].into_iter().flat_map(move |lived| {
                    [None, Some(0), Some(20), Some(300)]
                        .map(|late_ms| (release_before, lived, late_ms))
                })
            })
        {
            let case = format!("{ends_at_close}, {lived}, {late_ms:?}, seed {seed:#x}");
            let mut node = ZenohNode {
                ends_at_close,
                ..ZenohNode::default()
            };
            for (_, datagram) in datagrams[..end].iter().filter(|_| lived) {
                node.reads(datagram);
            }
            assert_eq!(node.told, vec![true; lived.into()], "CONTROL: {case}");
            assert_eq!(node.unheard, 0, "CONTROL: {case}");
            let (close, rest) = life.split_first().expect("it began with one");
            // Right behind the JOIN alone, or behind all that was sent by then.
            let behind = late_ms.map_or(0, |ms: u64| match ms {
                0 => 1,
                ms => by_value[(ms / EVERY_MS) as usize - 1] - start - 1,
            });
            for (_, datagram) in &rest[..behind] {
                node.reads(datagram);
            }
            node.reads(&close.1);
            for (_, datagram) in &rest[behind..] {
                node.reads(datagram);
            }
            let met_first = matches!(late_ms, None | Some(0));
            let right: &[bool] = match (lived, met_first) {
                (false, true) => &[true],
                _ => &[true, false, true],
            };
            assert_eq!(node.told, right, "{case}");
            // What it said by the Close to a node that numbers the life before on, and from there to
            // the next JOIN, each with what the session said as it began.
            let late = late_ms.unwrap_or_default();
            let next = JOINS_MS.iter().find(|at| **at > late).expect("one comes");
            let deaf_ms = if ends_at_close { next - late } else { 0 };
            let stale_ms = if lived { late } else { 0 };
            let most = match late_ms {
                None => 0,
                Some(_) => 3 + ((deaf_ms + stale_ms) / EVERY_MS) as usize,
            };
            let missed = node.unheard + node.dropped;
            assert!(missed <= most, "{missed} of {most}, {case}");
        }
        SessionDrive::close(&*again);
    });
}
