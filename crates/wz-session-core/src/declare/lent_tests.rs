// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A `Declare`, an `Interest` or a `ResponseFinal` that the per-session slot
//! profile's receive path LENDS does what its owned form does, registry by
//! registry (fixed-memory step S9d).
//!
//! Each test feeds one stream of records twice, to two registries built alike: as
//! owned messages, one at a time (the per-message dispatch the owned projection of a record and
//! the tables' own tests take), and as the records decoded where their frame lies (handed by
//! their kind, what every receive hands). What each registry then did must be the same, and not
//! empty: a lent record that a registry ignored would pass an equality test of two empty logs, so
//! every test also pins what the log holds.
//!
//! The end-to-end claim (the lent records cost the heap nothing on a real session)
//! is `wz-session-lwip`'s `slot_control_records`; what this file adds is the
//! per-registry equivalence that file cannot see for the planes it does not
//! register (the queryables, the liveliness planes, the local tokens, the pending
//! replies).

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use sce_forge_runtime::codec::SceCursor;
use std::sync::{Arc, Mutex};

use crate::transport_profile::owned::DeclareOwned;
use hashbrown::HashMap;

use crate::decl_sink::DeclView;
use crate::declare_build::{
    build_declare_final, build_declare_final_reply, build_declare_queryable_with_id_info,
    build_declare_subscriber, build_declare_token, build_declare_token_reply,
    build_undeclare_queryable, build_undeclare_subscriber, build_undeclare_token,
};
use crate::driver_loop::InPlaceRecord;
use crate::locality::Locality;
use crate::network_message::NetworkMessage;
use crate::qos::Priority;
use crate::queryable_info::QueryableInfo;

type Log = Arc<Mutex<Vec<String>>>;

fn log() -> Log {
    Arc::new(Mutex::new(Vec::new()))
}

fn lines(log: &Log) -> Vec<String> {
    log.lock().expect("not poisoned").clone()
}

/// Hand `declare` to `owned` as its owned message and to `lent` as the record read where its
/// frame lies.
fn both_declare(
    declare: &DeclareOwned,
    mut owned: impl FnMut(&[NetworkMessage]),
    mut lent: impl FnMut(&InPlaceRecord<'_, '_>),
) {
    let owned_messages = vec![NetworkMessage::Declare(Box::new(declare.clone()))];
    // The record the in-place walk lends, read where the frame lies.
    let wire = declare
        .try_as_borrowed()
        .expect("a borrowed view")
        .encode_to_vec();
    let view =
        wz_codecs::declare::DeclareView::decode(&mut SceCursor::new(&wire)).expect("it decodes");
    let record = InPlaceRecord::of_frame(
        crate::driver_loop::RecordView::Declare(&view),
        true,
        0,
        Priority::DEFAULT,
    );
    owned(&owned_messages);
    lent(&record);
}

#[test]
fn a_lent_subscriber_declaration_reaches_the_remote_subscribers_as_the_owned_one_does() {
    use super::subscriber::RemoteSubscriberRegistry;
    let (owned_log, lent_log) = (log(), log());
    let mut owned = RemoteSubscriberRegistry::new();
    let mut lent = RemoteSubscriberRegistry::new();
    for (registry, log) in [(&mut owned, &owned_log), (&mut lent, &lent_log)] {
        let seen = log.clone();
        registry
            .on_subscriber_declared(move |d: &dyn DeclView| {
                seen.lock()
                    .expect("not poisoned")
                    .push(format!("+{} {}", d.id(), d.keyexpr()));
            })
            .expect("no quota is stated on this table");
        let seen = log.clone();
        registry
            .on_subscriber_undeclared(move |id| {
                seen.lock().expect("not poisoned").push(format!("-{id}"));
            })
            .expect("no quota is stated on this table");
    }
    let table: HashMap<u64, String> = HashMap::new();
    for declare in [
        build_declare_subscriber(crate::policy::DeclareQosExt::Stamped, 1, 0, Some("a/b"))
            .expect("build"),
        build_declare_subscriber(crate::policy::DeclareQosExt::Stamped, 2, 0, Some("c/d"))
            .expect("build"),
        build_undeclare_subscriber(crate::policy::DeclareQosExt::Stamped, 1),
        build_declare_final(crate::policy::DeclareQosExt::Stamped),
    ] {
        both_declare(
            &declare,
            |messages| owned.dispatch_messages(messages, &table),
            |record| lent.dispatch_record(record, &table),
        );
    }
    assert_eq!(
        lines(&lent_log),
        vec!["+1 a/b", "+2 c/d", "-1"],
        "the lent declarations were announced, and the DeclFinal was not"
    );
    assert_eq!(
        lines(&owned_log),
        lines(&lent_log),
        "as the owned form does"
    );
    assert_eq!(
        (owned.has_matching("c/d"), owned.has_matching("a/b")),
        (lent.has_matching("c/d"), lent.has_matching("a/b")),
        "and the peer's table holds the same declarations"
    );
    assert!(lent.has_matching("c/d") && !lent.has_matching("a/b"));
}

