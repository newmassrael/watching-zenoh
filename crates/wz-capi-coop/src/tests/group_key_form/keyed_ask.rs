// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session asks its group for, as a node reads it that hears the datagram of the ask and nothing
//! before: a node of zenoh-pico that opened its transport anew between two of the session's datagrams. It
//! takes an ask behind a JOIN that states the number of its frame, knows the key an ask names by a number
//! only where that was declared ahead of it, and answers with what it holds on that key. The node is
//! written by hand.

use super::*;
use std::collections::BTreeMap;
use wz_codecs::declare::DeclareVariantIn;
use wz_session_core::frame_encode as frames;
use wz_session_core::inbound::{parse_inbound_consuming, InboundFrame};
use wz_session_core::join_decode::read_join;
use wz_session_core::keyexpr_match::keyexpr_intersects;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::wireexpr_resolve::id_and_suffix;
use wz_session_core_test_support as fx;

const NODE: u8 = 9;

/// The lease of the sessions of [`member_config`], within which a member that answers nothing is asked again.
const LEASE_MS: u64 = 10_000;

/// The key an ask names.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Named {
    /// None: it is for every key.
    Every,
    /// By its text.
    Text(String),
    /// By a number declared for it ahead of the ask in the same datagram.
    Number(String),
    /// By a number the node cannot read.
    Unread,
}

/// An ask for what stands, as the node reads it.
#[derive(Clone, Debug)]
struct Asked {
    id: u64,
    subscribers: bool,
    queryables: bool,
    keyexprs: bool,
    named: Named,
    /// Whether a node that heard nothing before takes it.
    alone: bool,
}

impl Asked {
    /// Whether the node holds `key` to be asked for.
    fn is_for(&self, key: &str) -> bool {
        match &self.named {
            Named::Every => true,
            Named::Text(asked) | Named::Number(asked) => keyexpr_intersects(asked, key),
            Named::Unread => false,
        }
    }
}

/// The asks for what stands that member 1 of `world` made since the last look.
fn asked(world: &World) -> Vec<Asked> {
    let mut asks = Vec::new();
    let mut datagrams = world.network.datagrams.lock().unwrap();
    for (_, datagram) in datagrams.drain(..).filter(|(by, _)| *by == 1) {
        let alone = read_join(&datagram).is_some_and(|(join, len)| {
            let frame = parse_inbound_consuming(&datagram[len..]);
            matches!(frame, Ok((InboundFrame::Frame { sn, .. }, _)) if sn == join.body.next_sn_reliable)
        });
        let mut numbers = BTreeMap::new();
        walk_datagram(&datagram, |message| match message {
            Some(NetworkMessage::Declare(declare)) => match &declare.body {
                DeclareVariantIn::CodecZenohDeclKexpr(key) => {
                    let (_, text) = id_and_suffix(&key.keyexpr.body);
                    numbers.insert(key.id, text.unwrap_or_default().to_owned());
                }
                DeclareVariantIn::CodecZenohUndeclKexpr(key) => {
                    numbers.remove(&key.id);
                }
                _ => {}
            },
            Some(NetworkMessage::Interest(ask)) if ask.c() => {
                let body = wz_session_core::interest_build::interest_body(&ask.header_c_or_f);
                let body = body.expect("an ask says what it is for");
                let named = match body.keyexpr.as_option().map(|key| id_and_suffix(&key.body)) {
                    None => Named::Every,
                    Some((0, text)) => Named::Text(text.unwrap_or_default().to_owned()),
                    Some((number, _)) => (numbers.get(&u64::from(number)).cloned())
                        .map_or(Named::Unread, Named::Number),
                };
                asks.push(Asked {
                    id: ask.interest_id,
                    subscribers: body.su(),
                    queryables: body.qu(),
                    keyexprs: body.ke(),
                    named,
                    alone,
                });
            }
            _ => {}
        });
    }
    asks
}

