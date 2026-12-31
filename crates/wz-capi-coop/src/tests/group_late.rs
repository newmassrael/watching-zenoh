// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A member that joins a group after a session declared what it holds, and asks for less than that:
//! what the session tells it unasked, once, behind the JOIN it hears the session by. The member is
//! played on the wire, and hears as zenoh-pico does: nothing of a node whose JOIN it has not heard
//! (`vendor/zenoh-pico/src/transport/multicast/rx.c` @
//! `_Z_INFO("Dropping _Z_FRAME from unknown peer");`), and nothing for a filter of its own from a
//! declaration that answers another's Interest (`vendor/zenoh-pico/src/session/interest.c` @
//! `__unsafe_z_get_interest_by_key_and_flags(zn, flags, &key, decl->_interest_id);`).

use std::sync::Arc;

use wz_capi_port::{ListenerAsk, SessionDrive, SubscriberSink, WireKey};
use wz_codecs::declare::DeclareVariantIn;
use wz_session_core::frame_encode::{encode_frame_with_declare, encode_frame_with_interest};
use wz_session_core::interest_build::{build_interest_propagated_as, InterestKinds};
use wz_session_core::locality::Locality;
use wz_session_core::network_message::NetworkMessage;
#[cfg(any(feature = "listen", feature = "threads"))]
use wz_session_core::policy::{DeclarationSyncFinalInBurst, DeclarationSyncPacing};
use wz_session_core::sink::SampleRef;
use wz_session_core::wireexpr_resolve::id_and_suffix;
use wz_session_core_test_support as fx;

#[cfg(any(feature = "listen", feature = "threads"))]
use super::declaration_pace::{snapshots, INTERVAL_MS};
use super::group_stack::{member_config, Network, Turns, WorldMember, GROUP, TURN_MS};
use super::group_wire::{beacon, beacon_at, hand_in, hand_in_from, walk_datagram};
use super::sim::each_seed;
use crate::EngineHold;

const SUBSCRIBED: &str = "late/subscribed/**";
const ANSWERED: &str = "late/answered/**";
/// The keys of the member's own subscriber and queryable.
const ITS_SUBSCRIBED: &str = "late/its/subscribed";
const ITS_ANSWERED: &str = "late/its/answered";

/// The member that joins late, and two more.
const LATE: u8 = 11;
const OTHERS: [u8; 2] = [12, 13];
/// Past every JOIN and walk a member met calls for.
const SETTLED_MS: u64 = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Of {
    Subscriber,
    Queryable,
    Token,
}

/// What stands of the session, as each member is to know it.
const STANDS: [Of; 2] = [Of::Subscriber, Of::Queryable];

/// What a member that heard none of the session's JOINs before datagram `since` heard of its
/// declarations from there: those that answer no Interest, and those that answer one.
#[derive(Debug, Default, PartialEq, Eq)]
struct Heard {
    unasked: Vec<Of>,
    answers: Vec<Of>,
}

fn heard(network: &Network, since: usize) -> Heard {
    let mut heard = Heard::default();
    let mut joined = false;
    for (_, datagram) in network.datagrams.lock().unwrap()[since..]
        .iter()
        .filter(|(from, _)| *from == 1)
    {
        walk_datagram(datagram, |message| {
            let declare = match message {
                None => {
                    joined = true;
                    return;
                }
                Some(NetworkMessage::Declare(declare)) if joined => declare,
                Some(_) => return,
            };
            let (of, key, whole) = match &declare.body {
                DeclareVariantIn::CodecZenohDeclSubscriber(d) => {
                    (Of::Subscriber, id_and_suffix(&d.keyexpr.body), SUBSCRIBED)
                }
                DeclareVariantIn::CodecZenohDeclQueryable(d) => {
                    (Of::Queryable, id_and_suffix(&d.keyexpr.body), ANSWERED)
                }
                DeclareVariantIn::CodecZenohDeclToken(d) => {
                    (Of::Token, id_and_suffix(&d.keyexpr.body), "")
                }
                _ => return,
            };
            if of != Of::Token {
                assert_eq!(key, (0, Some(whole)), "each on its own key");
            }
            if declare.interest_id.as_option().is_some() {
                heard.answers.push(of);
            } else {
                heard.unasked.push(of);
            }
        });
    }
    heard
}