/// The final of the initial interest ends the peer's first declarations in either form: a
/// sender reads an absent subscriber as none only after it, and the declaration watch is told of
/// it. Another interest's final and an unsolicited one end nothing in either form.
#[test]
fn a_lent_initial_final_ends_the_peers_first_declarations_as_the_owned_one_does() {
    use super::subscriber::RemoteSubscriberRegistry;
    let mut owned = RemoteSubscriberRegistry::new();
    let mut lent = RemoteSubscriberRegistry::new();
    let table: HashMap<u64, String> = HashMap::new();
    for declare in [
        build_declare_final_reply(crate::policy::DeclareQosExt::Stamped, 7),
        build_declare_final(crate::policy::DeclareQosExt::Stamped),
    ] {
        both_declare(
            &declare,
            |messages| owned.dispatch_messages(messages, &table),
            |record| lent.dispatch_record(record, &table),
        );
    }
    assert_eq!(
        (
            owned.peer().initial_declarations_final(),
            lent.peer().initial_declarations_final()
        ),
        (false, false),
        "another interest's final and an unsolicited one end nothing"
    );
    both_declare(
        &build_declare_final_reply(
            crate::policy::DeclareQosExt::Stamped,
            crate::extbound::INITIAL_INTEREST_ID,
        ),
        |messages| owned.dispatch_messages(messages, &table),
        |record| lent.dispatch_record(record, &table),
    );
    assert_eq!(
        (
            owned.peer().initial_declarations_final(),
            lent.peer().initial_declarations_final()
        ),
        (true, true),
        "the initial interest's final ends them, lent as owned"
    );
}

/// A peer that has answered an Interest of the session's (a Declare naming an Interest other than
/// the initial one) has its subscribers read by equality under `KeyRule::Aggregated`, and one that
/// has only pushed what it holds, under the initial interest or none, by intersection, in either
/// form; a lost link forgets which it was. The CONTROL is `KeyRule::Equals`, which reads the
/// pushed wider key as no subscriber on the key throughout. Turned red by `KeyRule::for_peer`
/// reading `Aggregated` as `Equals` for every peer, by a dispatch that does not hand the
/// Declare's Interest to the peer (`RemoteDeclPeer::interest_named`), by one that takes the
/// initial interest for an answer (`answers_an_interest`), or by a link loss that keeps it
/// (`RemoteDeclPeer::final_forgotten`).
#[cfg(feature = "keyexpr-wildcard-double")]
#[test]
fn a_lent_answer_to_an_interest_is_read_as_the_owned_one_is() {
    use super::remote::KeyRule;
    use super::subscriber::RemoteSubscriberRegistry;
    let mut owned = RemoteSubscriberRegistry::new();
    let mut lent = RemoteSubscriberRegistry::new();
    let table: HashMap<u64, String> = HashMap::new();
    let pushed = [
        build_declare_subscriber(crate::policy::DeclareQosExt::Stamped, 1, 0, Some("home/**"))
            .expect("build"),
        build_declare_final_reply(
            crate::policy::DeclareQosExt::Stamped,
            crate::extbound::INITIAL_INTEREST_ID,
        ),
    ];
    for declare in &pushed {
        both_declare(
            declare,
            |messages| owned.dispatch_messages(messages, &table),
            |record| lent.dispatch_record(record, &table),
        );
    }
    for (form, registry) in [("owned", &owned), ("lent", &lent)] {
        assert!(
            !registry.peer().has_by("home/temp", KeyRule::Equals),
            "{form}: CONTROL: the wider key is no subscriber on the key itself"
        );
        assert!(
            registry.peer().has_by("home/temp", KeyRule::Aggregated),
            "{form}: a peer that only pushed is read by intersection"
        );
    }
    both_declare(
        &build_declare_final_reply(crate::policy::DeclareQosExt::Stamped, 7),
        |messages| owned.dispatch_messages(messages, &table),
        |record| lent.dispatch_record(record, &table),
    );
    for (form, registry) in [("owned", &owned), ("lent", &lent)] {
        assert!(
            !registry.peer().has_by("home/temp", KeyRule::Aggregated),
            "{form}: once it answered an Interest, by equality"
        );
        assert!(
            registry.peer().has_by("home/**", KeyRule::Aggregated),
            "{form}: which its own key meets"
        );
    }
    for registry in [&mut owned, &mut lent] {
        assert_eq!(registry.flush_declarations_on_link_loss(&|_| false), 1);
    }
    for declare in &pushed {
        both_declare(
            declare,
            |messages| owned.dispatch_messages(messages, &table),
            |record| lent.dispatch_record(record, &table),
        );
    }
    for (form, registry) in [("owned", &owned), ("lent", &lent)] {
        assert!(
            registry.peer().has_by("home/temp", KeyRule::Aggregated),
            "{form}: a lost link forgets the answer, and the peer reached again only pushed"
        );
    }
}

