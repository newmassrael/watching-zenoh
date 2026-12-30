// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session whose link declares a key expression only at its first use (`on-use`, the
//! `keyexpr-declare-on-use` capability), read off what reaches the router's stand-in
//! (`tests::sim`): a key expression the program declares and never names on the link is never
//! declared to it, one it puts on is declared just before the first put, a subscriber names its
//! key by the declaration told just before it, a token names its key whole, and a retraction goes
//! only where the declaration went. The CONTROL is the same session under `declared`, upstream's
//! form, which declares every key expression as it is made. Every test runs under each seed of
//! its list. The keys are synthetic.

use core::num::NonZeroU64;

use wz_capi_port::{PeerLists, SessionApi, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::policy::{
    DeclarationSyncFinalInBurst, DeclarationSyncPacing, KeyWireForm, SessionPolicy,
};
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::shared_key_ids::KeyIdsAtOpen;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::declaration_pace::{snapshots, INTERVAL_MS};
#[cfg(feature = "push")]
use super::plain_put::way_with;
use super::sim::{each_seed, Sim, StandIn, STAND_IN_AT};
#[cfg(feature = "push")]
use super::DoorPut;
use super::{CatchAll, Command, CoopConfig, ROUTER_ZID};
use crate::{InitialFinal, OpenKeyIds};

/// What a declaration the router was sent names, for [`super::Seen::on_use_wire`]: its kind
/// and the id it is known by (a key expression's own), or the id it names its key by (a
/// subscriber's and a token's, 0 for a whole key). `None` for a declaration of another kind.
pub(super) fn named_by(
    body: &wz_codecs::declare::DeclareViewVariant<'_>,
) -> Option<(&'static str, u64)> {
    use wz_codecs::declare::DeclareViewVariant as V;
    match body {
        V::CodecZenohDeclKexpr(key) => Some(("keyexpr", key.id)),
        V::CodecZenohUndeclKexpr(gone) => Some(("undeclare-keyexpr", gone.id)),
        V::CodecZenohDeclSubscriber(subscriber) => {
            Some(("subscriber", id_of(&subscriber.keyexpr.body)))
        }
        V::CodecZenohDeclToken(token) => Some(("token", id_of(&token.keyexpr.body))),
        _ => None,
    }
}

/// The id a key on the wire is named by, 0 for a whole key.
pub(super) fn id_of(body: &wz_codecs::wireexpr::WireexprViewVariant<'_>) -> u64 {
    u64::from(wz_session_core::wireexpr_resolve::id_suffix_and_space_viewed(body).0)
}

/// The defaults, with `form` as the session's key-wire form.
fn policy_of(form: KeyWireForm) -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_key_wire_form(form)
        .expect("a host build allows every value of the key-wire form");
    policy
}

fn remote() -> PublishOptions<'static> {
    PublishOptions::put().with_locality(Locality::Remote)
}