type Session = EngineHold<WorldMember>;

fn subscribe(session: &Session, key: &str) {
    let sink = SubscriberSink::shared(|_: &SampleRef<'_>| {});
    session
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(Locality::Any, sink),
        )
        .expect("a session with ids left declares");
}

fn serve(session: &Session, key: &str) {
    let ask = ListenerAsk::queryable(
        Locality::Any,
        false,
        false,
        crate::tests::answering(session, |_query, _out| {}),
    );
    session
        .declare_entity_on_wire(key, WireKey::literal(), None, ask)
        .expect("a session with ids left declares");
}

/// A session alone in its group, and the world it is stepped in.
struct Scene {
    turns: Turns,
    network: Arc<Network>,
    session: Session,
}

impl Scene {
    fn new(seed: u64) -> Self {
        let turns = Turns::new(seed);
        let network = Arc::new(Network::default());
        let session = turns
            .open(&network, 1, member_config(1, GROUP))
            .expect("the session joins");
        Self {
            turns,
            network,
            session,
        }
    }

    /// A session that declared what [`STANDS`] says long before anyone else is there.
    fn standing(seed: u64) -> Self {
        let scene = Self::new(seed);
        scene.declares();
        scene
    }

    fn declares(&self) {
        subscribe(&self.session, SUBSCRIBED);
        serve(&self.session, ANSWERED);
        self.turns.for_ms(SETTLED_MS);
    }

    /// How many datagrams the group carried by now.
    fn now(&self) -> usize {
        self.network.datagrams.lock().unwrap().len()
    }

    fn joins(&self, member: u8) {
        hand_in(&self.network, 1, member, &beacon(member));
    }

    /// The Interest of `member` in what stands, numbered `sn`, of `kinds` on `key` or on any.
    fn asks(&self, member: u8, sn: u64, kinds: InterestKinds, key: Option<&str>) {
        let interest = build_interest_propagated_as(
            sn + 1,
            kinds,
            false,
            true,
            false,
            key.map(|k| (0, Some(k))),
        )
        .expect("an Interest the codec holds");
        hand_in(
            &self.network,
            1,
            member,
            &encode_frame_with_interest(sn, interest, true),
        );
    }

    fn heard_once_settled(&self, since: usize) -> Heard {
        self.turns.for_ms(SETTLED_MS);
        heard(&self.network, since)
    }
}

/// What a late member asks for, on which key, what it is told unasked then and what its answer tells.
type Ask = (
    InterestKinds,
    Option<&'static str>,
    &'static [Of],
    &'static [Of],
);

fn entities() -> InterestKinds {
    InterestKinds::SUBSCRIBERS | InterestKinds::QUERYABLES
}

/// Whether a listener of a write filter of the session on `key` was told last that someone reads, or
/// answers, there.
#[cfg(feature = "filter-listeners")]
fn matching(
    session: &Session,
    plane: wz_capi_port::FilterPlane,
    key: &str,
) -> Arc<std::sync::Mutex<Option<bool>>> {
    let filter = session
        .declare_write_filter(
            plane,
            key,
            &WireKey::literal(),
            None,
            Locality::Remote,
            None,
        )
        .expect("a session with ids left declares")
        .id;
    let told = Arc::<std::sync::Mutex<Option<bool>>>::default();
    let into = Arc::clone(&told);
    let sink = wz_capi_port::MatchingSink::shared(move |matching: bool| {
        *into.lock().unwrap() = Some(matching);
    });
    session
        .declare_filter_matching_listener(filter, sink)
        .expect("a row is free");
    told
}