#[test]
fn a_lent_queryable_declaration_carries_its_completeness_as_the_owned_one_does() {
    use super::queryable::{QuerierCriterion, RemoteQueryableRegistry};
    let (owned_log, lent_log) = (log(), log());
    let mut owned = RemoteQueryableRegistry::new();
    let mut lent = RemoteQueryableRegistry::new();
    for (registry, log) in [(&mut owned, &owned_log), (&mut lent, &lent_log)] {
        let seen = log.clone();
        registry
            .on_queryable_declared(move |d: &dyn DeclView| {
                seen.lock()
                    .expect("not poisoned")
                    .push(format!("+{} {}", d.id(), d.keyexpr()));
            })
            .expect("no quota is stated on this table");
        let seen = log.clone();
        registry
            .on_queryable_undeclared(move |id| {
                seen.lock().expect("not poisoned").push(format!("-{id}"));
            })
            .expect("no quota is stated on this table");
    }
    let table: HashMap<u64, String> = HashMap::new();
    let info = |complete| QueryableInfo {
        complete,
        distance: 0,
    };
    for declare in [
        build_declare_queryable_with_id_info(
            crate::policy::DeclareQosExt::Stamped,
            1,
            "q/complete",
            info(true),
        )
        .expect("build"),
        build_declare_queryable_with_id_info(
            crate::policy::DeclareQosExt::Stamped,
            2,
            "q/partial",
            info(false),
        )
        .expect("build"),
        build_undeclare_queryable(crate::policy::DeclareQosExt::Stamped, 2),
    ] {
        both_declare(
            &declare,
            |messages| owned.dispatch_messages(messages, &table),
            |record| lent.dispatch_record(record, &table),
        );
    }
    assert_eq!(
        lines(&lent_log),
        vec!["+1 q/complete", "+2 q/partial", "-2"]
    );
    assert_eq!(
        lines(&owned_log),
        lines(&lent_log),
        "as the owned form does"
    );
    // Completeness is what a querier that demands it asks of the table: only the
    // declaration whose extension says complete answers it.
    let complete = QuerierCriterion::new("q/complete", Locality::Any, true).expect("a short key");
    let partial = QuerierCriterion::new("q/partial", Locality::Any, true).expect("a short key");
    assert_eq!(
        (
            owned.has_matching_for(&complete),
            owned.has_matching_for(&partial)
        ),
        (
            lent.has_matching_for(&complete),
            lent.has_matching_for(&partial)
        ),
    );
    assert!(
        lent.has_matching_for(&complete),
        "the completeness the lent declaration carried was read"
    );
}