/// A subscriber of the node's on `key`.
fn holds(key: &str) -> wz_session_core::transport_profile::owned::DeclareOwned {
    fx::declare(fx::decl_subscriber(1, 0, Some(key)))
}

/// The node, as it speaks.
struct Node<'w> {
    world: &'w World,
    /// The number of its next message.
    next: u64,
}

impl Node<'_> {
    fn joins(&self) {
        let beacon = beacon_past(NODE, None, [self.next, 0]);
        hand_in(&self.world.network, 1, NODE, &beacon);
        self.world.turns.for_ms(20);
    }

    fn says(&mut self, declare: wz_session_core::transport_profile::owned::DeclareOwned) {
        let frame = frames::encode_frame_with_declare(self.next, fx::stamped(declare), true);
        self.next += 1;
        hand_in(&self.world.network, 1, NODE, &frame);
        self.world.turns.for_ms(10);
    }
}

/// Each time a session asks its group for the subscribers and queryables that stand, for a member that
/// never answers and for one met anew too, a node that hears that datagram and nothing before it takes the
/// ask and knows its key, so it answers; and no ask is for them on every key, at which a node that holds a
/// list of keys declares what it holds to the whole group by numbers a zenoh-pico does not know. The keys
/// it numbers, by which it may name what it answers, are asked for ahead of them in the same datagram,
/// whether the session holds a list or not. Turned red by an ask for them on no key or by its text (`GroupFace::ask_returned`), by one
/// whose key was declared in a datagram before or with no ask for the keys (`KeyedAsk::write_wire`), or by one that leaves without the
/// JOIN ahead of it (`GroupTx::behind_a_join`), the first alone or any after it.
#[test]
fn a_node_that_opened_just_now_takes_every_ask_for_what_stands() {
    each_seed(|seed| {
        for (names, listed, tokens) in [
            (GroupKeyForm::Shared, true, true),
            (GroupKeyForm::Shared, true, false),
            (GroupKeyForm::Whole, true, true),
            (GroupKeyForm::Whole, false, false),
        ] {
            let case = format!("{names:?}, listed {listed}, tokens {tokens} (seed {seed:#x})");
            let world = World::new(seed);
            let ids = listed.then(|| KeyIds::new([(NUMBER, KEY)]).expect("a list"));
            let told = GroupDeclarations::Entities;
            let session = (world.try_open(1, names, ids, Vec::new(), told)).expect("it joins");
            if tokens {
                let _ = hear_tokens(&session, "lab/**");
            }
            let mut node = Node {
                world: &world,
                next: 0,
            };
            node.joins();
            // By a number of a list, as a node that holds one names its keys, behind what was lost.
            node.next += 1;
            node.says(fx::declare(fx::decl_subscriber(1, NUMBER, None)));
            let (mut asks, mut wrong, mut numbered) = (0, Vec::new(), 0);
            for _ in 0..3 * LEASE_MS / 1_000 {
                node.joins();
                world.turns.for_ms(1_000);
                let asked = asked(&world);
                for (nth, ask) in asked.iter().enumerate() {
                    if !ask.subscribers && !ask.queryables {
                        continue;
                    }
                    asks += 1;
                    let ahead = asked[..nth].iter().any(|ask| ask.keyexprs && ask.alone);
                    numbered += usize::from(ahead);
                    if !ask.alone || ask.named != Named::Number("**".to_owned()) {
                        wrong.push(ask.clone());
                    }
                }
            }
            assert!(asks >= 3, "CONTROL: asked {asks} times, {case}");
            assert!(
                wrong.is_empty(),
                "{} of {asks}, {case}: {wrong:#?}",
                wrong.len()
            );
            assert_eq!(numbered, asks, "{case}");
            close(&[&session]);
        }
    });
}