/// A session and a member that asks the group for its key expressions alone each know the other's
/// subscriber and queryable, whichever joined first, and the member is told each of the session's
/// once. The CONTROL is the member that was there first, which hears each as it is declared. Turned
/// red by a member met told nothing (`GroupNotes::owe_newcomer`), or told at each JOIN of it. Run
/// under each seed of `SEEDS`.
#[test]
fn a_session_and_a_member_know_what_each_declared_whichever_joined_first() {
    each_seed(|seed| {
        for member_first in [true, false] {
            let scene = Scene::new(seed);
            #[cfg(feature = "filter-listeners")]
            let matches = {
                use wz_capi_port::FilterPlane;
                let complete_required = false;
                [
                    (FilterPlane::Subscribers, ITS_SUBSCRIBED),
                    (FilterPlane::Queryables { complete_required }, ITS_ANSWERED),
                ]
                .map(|(plane, key)| matching(&scene.session, plane, key))
            };
            let member_joins = || {
                let since = scene.now();
                scene.joins(LATE);
                scene.asks(LATE, 0, InterestKinds::KEYEXPRS, None);
                let subscriber = fx::decl_subscriber(1, 0, Some(ITS_SUBSCRIBED));
                let queryable = fx::decl_queryable(2, 0, Some(ITS_ANSWERED));
                let declared = [
                    fx::declare_envelope_decl_subscriber(subscriber),
                    fx::declare_envelope_decl_queryable(queryable),
                ];
                for (sn, declare) in (1..).zip(declared) {
                    let frame = encode_frame_with_declare(sn, fx::stamped(declare), true);
                    hand_in(&scene.network, 1, LATE, &frame);
                }
                scene.turns.for_ms(SETTLED_MS);
                since
            };
            let since = if member_first {
                let since = member_joins();
                scene.declares();
                since
            } else {
                scene.declares();
                member_joins()
            };
            // It goes on as a member that stands.
            for _ in 0..3 {
                hand_in(&scene.network, 1, LATE, &beacon_at(LATE, 3));
                scene.turns.for_ms(SETTLED_MS);
            }
            let once = Heard {
                unasked: STANDS.to_vec(),
                answers: Vec::new(),
            };
            assert_eq!(
                heard(&scene.network, since),
                once,
                "the member first: {member_first}"
            );
            #[cfg(feature = "filter-listeners")]
            for told in matches {
                assert_eq!(
                    *told.lock().unwrap(),
                    Some(true),
                    "the member first: {member_first}"
                );
            }
            SessionDrive::close(&*scene.session);
        }
    });
}

/// What a member that joins late asks for itself is not said to it a second time: each kind it asks
/// for on every key is answered and told no more, whichever it is, and what it asks for on one key, or
/// asks for nothing of, is told. An ask made long after its JOIN, once it was told, is answered as any
/// is. Turned red by an ask read as no word of the kinds (`GroupNotes::note_asked`), or by one of a
/// single key read as one of all of them. Run under each seed of `SEEDS`.
#[test]
fn a_late_member_is_told_the_kinds_it_did_not_ask_for() {
    use Of::{Queryable, Subscriber};
    let entities = entities();
    let asks: [Ask; 6] = [
        (InterestKinds::KEYEXPRS, None, &STANDS, &[]),
        (
            InterestKinds::SUBSCRIBERS,
            None,
            &[Queryable],
            &[Subscriber],
        ),
        (InterestKinds::QUERYABLES, None, &[Subscriber], &[Queryable]),
        (entities, None, &[], &STANDS),
        (entities, Some(SUBSCRIBED), &STANDS, &[Subscriber]),
        (InterestKinds::TOKENS, None, &STANDS, &[]),
    ];
    each_seed(|seed| {
        for (nth, (kinds, key, unasked, answers)) in asks.into_iter().enumerate() {
            // The ask comes with the JOIN, once the session read it, and once the member was told.
            for after_ms in [0, TURN_MS, SETTLED_MS] {
                let scene = Scene::standing(seed);
                let since = scene.now();
                scene.joins(LATE);
                scene.turns.for_ms(after_ms);
                scene.asks(LATE, 0, kinds, key);
                let unasked = if after_ms == SETTLED_MS {
                    &STANDS
                } else {
                    unasked
                };
                let wanted = Heard {
                    unasked: unasked.to_vec(),
                    answers: answers.to_vec(),
                };
                assert_eq!(
                    scene.heard_once_settled(since),
                    wanted,
                    "ask {nth}, {after_ms} ms after the JOIN"
                );
                SessionDrive::close(&*scene.session);
            }
        }
    });
}

