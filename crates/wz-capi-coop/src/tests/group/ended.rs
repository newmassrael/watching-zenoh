// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The end of an entity as a group's members hear it. A member may never have been told the entity,
//! and a zenoh-pico member told the end of an id it does not hold ends its transport
//! (`vendor/zenoh-pico/src/session/interest.c` @ `if (prev_decl == NULL) {`), so the entity's
//! declaration goes ahead of its end, in the same frame, as the answer to an Interest nobody asked:
//! a member that never held the entity is told of none come alive. No read task runs: each datagram
//! is written on the test's thread before the call that makes it returns, and a member that hears it
//! is stepped by the test's turns.

use std::sync::Arc;

use wz_capi_port::group::GroupDeclarations;
use wz_capi_port::{EntityRow, FilterPlane, ListenerAsk, SessionDrive, SubscriberSink, WireKey};
use wz_codecs::declare::DeclareVariantIn;
use wz_session_core::extbound::UNASKED_INTEREST_ID;
use wz_session_core::held_list::HeldList;
use wz_session_core::locality::Locality;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::queryable_info::read_queryable_info;
use wz_session_core::sink::SampleRef;

use super::{
    each_seed, member_config, members_know_each_other, open_member, Network, Turns, WorldMember,
    GROUP,
};
use crate::tests::group_wire::walk_datagram;
use crate::EngineHold;