#[test]
fn a_lent_token_declaration_is_announced_as_the_owned_one_is() {
    use super::liveliness::LivelinessRegistry;
    let (owned_log, lent_log) = (log(), log());
    let mut owned = LivelinessRegistry::new();
    let mut lent = LivelinessRegistry::new();
    for (registry, log) in [(&mut owned, &owned_log), (&mut lent, &lent_log)] {
        let seen = log.clone();
        registry
            .on_token_declared(move |d: &dyn DeclView| {
                seen.lock()
                    .expect("not poisoned")
                    .push(format!("+{} {}", d.id(), d.keyexpr()));
            })
            .expect("no quota is stated on this table");
        let seen = log.clone();
        registry
            .on_token_undeclared(move |id| {
                seen.lock().expect("not poisoned").push(format!("-{id}"));
            })
            .expect("no quota is stated on this table");
    }
    let table: HashMap<u64, String> = HashMap::new();
    for declare in [
        build_declare_token(crate::policy::DeclareQosExt::Stamped, 3, 0, Some("live/a"))
            .expect("build"),
        build_undeclare_token(crate::policy::DeclareQosExt::Stamped, 3),
    ] {
        both_declare(
            &declare,
            |messages| owned.dispatch_messages(messages, &table),
            |record| lent.dispatch_record_unclaimed(record, &table, &|_| false),
        );
    }
    assert_eq!(lines(&lent_log), vec!["+3 live/a", "-3"]);
    assert_eq!(
        lines(&owned_log),
        lines(&lent_log),
        "as the owned form does"
    );
    assert_eq!(lent.oversize(), 0, "nothing was past the bounded buffer");
}

/// The forms a peer's retraction of an entity names its key in, beside the id it was declared
/// under: none, as upstream zenoh's routers send; an empty key, as its session sends a
/// subscriber's and a queryable's; the peer's declaration `5` of `demo/a` and the rest, as
/// zenoh-pico does; and the whole key.
const RETRACTION_FORMS: [Option<(u16, &str)>; 4] =
    [None, Some((0, "")), Some((5, "/b")), Some((0, "demo/a/b"))];

/// The peer's declarations the zenoh-pico form names a key by.
fn peers_declarations() -> HashMap<u64, String> {
    let mut table = HashMap::new();
    table.insert(5, String::from("demo/a"));
    table
}

/// The retraction of the entity `id`, built by `id_only` where `names` is none and by `named`
/// with the key `names` gives otherwise.
fn retraction<E: core::fmt::Debug>(
    id_only: impl Fn(crate::policy::DeclareQosExt, u64) -> DeclareOwned,
    named: impl Fn(crate::policy::DeclareQosExt, u64, u16, &str) -> Result<DeclareOwned, E>,
    id: u64,
    names: Option<(u16, &str)>,
) -> DeclareOwned {
    let form = crate::policy::DeclareQosExt::Stamped;
    match names {
        None => id_only(form, id),
        Some((mapping, rest)) => named(form, id, mapping, rest).expect("a key within the bound"),
    }
}

/// A peer's retraction of a subscriber takes it out by its id in every form its key is named in,
/// and leaves its sibling, owned and lent alike. Turned red by a receive that reads the
/// retraction's key and takes nothing, or another entity, out for a form it does not resolve.
#[test]
fn a_subscribers_retraction_takes_it_out_by_its_id_in_every_form() {
    use super::subscriber::RemoteSubscriberRegistry;
    use crate::declare_build::build_undeclare_subscriber_on_wire;
    for names in RETRACTION_FORMS {
        let (owned_log, lent_log) = (log(), log());
        let mut owned = RemoteSubscriberRegistry::new();
        let mut lent = RemoteSubscriberRegistry::new();
        for (registry, log) in [(&mut owned, &owned_log), (&mut lent, &lent_log)] {
            let seen = log.clone();
            registry
                .on_subscriber_declared(move |d: &dyn DeclView| {
                    seen.lock()
                        .expect("not poisoned")
                        .push(format!("+{} {}", d.id(), d.keyexpr()));
                })
                .expect("no quota is stated on this table");
            let seen = log.clone();
            registry
                .on_subscriber_undeclared(move |id| {
                    seen.lock().expect("not poisoned").push(format!("-{id}"));
                })
                .expect("no quota is stated on this table");
        }
        let table = peers_declarations();
        for declare in [
            build_declare_subscriber(
                crate::policy::DeclareQosExt::Stamped,
                1,
                0,
                Some("demo/a/b"),
            )
            .expect("build"),
            build_declare_subscriber(
                crate::policy::DeclareQosExt::Stamped,
                2,
                0,
                Some("demo/a/c"),
            )
            .expect("build"),
            retraction(
                build_undeclare_subscriber,
                build_undeclare_subscriber_on_wire,
                1,
                names,
            ),
        ] {
            both_declare(
                &declare,
                |messages| owned.dispatch_messages(messages, &table),
                |record| lent.dispatch_record(record, &table),
            );
        }
        assert_eq!(
            lines(&lent_log),
            vec!["+1 demo/a/b", "+2 demo/a/c", "-1"],
            "{names:?}"
        );
        assert_eq!(lines(&owned_log), lines(&lent_log), "{names:?}: as owned");
        for registry in [&owned, &lent] {
            assert!(!registry.has_matching("demo/a/b"), "{names:?}: taken out");
            assert!(
                registry.has_matching("demo/a/c"),
                "{names:?}: its sibling stays"
            );
        }
    }
}