/// Members that join together are told by one walk, of the kinds some one of them did not ask for: an
/// answer to one of them is none for a filter of another. The CONTROL is three that join one after
/// another, each told, and three that each ask, none of whom is told but in answer. Turned red by a walk a member,
/// or by one member's ask read as every member's. Run under each seed of `SEEDS`.
#[test]
fn members_that_join_together_are_told_by_one_walk() {
    let entities = entities();
    each_seed(|seed| {
        // Which of the three asks, and how many times each of what stands is told unasked, where they
        // join together and where they join apart.
        for (asking, together, apart) in [(0, 1, 3), (1, 1, 2), (2, 1, 1), (3, 0, 0)] {
            for (apart_ms, times) in [(0, together), (SETTLED_MS, apart)] {
                let scene = Scene::standing(seed);
                let since = scene.now();
                for (nth, member) in [LATE, OTHERS[0], OTHERS[1]].into_iter().enumerate() {
                    scene.joins(member);
                    if nth < asking {
                        scene.asks(member, 0, entities, None);
                    }
                    scene.turns.for_ms(apart_ms);
                }
                let heard = scene.heard_once_settled(since);
                assert_eq!(
                    heard.unasked,
                    STANDS.repeat(times),
                    "{asking} ask, {apart_ms} ms apart"
                );
                // Those that wait for one JOIN are told what stands once, as each hears it.
                let once = apart_ms == 0 && asking != 0;
                let answers = if once { 1..=asking } else { asking..=asking };
                assert!(
                    answers
                        .into_iter()
                        .any(|times| heard.answers == STANDS.repeat(times)),
                    "{asking} ask, {apart_ms} ms apart: {:?}",
                    heard.answers
                );
                SessionDrive::close(&*scene.session);
            }
        }
    });
}

/// A member that begins a new life is told what stands again, once: where it numbers anew at its
/// address, and where it comes at another. The CONTROL is one that goes on, told nothing at the JOINs
/// it sends then. Turned red by a life met at a known address told nothing
/// (`MulticastPeerBeganAnew`), or by each JOIN taken for a new life. Run under each seed of `SEEDS`.
#[test]
fn a_member_that_begins_anew_is_told_what_stands_again() {
    const ELSEWHERE: &str = "udp/198.51.100.7:40002";
    each_seed(|seed| {
        for anew_at in [None, Some(ELSEWHERE)] {
            let scene = Scene::standing(seed);
            let since = scene.now();
            scene.joins(LATE);
            scene.asks(LATE, 0, InterestKinds::KEYEXPRS, None);
            scene.asks(LATE, 1, InterestKinds::KEYEXPRS, None);
            let heard = scene.heard_once_settled(since);
            assert_eq!(heard.unasked, STANDS, "CONTROL: its first life");
            let since = scene.now();
            for _ in 0..5 {
                hand_in(&scene.network, 1, LATE, &beacon_at(LATE, 2));
                scene.turns.for_ms(SETTLED_MS);
            }
            assert_eq!(heard_at(&scene, since), [], "CONTROL: it goes on");
            let since = scene.now();
            match anew_at {
                None => scene.joins(LATE),
                Some(at) => hand_in_from(&scene.network, 1, at, &beacon(LATE)),
            }
            scene.turns.for_ms(2 * SETTLED_MS);
            assert_eq!(heard_at(&scene, since), STANDS, "at {anew_at:?}");
            SessionDrive::close(&*scene.session);
        }
    });
}

fn heard_at(scene: &Scene, since: usize) -> Vec<Of> {
    heard(&scene.network, since).unasked
}

