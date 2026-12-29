// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The end of an entity as a group's members hear it. A member may never have been told the entity,
//! and a zenoh-pico member told the end of an id it does not hold ends its transport
//! (`vendor/zenoh-pico/src/session/interest.c` @ `if (prev_decl == NULL) {`), so the entity's
//! declaration goes ahead of its end, in the same frame. No read task runs: each datagram is written
//! on the test's thread before the call that makes it returns.

use std::sync::Arc;

use wz_capi_port::{EntityRow, ListenerAsk, SessionDrive, SubscriberSink, WireKey};
use wz_codecs::declare::DeclareVariantIn;
use wz_session_core::held_list::HeldList;
use wz_session_core::locality::Locality;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::queryable_info::read_queryable_info;
use wz_session_core::sink::SampleRef;

use super::{member_config, open_member, Engine, Network, GROUP};
use crate::tests::group_said::walk_datagram;

/// A declaration as the group carries it: its kind, the entity's id, and whether a queryable
/// answers for the whole of its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Told {
    Declared(&'static str, u64, bool),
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
            said.push(match &declare.body {
                DeclareVariantIn::CodecZenohDeclSubscriber(d) => {
                    Told::Declared("subscriber", d.id, false)
                }
                DeclareVariantIn::CodecZenohUndeclSubscriber(d) => Told::Ended("subscriber", d.id),
                DeclareVariantIn::CodecZenohDeclQueryable(d) => {
                    let info = read_queryable_info(HeldList::entries(&d.extensions));
                    Told::Declared("queryable", d.id, info.complete)
                }
                DeclareVariantIn::CodecZenohUndeclQueryable(d) => Told::Ended("queryable", d.id),
                DeclareVariantIn::CodecZenohDeclToken(d) => Told::Declared("token", d.id, false),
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
enum Kind {
    Subscriber,
    #[cfg(feature = "queryable")]
    Queryable(bool),
    #[cfg(feature = "liveliness")]
    Token,
}

/// Declare an entity of `kind` on `key` of `member`.
fn declare(member: &Engine, key: &str, kind: Kind) -> EntityRow {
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
/// both. The CONTROL is the announcement. Turned red by an end told alone (`ahead` left `None` in the
/// `EntityGone` arm of `tell_group`), or by a queryable said again with another completeness than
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
        assert_eq!(told(&network, since), [[said, Told::Ended(kind, id)]]);
        assert_eq!(times_named(&network, since, KEY), 2, "{kind}: named whole");
        SessionDrive::close(&*member);
    }
}

/// An entity on a key no frame of the group holds twice is said in one datagram and told to end in the
/// next. The CONTROL is the same key in a group whose frame holds both. Turned red by the two cut into
/// one chain of fragments, which carries one message (`GroupTx::holds_together` answering true).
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
    let [[Told::Declared("subscriber", id, _)], [Told::Ended("subscriber", ended)]] = each[..]
    else {
        panic!("a datagram each, the declaration first: {said:?}");
    };
    assert_eq!(id, ended);
    // An end's key is left as the session named it, as zenoh leaves a subscriber's
    // (`wz_session_core::namespace::apply_egress_declare`).
    assert_eq!(times_named(&network, since, "myns/demo/ended/one"), 1);
    SessionDrive::close(&*member);
}