/// What a write filter of `session`'s on `key` says from its declaration on: whether a subscriber of the
/// group's matches.
fn counted(session: &Member, key: &str) -> Arc<Mutex<Vec<bool>>> {
    let filter = session
        .declare_write_filter(
            wz_capi_port::FilterPlane::Subscribers,
            key,
            &WireKey::literal(),
            None,
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    let matches: Arc<Mutex<Vec<bool>>> = Arc::default();
    let into = Arc::clone(&matches);
    let sink = wz_capi_port::MatchingSink::shared(move |matching: bool| {
        into.lock().unwrap().push(matching);
    });
    (session.declare_filter_matching_listener(filter, sink)).expect("a row is free");
    matches
}

/// What a member holds on a key with a chunk no wildcard stands for is told to go only by the member: an
/// answer to an ask on `**` leaves it out whether it stands or not. Where a write filter of the session
/// counts it the group is asked for it on the filter's key, so one taken back unheard is told gone, and one
/// that stands stays. The CONTROL is the same on a key `**` is for. Turned red by a row let go of by an ask
/// that was not for it (`RemoteDeclPeer::asked_lines`), or by no ask for the filter's key
/// (`next_verbatim_filter`).
#[test]
fn a_subscriber_on_a_verbatim_key_stands_until_its_node_says_so() {
    each_seed(|seed| {
        for key in ["lab/plain/one", "lab/@own/one"] {
            let case = format!("{key} (seed {seed:#x})");
            let world = World::new(seed);
            let told = GroupDeclarations::Entities;
            let session =
                (world.try_open(1, GroupKeyForm::Whole, None, Vec::new(), told)).expect("it joins");
            let matches = counted(&session, key);
            world.turns.for_ms(200);
            let _ = asked(&world);

            let mut node = Node {
                world: &world,
                next: 0,
            };
            node.joins();
            node.says(holds(key));
            for stands in [true, false] {
                // What it says next goes unheard: the end of its subscriber, where that no longer stands.
                node.next += 1;
                let mut answered = 0;
                for turn in 0..LEASE_MS / 100 {
                    if turn % 20 == 0 {
                        node.joins();
                    }
                    world.turns.for_ms(100);
                    for ask in asked(&world) {
                        if stands && ask.subscribers && ask.is_for(key) {
                            node.says(fx::answering(holds(key), ask.id));
                        }
                        node.says(fx::answering(fx::declare(fx::decl_final()), ask.id));
                        answered += usize::from(ask.subscribers);
                    }
                }
                assert!(answered != 0, "CONTROL: asked, {case}");
                let told = core::mem::take(&mut *matches.lock().unwrap());
                assert_eq!(told, [stands], "stands {stands}, {case}");
            }
            close(&[&session]);
        }
    });
}

/// What a member holds on such a key stays known to a session no write filter of which counts it, whose
/// asks are not for it: the answers that leave it out end nothing. The CONTROL is a subscriber on a key
/// `**` is for, which the answers leave out as its node took it back unheard. Turned red by a row let go of
/// by an ask that was not for it (`Groups::mark_asked`).
#[test]
fn a_subscriber_on_a_verbatim_key_no_ask_was_for_stays_known() {
    each_seed(|seed| {
        for (key, stays) in [("lab/plain/one", false), ("lab/@own/one", true)] {
            let case = format!("{key} (seed {seed:#x})");
            let world = World::new(seed);
            let told = GroupDeclarations::Entities;
            let session =
                (world.try_open(1, GroupKeyForm::Whole, None, Vec::new(), told)).expect("it joins");
            let mut node = Node {
                world: &world,
                next: 0,
            };
            node.joins();
            node.says(holds(key));
            let _ = asked(&world);
            // What it says next goes unheard.
            node.next += 1;
            let mut answered = 0;
            for turn in 0..LEASE_MS / 100 {
                if turn % 20 == 0 {
                    node.joins();
                }
                world.turns.for_ms(100);
                for ask in asked(&world) {
                    // One for its keys alone ends nothing of what it subscribes to.
                    assert!(
                        !(stays && ask.subscribers && ask.is_for(key)),
                        "{ask:?}, {case}"
                    );
                    node.says(fx::answering(fx::declare(fx::decl_final()), ask.id));
                    answered += usize::from(ask.subscribers);
                }
            }
            assert!(answered != 0, "CONTROL: asked, {case}");
            // Ahead of any answer to what the filter asks.
            let matches = counted(&session, key);
            let expected: &[bool] = if stays { &[true] } else { &[] };
            assert_eq!(*matches.lock().unwrap(), expected, "{case}");
            close(&[&session]);
        }
    });
}

/// A node that asks for the subscribers that stand as it joins is told each: those its ask is for in the
/// answer, and where the session holds one on a verbatim key, which the answer leaves out, all of them
/// unasked too. The CONTROL is a session that holds none, which says nothing unasked. Turned red by a node
/// held to have asked for all whatever the session holds, or for nothing (`replay::tells_a_verbatim`).
///
/// A build without `interest-answer` tells a member met nothing unasked, as zenoh-pico pushes none to a
/// peer of a group: the ask is answered, and no more is said.
#[test]
fn a_node_that_asks_as_it_joins_is_told_the_verbatim_keys_too() {
    use wz_session_core::interest_build::{build_interest_exact, InterestKinds};
    each_seed(|seed| {
        for verbatim in [false, true] {
            let case = format!("verbatim {verbatim} (seed {seed:#x})");
            let world = World::new(seed);
            let told = GroupDeclarations::Entities;
            let session =
                (world.try_open(1, GroupKeyForm::Whole, None, Vec::new(), told)).expect("it joins");
            let _plain = hear(&session, "lab/plain/one");
            let _own = verbatim.then(|| hear(&session, "lab/@own/one"));
            world.turns.for_ms(3_000);
            world.forget();
            // The ask is behind the JOIN at once, as one told apart from it is told what stands unasked.
            hand_in(&world.network, 1, NODE, &beacon_past(NODE, None, [0; 2]));
            let node = Node {
                world: &world,
                next: 1,
            };
            let id = wz_session_core::multicast_dispatch::group_ask_id(&params(NODE).zid, 7);
            let kinds = InterestKinds::SUBSCRIBERS | InterestKinds::QUERYABLES;
            let ask = build_interest_exact(id.into(), kinds, true, false, Some((0, Some("**"))));
            let frame = frames::encode_frame_with_interest(0, ask.expect("an ask"), true);
            hand_in(&world.network, 1, NODE, &frame);
            let (mut answered, mut unasked) = (Vec::new(), Vec::new());
            for _ in 0..30 {
                world.turns.for_ms(100);
                node.joins();
            }
            for (_, datagram) in world.network.datagrams.lock().unwrap().iter() {
                walk_datagram(datagram, |message| {
                    let Some(NetworkMessage::Declare(declare)) = message else {
                        return;
                    };
                    if let DeclareVariantIn::CodecZenohDeclSubscriber(said) = &declare.body {
                        let (_, text) = id_and_suffix(&said.keyexpr.body);
                        let to = match declare.interest_id.as_option() {
                            None => &mut unasked,
                            Some(asked) if *asked == u64::from(id) => &mut answered,
                            // The session answers its own asks too.
                            Some(_) => return,
                        };
                        to.push(text.unwrap_or_default().to_owned());
                    }
                });
            }
            assert_eq!(answered, ["lab/plain/one"], "{case}");
            unasked.sort_unstable();
            unasked.dedup();
            let own = unasked.iter().any(|key| key == "lab/@own/one");
            let told_unasked = cfg!(feature = "interest-answer") && verbatim;
            assert_eq!(
                (own, unasked.is_empty()),
                (told_unasked, !told_unasked),
                "{unasked:?}, {case}"
            );
            close(&[&session]);
        }
    });
}