/// A session that joins where members stand already is not taken for one they missed: they answer its
/// JOIN, which they heard ahead of all it said. The CONTROL is a member that joins then, which is told.
/// Turned red by every member met being told (`GroupNotes::owe_newcomer` with no JOIN owed). Run
/// under each seed of `SEEDS`.
#[test]
fn members_that_stood_before_the_session_are_told_nothing_twice() {
    each_seed(|seed| {
        let scene = Scene::new(seed);
        let since = scene.now();
        // Each says by its next number that it sent before, as one that stood did.
        for member in OTHERS {
            hand_in(&scene.network, 1, member, &beacon_at(member, 4));
        }
        scene.turns.for_ms(TURN_MS);
        scene.declares();
        let mut told = Vec::new();
        for (_, datagram) in &scene.network.datagrams.lock().unwrap()[since..] {
            walk_datagram(datagram, |message| {
                let Some(NetworkMessage::Declare(declare)) = message else {
                    return;
                };
                // Its own answer to its own ask of the group is one member's answer more.
                let unasked = declare.interest_id.as_option().is_none();
                if unasked
                    && matches!(
                        declare.body,
                        DeclareVariantIn::CodecZenohDeclSubscriber(_)
                            | DeclareVariantIn::CodecZenohDeclQueryable(_)
                            | DeclareVariantIn::CodecZenohDeclToken(_)
                    )
                {
                    told.push(());
                }
            });
        }
        assert_eq!(told.len(), STANDS.len(), "each said as it was made");
        let since = scene.now();
        scene.joins(LATE);
        let heard = scene.heard_once_settled(since);
        assert_eq!(heard.unasked, STANDS, "CONTROL: one that joins now");
        SessionDrive::close(&*scene.session);
    });
}

/// A session that tells its declarations in turns tells a late member so: a burst of them, no nearer
/// to the next than the interval, each once. A member that joins between two turns is told by a walk
/// of its own behind the one under way. The CONTROL is the session that states no pace, whose walk is
/// one. Turned red by a walk that takes no turns, or that begins again at each member. Run under each
/// seed of `SEEDS`.
#[cfg(any(feature = "listen", feature = "threads"))]
#[test]
fn a_late_member_is_told_in_the_turns_the_session_states() {
    const SUBSCRIBERS: usize = 12;
    each_seed(|seed| {
        for paced in [false, true] {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let pace = if paced {
                DeclarationSyncPacing::On
            } else {
                DeclarationSyncPacing::Off
            };
            let (policy, limits) = snapshots(pace, DeclarationSyncFinalInBurst::Off);
            let config = member_config(1, GROUP).under(limits);
            let session = turns
                .open_under(&network, 1, config, policy)
                .expect("the session joins");
            for _ in 0..SUBSCRIBERS {
                subscribe(&session, SUBSCRIBED);
            }
            turns.for_ms(SETTLED_MS);
            let since = network.datagrams.lock().unwrap().len();
            hand_in(&network, 1, LATE, &beacon(LATE));
            let count = || heard(&network, since).unasked.len();
            let mut before = 0;
            // The turns it took from the first told to the last, in ms.
            let mut from_ms = None;
            let mut to_ms = 0;
            let mut joined = false;
            for ms in (0..3_000).step_by(TURN_MS as usize) {
                turns.turn();
                let told = count();
                if told != before {
                    if paced {
                        assert_eq!(told, before + 1, "seed {seed:#x}: a burst of one");
                    }
                    from_ms.get_or_insert(ms);
                    to_ms = ms;
                    before = told;
                }
                if told > SUBSCRIBERS / 2 && !joined {
                    joined = true;
                    hand_in(&network, 1, OTHERS[0], &beacon(OTHERS[0]));
                }
            }
            assert_eq!(
                before,
                2 * SUBSCRIBERS,
                "each member's walk, paced: {paced}"
            );
            let took_ms = to_ms - from_ms.expect("it was told");
            if paced {
                let least = (SUBSCRIBERS as u64 - 1) * INTERVAL_MS * 2;
                assert!(took_ms >= least, "seed {seed:#x}: {took_ms} ms");
            }
            SessionDrive::close(&*session);
        }
    });
}

/// What a read owes the group while a put of another thread holds the group's send place, for as long
/// as its chain takes: the read goes on, and what it owes is said by the next holder, ahead of what
/// that one came for.
#[cfg(all(wz_read_leaves, feature = "std"))]
mod behind_a_put {
    use std::sync::atomic::Ordering;
    use std::sync::Mutex;

    use wz_host_test_support::stall::until;
    use wz_session_core::frame_encode::encode_frame_with_push;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::push_build::build_push_literal;
    use wz_session_core::wire_const::T_MID_CLOSE;