/// The queryable twin of the subscriber's test above, turned red as it is.
#[test]
fn a_queryables_retraction_takes_it_out_by_its_id_in_every_form() {
    use super::queryable::{QuerierCriterion, RemoteQueryableRegistry};
    use crate::declare_build::build_undeclare_queryable_on_wire;
    let info = QueryableInfo {
        complete: false,
        distance: 0,
    };
    for names in RETRACTION_FORMS {
        let (owned_log, lent_log) = (log(), log());
        let mut owned = RemoteQueryableRegistry::new();
        let mut lent = RemoteQueryableRegistry::new();
        for (registry, log) in [(&mut owned, &owned_log), (&mut lent, &lent_log)] {
            let seen = log.clone();
            registry
                .on_queryable_declared(move |d: &dyn DeclView| {
                    seen.lock()
                        .expect("not poisoned")
                        .push(format!("+{} {}", d.id(), d.keyexpr()));
                })
                .expect("no quota is stated on this table");
            let seen = log.clone();
            registry
                .on_queryable_undeclared(move |id| {
                    seen.lock().expect("not poisoned").push(format!("-{id}"));
                })
                .expect("no quota is stated on this table");
        }
        let table = peers_declarations();
        for declare in [
            build_declare_queryable_with_id_info(
                crate::policy::DeclareQosExt::Stamped,
                1,
                "demo/a/b",
                info,
            )
            .expect("build"),
            build_declare_queryable_with_id_info(
                crate::policy::DeclareQosExt::Stamped,
                2,
                "demo/a/c",
                info,
            )
            .expect("build"),
            retraction(
                build_undeclare_queryable,
                build_undeclare_queryable_on_wire,
                1,
                names,
            ),
        ] {
            both_declare(
                &declare,
                |messages| owned.dispatch_messages(messages, &table),
                |record| lent.dispatch_record(record, &table),
            );
        }
        assert_eq!(
            lines(&lent_log),
            vec!["+1 demo/a/b", "+2 demo/a/c", "-1"],
            "{names:?}"
        );
        assert_eq!(lines(&owned_log), lines(&lent_log), "{names:?}: as owned");
        let gone = QuerierCriterion::new("demo/a/b", Locality::Any, false).expect("a short key");
        let kept = QuerierCriterion::new("demo/a/c", Locality::Any, false).expect("a short key");
        for registry in [&owned, &lent] {
            assert!(!registry.has_matching_for(&gone), "{names:?}: taken out");
            assert!(
                registry.has_matching_for(&kept),
                "{names:?}: its sibling stays"
            );
        }
    }
}

/// The token twin of the subscriber's test above: a known token's retraction is told by its id
/// in every form, and its sibling is not told gone. Turned red as the subscriber's test is.
#[test]
fn a_tokens_retraction_takes_it_out_by_its_id_in_every_form() {
    use super::liveliness::LivelinessRegistry;
    use crate::declare_build::build_undeclare_token_on_wire;
    for names in RETRACTION_FORMS {
        let (owned_log, lent_log) = (log(), log());
        let mut owned = LivelinessRegistry::new();
        let mut lent = LivelinessRegistry::new();
        for (registry, log) in [(&mut owned, &owned_log), (&mut lent, &lent_log)] {
            let seen = log.clone();
            registry
                .on_token_declared(move |d: &dyn DeclView| {
                    seen.lock()
                        .expect("not poisoned")
                        .push(format!("+{} {}", d.id(), d.keyexpr()));
                })
                .expect("no quota is stated on this table");
            let seen = log.clone();
            registry
                .on_token_undeclared(move |id| {
                    seen.lock().expect("not poisoned").push(format!("-{id}"));
                })
                .expect("no quota is stated on this table");
        }
        let table = peers_declarations();
        for declare in [
            build_declare_token(
                crate::policy::DeclareQosExt::Stamped,
                3,
                0,
                Some("demo/a/b"),
            )
            .expect("build"),
            build_declare_token(
                crate::policy::DeclareQosExt::Stamped,
                4,
                0,
                Some("demo/a/c"),
            )
            .expect("build"),
            retraction(
                build_undeclare_token,
                build_undeclare_token_on_wire,
                3,
                names,
            ),
        ] {
            both_declare(
                &declare,
                |messages| owned.dispatch_messages(messages, &table),
                |record| lent.dispatch_record_unclaimed(record, &table, &|_| false),
            );
        }
        assert_eq!(
            lines(&lent_log),
            vec!["+3 demo/a/b", "+4 demo/a/c", "-3"],
            "{names:?}"
        );
        assert_eq!(lines(&owned_log), lines(&lent_log), "{names:?}: as owned");
    }
}