/// A declaration as the group carries it: its kind, the entity's id, and whether a queryable
/// answers for the whole of its key. `Unasked` answers an Interest nobody asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Told {
    Declared(&'static str, u64, bool),
    Unasked(&'static str, u64, bool),
    Ended(&'static str, u64),
}

/// What member 1 told from datagram `since` on: the declarations of each datagram that has any.
fn told(network: &Network, since: usize) -> Vec<Vec<Told>> {
    let datagrams = network.datagrams.lock().unwrap();
    let mut told = Vec::new();
    for (_, datagram) in datagrams[since..].iter().filter(|(from, _)| *from == 1) {
        let mut said = Vec::new();
        walk_datagram(datagram, |message| {
            let Some(NetworkMessage::Declare(declare)) = message else {
                return;
            };
            let declared = match declare.interest_id.as_option().copied() {
                None => Told::Declared,
                Some(UNASKED_INTEREST_ID) => Told::Unasked,
                Some(other) => panic!("no Interest is answered: {other}"),
            };
            said.push(match &declare.body {
                DeclareVariantIn::CodecZenohDeclSubscriber(d) => {
                    declared("subscriber", d.id, false)
                }
                DeclareVariantIn::CodecZenohUndeclSubscriber(d) => Told::Ended("subscriber", d.id),
                DeclareVariantIn::CodecZenohDeclQueryable(d) => {
                    let info = read_queryable_info(HeldList::entries(&d.extensions));
                    declared("queryable", d.id, info.complete)
                }
                DeclareVariantIn::CodecZenohUndeclQueryable(d) => Told::Ended("queryable", d.id),
                DeclareVariantIn::CodecZenohDeclToken(d) => declared("token", d.id, false),
                DeclareVariantIn::CodecZenohUndeclToken(d) => Told::Ended("token", d.id),
                other => panic!("no other declaration is told: {other:?}"),
            });
        });
        if !said.is_empty() {
            told.push(said);
        }
    }
    told
}

/// How many times the datagrams member 1 sent from `since` on carry `key`.
fn times_named(network: &Network, since: usize, key: &str) -> usize {
    let datagrams = network.datagrams.lock().unwrap();
    let sent = datagrams[since..].iter().filter(|(from, _)| *from == 1);
    sent.map(|(_, datagram)| {
        let at = datagram.windows(key.len());
        at.filter(|bytes| *bytes == key.as_bytes()).count()
    })
    .sum()
}

/// An entity a test declares; a queryable with its completeness.
#[derive(Debug, Clone, Copy)]
pub(super) enum Kind {
    Subscriber,
    #[cfg(feature = "queryable")]
    Queryable(bool),
    #[cfg(feature = "liveliness")]
    Token,
}

/// Declare an entity of `kind` on `key` of `member`.
pub(super) fn declare<
    L: crate::CoopLinks + 'static,
    C: wz_runtime_coop::ClockSource + Clone + 'static,
>(
    member: &crate::Session<L, C>,
    key: &str,
    kind: Kind,
) -> EntityRow {
    let asks = match kind {
        Kind::Subscriber => ListenerAsk::subscriber(
            Locality::Any,
            SubscriberSink::shared(|_: &SampleRef<'_>| {}),
        ),
        #[cfg(feature = "queryable")]
        Kind::Queryable(complete) => ListenerAsk::queryable(
            Locality::Any,
            complete,
            false,
            wz_capi_port::QueryableSink::shared(
                |_: &wz_session_core::query_sink::QueryRef<'_>,
                 _: wz_capi_port::QueryRow,
                 _: wz_capi_port::QblId| {},
            ),
        ),
        #[cfg(feature = "liveliness")]
        Kind::Token => ListenerAsk::token(()),
    };
    member
        .declare_entity_on_wire(key, WireKey::literal(), None, asks)
        .expect("a session with ids left declares")
        .id
}

/// Each kind of entity is told to end in one datagram that says the entity first, as it was
/// announced, a queryable with the completeness it was declared with, and names its key whole in
/// both. The CONTROL is the announcement, which answers no Interest. Turned red by an end told alone
/// (`ahead` left `None` in the `EntityGone` arm of `tell_group`), by the entity said again as news
/// (`UNASKED_INTEREST_ID` left out of its envelope), or by a queryable said again with another completeness than
/// its row's (`Retracting::complete`), which a zenoh-pico member that holds it takes over the one it had.
#[test]
fn an_entitys_end_goes_behind_its_declaration_in_one_datagram() {
    const KEY: &str = "demo/ended/one";
    let kinds = [
        ("subscriber", false, Kind::Subscriber),
        #[cfg(feature = "queryable")]
        ("queryable", true, Kind::Queryable(true)),
        #[cfg(feature = "queryable")]
        ("queryable", false, Kind::Queryable(false)),
        #[cfg(feature = "liveliness")]
        ("token", false, Kind::Token),
    ];
    for (kind, complete, asks) in kinds {
        let network = Arc::new(Network::default());
        let member = open_member(&network, 1, member_config(1, GROUP)).expect("the member joins");
        let since = network.datagrams.lock().unwrap().len();
        let entity = declare(&member, KEY, asks);
        let announced = told(&network, since);
        let Some([Told::Declared(_, id, _)]) = announced.first().map(Vec::as_slice) else {
            panic!("CONTROL: the announcement, {announced:?}");
        };
        let id = *id;
        let said = Told::Declared(kind, id, complete);
        assert_eq!(announced, [[said]], "CONTROL: the announcement");
        let since = network.datagrams.lock().unwrap().len();
        member.undeclare_entity(entity);
        let again = Told::Unasked(kind, id, complete);
        assert_eq!(told(&network, since), [[again, Told::Ended(kind, id)]]);
        assert_eq!(times_named(&network, since, KEY), 2, "{kind}: named whole");
        SessionDrive::close(&*member);
    }
}

/// An entity on a key no frame of the group holds twice is said in one datagram and told to end in the
/// next, still no news. The CONTROL is the same key in a group whose frame holds both. Turned red by
/// the two cut into one chain of fragments, which carries one message (`GroupTx::holds_together`
/// answering true), or by the one said apart left in no Interest.
#[test]
fn an_end_that_shares_no_frame_with_its_declaration_goes_in_the_datagram_after_it() {
    let key = std::format!("demo/{}", "k".repeat(200));
    let told_in = |batch_size: u16| {
        let network = Arc::new(Network::default());
        let mut config: crate::tests::Stated = member_config(1, GROUP);
        config.groups[0].profile.batch_size = batch_size;
        let member = open_member(&network, 1, config).expect("the member joins");
        let entity = declare(&member, &key, Kind::Subscriber);
        let since = network.datagrams.lock().unwrap().len();
        member.undeclare_entity(entity);
        let told = told(&network, since);
        SessionDrive::close(&*member);
        assert!(matches!(told[0][0], Told::Unasked(..)), "{told:?}");
        told.iter().map(Vec::len).collect::<Vec<_>>()
    };
    assert_eq!(told_in(2_048), [2], "CONTROL: one datagram of the two");
    assert_eq!(told_in(400), [1, 1], "the declaration, then the end");
}

/// Under a namespace, which each message is written under alone, the declaration and the end go in
/// two datagrams, the declaration under the namespace. Turned red by the two handed to the
/// namespace's writer as one message (`GroupTx::holds_together` asked nothing of the namespace).
#[cfg(feature = "routing-namespace")]
#[test]
fn an_end_under_a_namespace_goes_in_the_datagram_after_its_declaration() {
    let network = Arc::new(Network::default());
    let config = super::namespace::within(member_config(1, GROUP));
    let member = open_member(&network, 1, config).expect("the member joins");
    let entity = declare(&member, "demo/ended/one", Kind::Subscriber);
    let since = network.datagrams.lock().unwrap().len();
    member.undeclare_entity(entity);
    let said = told(&network, since);
    let each: Vec<&[Told]> = said.iter().map(Vec::as_slice).collect();
    let [[Told::Unasked("subscriber", id, _)], [Told::Ended("subscriber", ended)]] = each[..]
    else {
        panic!("a datagram each, the declaration first: {said:?}");
    };
    assert_eq!(id, ended);
    // An end's key is left as the session named it, as zenoh leaves a subscriber's
    // (`wz_session_core::namespace::apply_egress_declare`).
    assert_eq!(times_named(&network, since, "myns/demo/ended/one"), 1);
    SessionDrive::close(&*member);
}

/// What the second member heard of the first's declarations as they were made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Heard {
    All,
    /// It joined after them.
    JoinedLate,
    /// It stood in the group, and the datagrams that carried them were lost on it.
    Lost,
}

const HEARD: [Heard; 3] = [Heard::All, Heard::JoinedLate, Heard::Lost];

/// Two members of which the first made `declare`'s declarations and the second, which asks
/// `watch`'s, `heard` them so: with what each answered.
fn meet<D, W>(
    turns: &Turns,
    network: &Arc<Network>,
    heard: Heard,
    declare: impl FnOnce(&WorldMember) -> D,
    watch: impl FnOnce(&WorldMember) -> W,
) -> ([EngineHold<WorldMember>; 2], D, W) {
    let open = |member| {
        let mut config: crate::tests::Stated = member_config(member, GROUP);
        config.groups[0].declarations = GroupDeclarations::Mapped;
        let session = turns.open(network, member, config);
        session.expect("the member joins")
    };
    let first = open(1);
    let met = |first: &WorldMember| {
        let second = open(2);
        members_know_each_other(turns, first, &second);
        let watched = watch(&second);
        turns.for_ms(200);
        (second, watched)
    };
    let (declared, (second, watched)) = if heard == Heard::JoinedLate {
        (declare(&first), met(&first))
    } else {
        let met = met(&first);
        if heard == Heard::Lost {
            network.unheard.lock().unwrap().push((1, 2));
        }
        let declared = declare(&first);
        network.unheard.lock().unwrap().clear();
        (declared, met)
    };
    turns.for_ms(200);
    ([first, second], declared, watched)
}

/// The end of a token a member did not hear declared tells a liveliness subscriber without history
/// of none come alive. One that joined after the token holds it, answered as it asked the group on
/// joining, and is told its end alone. One that lost the declaration is told the end alone in a
/// build that tells one of a token not held (`unheld-token-retraction`), as zenoh does, and nothing
/// in any other, as zenoh-pico does. The CONTROLs are the member that heard the declaration, told
/// both, and a token declared next, told alive to each. Turned red by the token said ahead of its
/// end as news (`UNASKED_INTEREST_ID` left out of its envelope), or by a member that joins and asks
/// nothing (`Groups::ask_group`). Run under each seed of `SEEDS`.
#[cfg(feature = "liveliness")]
#[test]
fn a_tokens_end_tells_a_member_that_did_not_hear_it_declared_of_none_come_alive() {
    use wz_session_core::declare::liveliness_sample::LivelinessSampleKind::{Delete, Put};
    for heard in HEARD {
        each_seed(|seed| {
            let turns = Turns::new(seed);
            let network = Arc::new(Network::default());
            let ([first, second], token, (_watch, told)) = meet(
                &turns,
                &network,
                heard,
                |first| declare(first, "demo/ended/0", Kind::Token),
                |second| super::alive::subscribe(second, "demo/ended/**", false),
            );
            first.undeclare_entity(token);
            turns.for_ms(200);
            let _next = declare(&first, "demo/ended/new", Kind::Token);
            turns.for_ms(200);
            let told = told.lock().unwrap().clone();
            let mut told: Vec<_> = told.iter().map(|(kind, key)| (*kind, &key[..])).collect();
            assert_eq!(told.pop(), Some((Put, "demo/ended/new")), "CONTROL");
            let (alive, gone) = ((Put, "demo/ended/0"), (Delete, "demo/ended/0"));
            let expected = match heard {
                Heard::All => vec![alive, gone],
                Heard::JoinedLate => vec![gone],
                Heard::Lost if cfg!(feature = "unheld-token-retraction") => vec![gone],
                Heard::Lost => vec![],
            };
            assert_eq!(told, expected, "{heard:?}");
            for member in [second, first] {
                SessionDrive::close(&*member);
            }
        });
    }
}

/// The end of one of two entities on a key tells a matching listener of another member's nothing
/// while the second stands, whatever that member heard of the two as they were declared, and a
/// member that held them is told of no match once both ended. Turned red by the entity said ahead of
/// its end as news (`UNASKED_INTEREST_ID` left out of its envelope), or by one a member reads as an
/// entity of its sender's (`GroupFace::on_declare`). Run under each seed of `SEEDS`.
#[test]
fn an_end_tells_a_matching_listener_nothing_while_another_entity_stands() {
    const KEY: &str = "demo/ended/matched";
    let planes = [
        (FilterPlane::Subscribers, Kind::Subscriber),
        #[cfg(feature = "queryable")]
        (
            FilterPlane::Queryables {
                complete_required: false,
            },
            Kind::Queryable(true),
        ),
    ];
    for (plane, kind) in planes {
        for heard in HEARD {
            each_seed(|seed| {
                let turns = Turns::new(seed);
                let network = Arc::new(Network::default());
                let ([first, second], [one, other], told) = meet(
                    &turns,
                    &network,
                    heard,
                    |first| [(); 2].map(|()| declare(first, KEY, kind)),
                    |second| {
                        let key = WireKey::literal();
                        let filter = second
                            .declare_write_filter(plane, KEY, &key, None, Locality::Remote, None)
                            .expect("a session with ids left declares a filter")
                            .id;
                        let (sink, told) = crate::tests::heard();
                        second
                            .declare_filter_matching_listener(filter, sink)
                            .expect("a filter takes a listener");
                        told
                    },
                );
                let before = told.lock().unwrap().clone();
                if heard != Heard::Lost {
                    assert_eq!(before, [true], "CONTROL: {kind:?} {heard:?}");
                }
                first.undeclare_entity(one);
                turns.for_ms(200);
                assert_eq!(*told.lock().unwrap(), before, "{kind:?} {heard:?}");
                first.undeclare_entity(other);
                turns.for_ms(200);
                let (all, lost) = (vec![true, false], Vec::new());
                let told = told.lock().unwrap().clone();
                let expected = if heard == Heard::Lost { lost } else { all };
                assert_eq!(told, expected, "{kind:?} {heard:?}");
                for member in [second, first] {
                    SessionDrive::close(&*member);
                }
            });
        }
    }
}