/// What the router was sent of a session under `policy` whose link to it is stated `link`
/// (`None`: the session's form), with the ids of its two declarations: the session declares
/// `lab/unused` and `lab/used`, puts twice on `lab/used` by its declaration, lets both go and puts
/// a mark by its text, which reaches the router after everything the link was sent before it.
/// The router hears both puts on `lab/used` whatever the form.
fn wire_under(
    seed: u64,
    policy: SessionPolicy,
    link: Option<KeyWireForm>,
) -> (Vec<(&'static str, u64)>, u64, u64) {
    let sim = Sim::new(seed);
    let router = sim.stand_in(CatchAll::Held);
    let mut at_open = KeyIdsAtOpen::default();
    if let Some(form) = link {
        at_open
            .set_link(&format!("udp/{STAND_IN_AT}"), form)
            .expect("the heap has room");
    }
    let engine = sim.open_keyed_under(sim.config(), policy, OpenKeyIds::new(at_open));
    let unused = engine
        .acquire_keyexpr("lab/unused")
        .expect("a session with ids left declares");
    let used = engine
        .acquire_keyexpr("lab/used")
        .expect("a session with ids left declares");
    let (unused_id, used_id) = (
        u64::from(crate::tests::held_mapping(&unused)),
        u64::from(crate::tests::held_mapping(&used)),
    );
    let wire = WireKey::aliased(crate::tests::held_mapping(&used), None).at_row(used.row());
    for value in [b"one", b"two"] {
        engine
            .publish_on_wire_all("lab/used", &wire, value, &remote())
            .expect("a put the link carries");
    }
    used.release(&*engine);
    unused.release(&*engine);
    engine
        .publish_on_wire_all("lab/mark", &WireKey::literal(), b"mark", &remote())
        .expect("a put the link carries");
    sim.turns_until("the router to hear the mark", || {
        router.seen(|s| s.samples.iter().any(|(key, _)| key == "lab/mark"))
    });
    assert_eq!(
        router.seen(|s| s
            .samples
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect::<Vec<_>>()),
        [
            ("lab/used".to_owned(), b"one".to_vec()),
            ("lab/used".to_owned(), b"two".to_vec()),
            ("lab/mark".to_owned(), b"mark".to_vec()),
        ],
        "the router resolves each put's key"
    );
    (router.seen(|s| s.on_use_wire.clone()), unused_id, used_id)
}

/// The order an `on-use` link is sent the declarations and puts of [`wire_under`] in.
fn on_use_order(used: u64) -> Vec<(&'static str, u64)> {
    vec![
        ("keyexpr", used),
        ("push", used),
        ("push", used),
        ("undeclare-keyexpr", used),
        ("push", 0),
    ]
}

/// Under `on-use` the link is told `lab/used` just before the first put that names it and never
/// told `lab/unused`, and is sent the retraction of the one it was told alone. Turned red by a
/// link told a declaration when the session makes it (`tells_nothing`), by a put sent before its
/// declaration or with a declaration again (`named_on_use`), or by a retraction of a declaration
/// the link was never told (`send_undeclare_kexpr`).
#[test]
#[cfg(feature = "push")]
fn an_on_use_session_declares_a_key_just_before_its_first_put() {
    each_seed(|seed| {
        let (wire, _, used) = wire_under(seed, policy_of(KeyWireForm::OnUse), None);
        assert_eq!(wire, on_use_order(used));
    });
}

/// A publisher's puts on a link under `on-use` go from their plan once the link was told their
/// key, as under `declared`, and the router is told the key once, before the first of them. A link
/// dialled again is one whose peer was told nothing: the plan went with the link before it, the
/// key is told before the first put names it, and the puts after are planned again. Turned red by
/// a link under `on-use` that is never planned past (`Session::keep_plan`), by a plan made of a
/// key the link was not told (`SessionLinkActions::known_on_link`), or by a plan that outlives its
/// link (`Declarations::write_verdicts_at`), whose put the new router cannot resolve.
#[test]
#[cfg(feature = "push")]
fn a_publishers_puts_are_planned_once_their_link_was_told_the_key() {
    use std::sync::atomic::Ordering::SeqCst;
    each_seed(|seed| {
        for form in [KeyWireForm::OnUse, KeyWireForm::Declared] {
            let sim = Sim::new(seed);
            let stand_in = || {
                sim.tcp_stand_in(
                    STAND_IN_AT,
                    crate::tests::ROUTER_ZID,
                    crate::tests::CatchAll::None,
                )
            };
            let router = stand_in();
            let config = sim
                .config()
                .with(|config| crate::CoopConfig {
                    redial_ms: core::num::NonZeroU64::new(50),
                    open_timeout_ms: 300,
                    ..config
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]);
            let engine = sim.open_ip_under(config, policy_of(form));
            let params = remote().plain_put_params().expect("a plain put");
            let (hold, filter) = way_with(&*engine, "lab/x", params, |filter| {
                router.send(Command::DeclareSubscriber(1, "lab/**"));
                sim.reads_until(&engine, "the filter to open", || {
                    !engine.write_filter_active(filter)
                });
            });
            let id = u64::from(crate::tests::held_mapping(&hold));
            let put = || {
                assert!(
                    matches!(
                        engine.put_bare(filter, b"v"),
                        wz_capi_port::FilteredPut::Sent(Ok(_))
                    ),
                    "{form:?}: the bare put goes plain"
                );
            };
            // Three puts of which the last alone need go from a plan: the first may tell the key,
            // and the next plans.
            let from_a_plan = |router: &super::sim::StandIn| {
                put();
                put();
                assert!(engine.plan_state(filter).1, "{form:?}: planned");
                let plans = engine.takes.plans.load(SeqCst);
                put();
                assert_eq!(engine.takes.plans.load(SeqCst) - plans, 1, "{form:?}");
                sim.reads_until(&engine, "the router to receive the three", || {
                    router.seen(|s| s.pushes) == 3
                });
                router.seen(|s| {
                    assert_eq!(
                        s.undeclared_pushes,
                        [] as [wz_session_core::wire_id::ExprId; 0],
                        "{form:?}: a put it cannot resolve"
                    );
                    assert_eq!(
                        s.push_keys,
                        [const { None }; 3].map(|rest| (id as u16, rest))
                    );
                    let told = s
                        .on_use_wire
                        .iter()
                        .filter(|told| **told == ("keyexpr", id))
                        .count();
                    assert_eq!(told, 1, "{form:?}: the key told once");
                });
            };
            from_a_plan(&router);
            drop(router);
            // The face stops counting as up before its link is ended, which the plan goes with.
            sim.reads_until(&engine, "the plan to go with its link", || {
                engine.faces_up() == 0 && !engine.plan_state(filter).1
            });
            let router = stand_in();
            sim.steps_with_time(&engine, 10, "the next link", || engine.faces_up() == 1);
            router.send(Command::DeclareSubscriber(1, "lab/**"));
            sim.reads_until(&engine, "the filter to open again", || {
                !engine.write_filter_active(filter)
            });
            sim.rest(&engine);
            from_a_plan(&router);
            hold.release(&*engine);
        }
    });
}

/// CONTROL: under `declared` both declarations reach the router as the session makes them,
/// before any put, and both are retracted.
#[test]
#[cfg(feature = "push")]
fn a_declared_session_declares_every_key_as_it_is_made() {
    each_seed(|seed| {
        let (wire, unused, used) = wire_under(seed, policy_of(KeyWireForm::Declared), None);
        assert_eq!(
            wire,
            [
                ("keyexpr", unused),
                ("keyexpr", used),
                ("push", used),
                ("push", used),
                ("undeclare-keyexpr", used),
                ("undeclare-keyexpr", unused),
                ("push", 0),
            ]
        );
    });
}

/// An endpoint stated `on-use` apart from a session under `declared` is told its declarations
/// as a session under `on-use` is, and a statement for another endpoint leaves the link at the
/// session's form. Turned red by forms that read the session's form for a link stated apart
/// (`LinkKeyForms::form_of`), or a stated endpoint that reaches every link.
#[test]
#[cfg(feature = "push")]
fn an_endpoint_stated_on_use_apart_from_the_session_declares_on_use() {
    each_seed(|seed| {
        let (wire, _, used) = wire_under(
            seed,
            policy_of(KeyWireForm::Declared),
            Some(KeyWireForm::OnUse),
        );
        assert_eq!(wire, on_use_order(used));
        let (wire, unused, _) = wire_under(
            seed,
            policy_of(KeyWireForm::OnUse),
            Some(KeyWireForm::Declared),
        );
        assert_eq!(
            wire.first(),
            Some(&("keyexpr", unused)),
            "CONTROL: an endpoint stated `declared` under an `on-use` session"
        );
    });
}

/// A subscriber an `on-use` session declares by a key expression of its own names its key by
/// that declaration, told just before it; a token's key goes whole, with no declaration first.
/// Turned red by a subscriber sent before its key's declaration, or a token that names its key
/// by one (`entity_key_on_link`).
#[test]
fn an_on_use_session_tells_a_subscribers_key_before_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_under(sim.config(), policy_of(KeyWireForm::OnUse));
        let key = engine
            .acquire_keyexpr("lab/sub")
            .expect("a session with ids left declares");
        let id = u64::from(crate::tests::held_mapping(&key));
        engine
            .declare_entity_on_wire(
                "lab/sub",
                WireKey::aliased(crate::tests::held_mapping(&key), None).at_row(key.row()),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                ),
            )
            .expect("a session with ids left declares");
        #[cfg(feature = "liveliness")]
        {
            let alive = engine
                .acquire_keyexpr("lab/alive")
                .expect("a session with ids left declares");
            engine
                .declare_entity_on_wire(
                    "lab/alive",
                    WireKey::aliased(crate::tests::held_mapping(&alive), None).at_row(alive.row()),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .expect("the engine has liveliness");
        }
        let told = if cfg!(feature = "liveliness") { 3 } else { 2 };
        sim.turns_until("the router to be told every declaration", || {
            router.seen(|s| s.on_use_wire.len() >= told)
        });
        let wire = router.seen(|s| s.on_use_wire.clone());
        assert_eq!(
            wire.get(..2),
            Some(&[("keyexpr", id), ("subscriber", id)][..])
        );
        #[cfg(feature = "liveliness")]
        assert_eq!(
            wire.get(2..),
            Some(&[("token", 0)][..]),
            "a token's key goes whole"
        );
    });
}