#[test]
fn a_lent_token_reaches_a_liveliness_subscriber_and_a_current_replays_final_completes_its_history()
{
    use super::liveliness_sample::{BoxedLivelinessSampleSink, LivelinessSample};
    use super::liveliness_subscriber::LivelinessSubscriberRegistry;
    let (owned_log, lent_log) = (log(), log());
    let mut owned = LivelinessSubscriberRegistry::new();
    let mut lent = LivelinessSubscriberRegistry::new();
    for (registry, log) in [(&mut owned, &owned_log), (&mut lent, &lent_log)] {
        let seen = log.clone();
        registry
            .register(
                4,
                "live/**",
                true,
                BoxedLivelinessSampleSink::new(move |sample: LivelinessSample<'_>| {
                    seen.lock().expect("not poisoned").push(format!(
                        "{:?} {} {}",
                        sample.kind, sample.keyexpr, sample.token_id
                    ));
                }),
            )
            .expect("register the subscriber");
    }
    let table: HashMap<u64, String> = HashMap::new();
    for declare in [
        build_declare_token(crate::policy::DeclareQosExt::Stamped, 3, 0, Some("live/a"))
            .expect("build"),
        // A token this subscriber's pattern does not cover.
        build_declare_token(crate::policy::DeclareQosExt::Stamped, 4, 0, Some("other/b"))
            .expect("build"),
        build_undeclare_token(crate::policy::DeclareQosExt::Stamped, 3),
        // The terminator of the subscriber's own CURRENT replay (interest 4).
        build_declare_final_reply(crate::policy::DeclareQosExt::Stamped, 4),
    ] {
        both_declare(
            &declare,
            |messages| owned.dispatch_messages(messages, &table),
            |record| lent.dispatch_record(record, &table),
        );
    }
    assert_eq!(lines(&lent_log), vec!["Put live/a 3", "Delete live/a 3"]);
    assert_eq!(
        lines(&owned_log),
        lines(&lent_log),
        "as the owned form does"
    );
    assert_eq!(
        (owned.history_complete(4), lent.history_complete(4)),
        (true, true),
        "the DeclFinal that answers a CURRENT interest completes the history"
    );
}

#[test]
fn a_lent_reply_to_a_liveliness_get_is_delivered_and_its_final_ends_the_get_as_the_owned_ones_do() {
    use super::liveliness_get::LivelinessGetRegistry;
    let (owned_log, lent_log) = (log(), log());
    let mut owned = LivelinessGetRegistry::new();
    let mut lent = LivelinessGetRegistry::new();
    for (registry, log) in [(&mut owned, &owned_log), (&mut lent, &lent_log)] {
        let replies = log.clone();
        let finals = log.clone();
        registry
            .register_get(
                9,
                None,
                move |reply| {
                    replies
                        .lock()
                        .expect("not poisoned")
                        .push(format!("reply {}", reply.keyexpr));
                },
                move |id| {
                    finals
                        .lock()
                        .expect("not poisoned")
                        .push(format!("final {id}"));
                },
            )
            .expect("register the get");
    }
    let table: HashMap<u64, String> = HashMap::new();
    for declare in [
        // An unsolicited token is not a get reply, on either form.
        build_declare_token(
            crate::policy::DeclareQosExt::Stamped,
            1,
            0,
            Some("not/a/reply"),
        )
        .expect("build"),
        build_declare_token_reply(crate::policy::DeclareQosExt::Stamped, 9, "live/x")
            .expect("build"),
        build_declare_final_reply(crate::policy::DeclareQosExt::Stamped, 9),
    ] {
        both_declare(
            &declare,
            |messages| owned.dispatch_messages(messages, &table),
            |record| lent.dispatch_record(record, &table),
        );
    }
    assert_eq!(lines(&lent_log), vec!["reply live/x", "final 9"]);
    assert_eq!(
        lines(&owned_log),
        lines(&lent_log),
        "as the owned form does"
    );
    assert!(!lent.has_pending(9), "the final removed the get");
}