    use super::*;

    const HELD: &str = "late/held";
    /// Past the lease a member states.
    const LEASE_PAST_MS: u64 = 11_000;

    /// What the session said, message by message.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Said {
        Join,
        /// A declaration, and whether it answers an Interest.
        Declared(Of, bool),
        End,
        Ask,
        Put,
        Close,
    }

    fn said(network: &Network, since: usize) -> Vec<Said> {
        let mut said = Vec::new();
        for (_, datagram) in network.datagrams.lock().unwrap()[since..]
            .iter()
            .filter(|(from, _)| *from == 1)
        {
            if datagram
                .first()
                .is_some_and(|head| head & 0x1f == T_MID_CLOSE)
            {
                said.push(Said::Close);
            }
            walk_datagram(datagram, |message| {
                let Some(message) = message else {
                    said.push(Said::Join);
                    return;
                };
                said.push(match message {
                    NetworkMessage::Declare(declare) => {
                        let answers = declare.interest_id.as_option().is_some();
                        match &declare.body {
                            DeclareVariantIn::CodecZenohDeclSubscriber(_) => {
                                Said::Declared(Of::Subscriber, answers)
                            }
                            DeclareVariantIn::CodecZenohDeclQueryable(_) => {
                                Said::Declared(Of::Queryable, answers)
                            }
                            DeclareVariantIn::CodecZenohDeclToken(_) => {
                                Said::Declared(Of::Token, answers)
                            }
                            DeclareVariantIn::CodecZenohDeclFinal(_) => Said::End,
                            _ => return,
                        }
                    }
                    NetworkMessage::Interest(_) => Said::Ask,
                    NetworkMessage::Push(_) => Said::Put,
                    _ => return,
                });
            });
        }
        said
    }

    impl Scene {
        /// Turn the session twice, another send holding the group's place meanwhile where `held`. A
        /// turn that waited for the place would wait for this thread: the bar tells it so.
        fn turned(&self, held: bool) {
            let turns = || {
                let _bar = held.then(wz_runtime_coop::sync::NoFaceWait::enter);
                self.turns.turn();
                self.turns.turn();
            };
            if held {
                (self.session.holding_the_group_place(turns)).expect("the group has its place");
            } else {
                turns();
            }
        }

        fn puts(&self) {
            self.session
                .publish_on_wire_all(
                    HELD,
                    &WireKey::literal(),
                    b"v",
                    &PublishOptions::put().with_locality(Locality::Remote),
                )
                .expect("a put the group carries");
        }

        fn declares_a_token(&self) {
            self.session
                .declare_entity_on_wire(
                    "late/token",
                    WireKey::literal(),
                    None,
                    ListenerAsk::token(()),
                )
                .expect("a session with ids left declares");
            self.turns.for_ms(SETTLED_MS);
        }
    }

    /// A read that meets a member and is asked by it while a put holds the group's place hands on what
    /// the members send meanwhile, and says nothing before the place is let go of. Turned red by a read
    /// that waits for the place, wherever it does (`PlaceTake::Read`, `Session::step_group`).
    #[test]
    fn a_member_met_while_a_put_holds_the_groups_place_stops_no_read() {
        each_seed(|seed| {
            let scene = Scene::standing(seed);
            let heard = Arc::new(Mutex::new(Vec::new()));
            let into = Arc::clone(&heard);
            let sink = SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                into.lock().unwrap().push(sample.payload.to_vec());
            });
            scene
                .session
                .declare_entity_on_wire(
                    HELD,
                    WireKey::literal(),
                    None,
                    ListenerAsk::subscriber(Locality::Any, sink),
                )
                .expect("a session with ids left declares");
            scene.turns.for_ms(SETTLED_MS);
            let values = [b"1", b"2", b"3"].map(|value| value.to_vec());
            let since = scene.now();
            scene.joins(LATE);
            scene.asks(LATE, 0, entities(), None);
            for (sn, value) in (1..).zip(&values) {
                let push = build_push_literal(HELD, value).expect("a put");
                let frame = encode_frame_with_push(sn, push, true);
                hand_in(&scene.network, 1, LATE, &frame);
            }
            let held = (scene.session).holding_the_group_place(|| {
                let _bar = wz_runtime_coop::sync::NoFaceWait::enter();
                scene.turns.for_ms(5 * TURN_MS);
                (heard.lock().unwrap().clone(), scene.now())
            });
            assert_eq!(held, Some((values.to_vec(), since)), "seed {seed:#x}");
            SessionDrive::close(&*scene.session);
        });
    }

    /// What the group hears, and in which order, is the same whether a put held the group's place as a
    /// member was met or none did: the JOIN that answers the member, the answer to its ask and the token,
    /// all ahead of the program's next value, which is put as the place is let go of. This session's own
    /// ask of a member that was lost and met again, something of it unheard, has a time of its own behind
    /// that JOIN, and is made either way. Turned red by a send that passes over what the read left
    /// (`Session::pay_what_the_read_left`).
    #[test]
    fn what_a_read_left_behind_a_put_goes_ahead_of_the_next_value() {
        let kinds = entities() | InterestKinds::TOKENS;
        each_seed(|seed| {
            for returns in [false, true] {
                // The session's own beacon falls where it falls.
                let [(free, asked), (held, asked_behind)] = [false, true].map(|held| {
                    let scene = Scene::standing(seed);
                    scene.declares_a_token();
                    if returns {
                        scene.joins(LATE);
                        let subscriber = fx::decl_subscriber(1, 0, Some(ITS_SUBSCRIBED));
                        let declare = fx::declare_envelope_decl_subscriber(subscriber);
                        let frame = encode_frame_with_declare(0, fx::stamped(declare), true);
                        hand_in(&scene.network, 1, LATE, &frame);
                        scene.turns.for_ms(LEASE_PAST_MS);
                    }
                    let since = scene.now();
                    // One that is back says that something of it went unheard.
                    let next = if returns { 3 } else { 0 };
                    hand_in(&scene.network, 1, LATE, &beacon_at(LATE, next));
                    scene.asks(LATE, next.into(), kinds, None);
                    scene.turned(held);
                    scene.puts();
                    let mut said = said(&scene.network, since);
                    said.retain(|said| *said != Said::Ask);
                    said.dedup_by(|next, last| (*next, *last) == (Said::Join, Said::Join));
                    scene.turns.for_ms(SETTLED_MS);
                    let asked = self::said(&scene.network, since).contains(&Said::Ask);
                    SessionDrive::close(&*scene.session);
                    (said, asked)
                });
                let answers = [Of::Subscriber, Of::Queryable, Of::Token];
                for of in answers {
                    assert!(
                        free.contains(&Said::Declared(of, true)),
                        "CONTROL: {free:?}"
                    );
                }
                assert_eq!([asked, asked_behind], [returns; 2], "seed {seed:#x}");
                assert_eq!(free.last(), Some(&Said::Put), "CONTROL: {free:?}");
                assert_eq!(held, free, "returns: {returns}, seed {seed:#x}");
            }
        });
    }

    /// A close made while the place is held leaves its Close behind what the read left. Turned red by a
    /// step that stops the session with it unsaid (`Session::step_group`).
    #[test]
    fn what_a_read_left_goes_ahead_of_the_close() {
        let scene = Scene::standing(1);
        let since = scene.now();
        scene.joins(LATE);
        scene.asks(LATE, 0, entities(), None);
        let session = &*scene.session;
        std::thread::scope(|scope| {
            let closer = session.holding_the_group_place(|| {
                scene.turns.turn();
                let closer = scope.spawn(move || SessionDrive::close(session));
                until("the close to wait for the group's place", || {
                    session.takes.group_leave_waits.load(Ordering::Relaxed) > 0
                });
                closer
            });
            let closer = closer.expect("the group has its place");
            assert!(closer.join().is_ok(), "the close returns");
        });
        let said = said(&scene.network, since);
        assert_eq!(said.first(), Some(&Said::Join), "{said:?}");
        let end = said.iter().position(|said| *said == Said::End);
        let close = said.iter().position(|said| *said == Said::Close);
        assert!(end.is_some() && end < close, "{said:?}");
    }
}