/// A paced replay spends a turn on what its peer reads alone: at a burst of one, the first turn of a
/// link dialled again tells the first subscriber with the declaration of its key ahead of it, the
/// second turn the other, and the Final of the initial interest behind it. The declarations of the
/// three key expressions, which an `on-use` link is told nothing of as its replay comes to them, take
/// no turn. The CONTROL is that the peer reads nothing more once the clock stands. Turned red by a
/// replay that spends a turn's burst on a change its link is told nothing of (`Wrote::Untold`,
/// `replay::send_change`), whose first turns tell the peer nothing.
#[test]
fn a_paced_replay_spends_no_turn_on_a_key_an_on_use_link_is_not_told() {
    let (mut policy, limits) =
        snapshots(DeclarationSyncPacing::On, DeclarationSyncFinalInBurst::Off);
    policy
        .select_key_wire_form(KeyWireForm::OnUse)
        .expect("a host build allows every value of the key-wire form");
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let peer =
            || sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, CatchAll::None);
        let first = peer();
        let engine = sim.open_under(
            sim.config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    initial_final: InitialFinal::EVERY_PEER_LINK,
                    redial_ms: NonZeroU64::new(50),
                    open_timeout_ms: 300,
                    ..config
                })
                .under(limits),
            policy,
        );
        let _unused = engine
            .acquire_keyexpr("lab/unused")
            .expect("a session with ids left declares");
        let mut told = Vec::new();
        for text in ["lab/one", "lab/two"] {
            let key = engine
                .acquire_keyexpr(text)
                .expect("a session with ids left declares");
            let mapping = crate::tests::held_mapping(&key);
            engine
                .declare_entity_on_wire(
                    text,
                    WireKey::aliased(mapping, None).at_row(key.row()),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                    ),
                )
                .expect("a session with ids left declares");
            let id = u64::from(mapping);
            told.extend([("keyexpr", id), ("subscriber", id)]);
        }
        let read = |peer: &StandIn| {
            peer.seen(|seen| (seen.on_use_wire.clone(), seen.initial_finals.len()))
        };
        sim.steps_with_time(
            &engine,
            INTERVAL_MS as u32,
            "the first peer to be told both subscribers",
            || read(&first).0.len() == told.len(),
        );
        first.send(Command::Close);
        drop(first);
        sim.reads_until(&engine, "the link to be lost", || {
            engine.peer_identities().is_empty()
        });
        let second = peer();
        sim.steps_with_time(&engine, 1, "the link to be dialled again", || {
            !engine.peer_identities().is_empty()
        });
        sim.rest(&engine);
        assert_eq!(
            read(&second),
            (told[..2].to_vec(), 0),
            "seed {seed:#x}: the first turn tells the first subscriber"
        );
        for _ in 0..2 {
            sim.advance_ms(INTERVAL_MS);
            sim.rest(&engine);
            assert_eq!(
                read(&second),
                (told.clone(), usize::from(cfg!(wz_initial_final))),
                "seed {seed:#x}: the second turn tells the other and the Final, a third nothing"
            );
        }
    });
}