#[test]
fn a_lent_interest_is_answered_by_the_local_tokens_as_the_owned_one_is() {
    use super::local_token::{answer_messages, answer_record, LocalTokenRegistry};
    use crate::declare_reply_sink::Recorder;
    use crate::interest_build::{build_interest_final, build_interest_liveliness_get};
    use crate::link_restriction::FaceLink;

    let mut registry = LocalTokenRegistry::new();
    registry.register(1, "live/a").expect("register");
    registry.register(2, "other/b").expect("register");
    let table: HashMap<u64, String> = HashMap::new();
    for interest in [
        build_interest_liveliness_get(5, 0, Some("live/**")).expect("build"),
        build_interest_liveliness_get(6, 0, None).expect("build"),
        // A FINAL solicits nothing.
        build_interest_final(5),
    ] {
        let (owned_written, lent_written) = (Recorder::default(), Recorder::default());
        let owned_messages = vec![NetworkMessage::Interest(interest.clone())];
        let wire = interest
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
        let view = wz_codecs::interest::InterestView::decode(&mut SceCursor::new(&wire))
            .expect("it decodes");
        answer_messages(
            &registry,
            FaceLink::UNNAMED,
            &owned_messages,
            &table,
            &owned_written,
        );
        let record = InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Interest(&view),
            true,
            0,
            Priority::DEFAULT,
        );
        answer_record(&registry, FaceLink::UNNAMED, &record, &table, &lent_written);
        assert_eq!(
            lent_written.take(),
            owned_written.take(),
            "interest {}: the same chain is written",
            interest.interest_id
        );
    }
    // And the lent one wrote something: the first interest matched one token.
    let first = build_interest_liveliness_get(5, 0, Some("live/**")).expect("build");
    let wire = first
        .try_as_borrowed()
        .expect("a borrowed view")
        .encode_to_vec();
    let view =
        wz_codecs::interest::InterestView::decode(&mut SceCursor::new(&wire)).expect("it decodes");
    let written = Recorder::default();
    answer_record(
        &registry,
        FaceLink::UNNAMED,
        &InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::Interest(&view),
            true,
            0,
            Priority::DEFAULT,
        ),
        &table,
        &written,
    );
    assert_eq!(written.take(), vec!["token 1 live/a 5", "final 5"]);
}

// A ResponseFinal is read off the wire, and so lent, only by a build that reads responses.
#[cfg(feature = "rx-response")]
#[test]
fn a_lent_response_final_ends_the_pending_get_as_the_owned_one_does() {
    use crate::reply::ReplyRegistry;
    use crate::reply_acceptance::ReplyAcceptance;
    use crate::response_final_build::build_response_final;
    use crate::sample::QosLevel;

    let (owned_log, lent_log) = (log(), log());
    let mut owned = ReplyRegistry::new();
    let mut lent = ReplyRegistry::new();
    for (registry, log) in [(&mut owned, &owned_log), (&mut lent, &lent_log)] {
        let finals = log.clone();
        registry
            .register(
                7,
                1,
                None,
                ReplyAcceptance::Any,
                |_reply| {},
                move |rid| {
                    finals
                        .lock()
                        .expect("not poisoned")
                        .push(format!("final {rid}"));
                },
            )
            .expect("no quota is stated on this table");
    }
    let table: HashMap<u64, String> = HashMap::new();
    // A final for a request nobody here asked is dropped, on both forms.
    for done in [
        build_response_final(99, QosLevel::default()),
        build_response_final(7, QosLevel::default()),
    ] {
        let owned_messages = vec![NetworkMessage::ResponseFinal(done.clone())];
        let wire = done
            .try_as_borrowed()
            .expect("a borrowed view")
            .encode_to_vec();
        let view = wz_codecs::response_final::ResponseFinalView::decode(&mut SceCursor::new(&wire))
            .expect("it decodes");
        let record = InPlaceRecord::of_frame(
            crate::driver_loop::RecordView::ResponseFinal(&view),
            true,
            0,
            Priority::DEFAULT,
        );
        owned.dispatch_messages(&owned_messages, &table);
        lent.dispatch_record(&record, &table);
    }
    assert_eq!(lines(&lent_log), vec!["final 7"]);
    assert_eq!(
        lines(&owned_log),
        lines(&lent_log),
        "as the owned form does"
    );
    assert_eq!(lent.len(), 0, "the final removed the pending get");
}

#[cfg(feature = "interest-future")]
#[test]
fn a_lent_alias_and_a_lent_subscriber_interest_are_kept_as_the_owned_ones_are() {
    use crate::declare_build::build_declare_kexpr;
    use crate::interest_build::{build_interest_final, build_interest_subscribers};
    use crate::pubsub::SubscriberRegistry;
    use crate::sink::BoxedSink;

    let mut owned: SubscriberRegistry<BoxedSink> = SubscriberRegistry::new();
    let mut lent: SubscriberRegistry<BoxedSink> = SubscriberRegistry::new();
    for registry in [&mut owned, &mut lent] {
        registry
            .register_sink(
                "i/**",
                Locality::Any,
                BoxedSink::new(|_sample: &crate::sink::SampleRef<'_>| {}),
            )
            .expect("register a subscriber the interest can name");
    }
    // The alias a peer minted: the same id must name the same keyexpr afterwards.
    both_declare(
        &build_declare_kexpr(crate::policy::DeclareQosExt::Stamped, 5, "i/area").expect("build"),
        |messages| {
            for message in messages {
                owned.dispatch(message, crate::reliability::Reliability::Reliable);
            }
        },
        |record| lent.dispatch_record(record),
    );
    assert_eq!(
        (owned.peer().alias_count(), lent.peer().alias_count()),
        (1, 1),
        "the alias is bound"
    );
    assert_eq!(
        lent.resolve_inbound_mapping(5).as_deref(),
        Some("i/area"),
        "and names the keyexpr it was declared on"
    );
    assert_eq!(
        owned.resolve_inbound_mapping(5),
        lent.resolve_inbound_mapping(5)
    );

    // A CURRENT and FUTURE subscriber interest: the row is kept and the answer is
    // written; its FINAL retires the row.
    let interest = build_interest_subscribers(11, true, true, 0, Some("i/**")).expect("build");
    let owned_messages = vec![NetworkMessage::Interest(interest.clone())];
    let wire = interest
        .try_as_borrowed()
        .expect("a borrowed view")
        .encode_to_vec();
    let view =
        wz_codecs::interest::InterestView::decode(&mut SceCursor::new(&wire)).expect("it decodes");
    let record = InPlaceRecord::of_frame(
        crate::driver_loop::RecordView::Interest(&view),
        true,
        0,
        Priority::DEFAULT,
    );
    let (owned_written, lent_written) = (
        crate::declare_reply_sink::Recorder::default(),
        crate::declare_reply_sink::Recorder::default(),
    );
    for message in &owned_messages {
        owned.dispatch_answering(
            message,
            crate::reliability::Reliability::Reliable,
            &owned_written,
        );
    }
    lent.dispatch_record_answering(&record, &lent_written);
    assert_eq!(
        (owned.peer().interest_count(), lent.peer().interest_count()),
        (1, 1),
        "the interest is kept"
    );
    let owned_answer = owned_written.take();
    assert_eq!(owned_answer.last().map(String::as_str), Some("final 11"));
    assert_eq!(owned_answer, lent_written.take(), "and answered alike");
    let done = build_interest_final(11);
    let owned_messages = vec![NetworkMessage::Interest(done.clone())];
    let wire = done
        .try_as_borrowed()
        .expect("a borrowed view")
        .encode_to_vec();
    let view =
        wz_codecs::interest::InterestView::decode(&mut SceCursor::new(&wire)).expect("it decodes");
    let record = InPlaceRecord::of_frame(
        crate::driver_loop::RecordView::Interest(&view),
        true,
        0,
        Priority::DEFAULT,
    );
    for message in &owned_messages {
        owned.dispatch(message, crate::reliability::Reliability::Reliable);
    }
    lent.dispatch_record(&record);
    assert_eq!(
        (owned.peer().interest_count(), lent.peer().interest_count()),
        (0, 0),
        "the FINAL retired it"
    );
}
