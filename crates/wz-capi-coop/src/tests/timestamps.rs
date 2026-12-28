// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `entity-timestamp-opt-in` on this engine: the policy the session was opened under decides
//! whether a subscriber that states no choice, and a get that states none, see the timestamp the
//! router stamped, and a get's own choice wins over it, as the tokio engine resolves them. Each
//! value the build's domain excludes is passed over, as the tokio engine's tests pass it over. The
//! sessions are the simulated world's (`tests::sim`).

use std::sync::{Arc, Mutex};

use wz_capi_port::{SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::policy::{EntityTimestampOptIn, SessionPolicy};
use wz_session_core::sink::SampleRef;

use super::sim::{each_seed, IpEngine, Sim};
use super::{CatchAll, Command};
use crate::EngineHold;

/// What the session is opened under, and whether an entity that states nothing sees a timestamp
/// under it: hidden when taking part is opt-in, shown when it is not.
const CASES: [(EntityTimestampOptIn, bool); 2] = [
    (EntityTimestampOptIn::On, false),
    (EntityTimestampOptIn::Off, true),
];

/// A session of `sim` to its stand-in, opened under the build's policies with
/// `entity-timestamp-opt-in` set to `opt_in`; `None` when the build's domain excludes that value.
fn opened_under(sim: &Sim, opt_in: EntityTimestampOptIn) -> Option<EngineHold<IpEngine>> {
    let mut policy = SessionPolicy::defaults();
    policy.select_entity_timestamp_opt_in(opt_in).ok()?;
    Some(sim.open_ip_under(sim.config(), policy))
}

/// A subscriber declared through the port states no choice, so it sees the stamped sample's
/// timestamp exactly when the session's policy leaves taking part on.
#[test]
fn a_subscriber_sees_the_timestamp_as_the_sessions_policy_says() {
    each_seed(|seed| {
        for (opt_in, shown) in CASES {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let Some(engine) = opened_under(&sim, opt_in) else {
                continue;
            };
            let seen = Arc::new(Mutex::new(Vec::<bool>::new()));
            let into = seen.clone();
            engine
                .declare_entity_on_wire(
                    "demo/ts/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                        let into = into.clone();
                        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                            // Read as the pico ABI reads it (`wz-capi-pico`'s `with_metadata`): where the
                            // view holds it first, since a sample of the delivery lane carries its
                            // timestamp as parts and no hint.
                            let stamped =
                                sample.timestamp.is_some() || sample.timestamp_hint().is_some();
                            into.lock().unwrap().push(stamped);
                        })
                    }),
                )
                .expect("the session declares the subscriber");
            sim.reads_until(&engine, "the router to see the subscriber", || {
                router.seen(|s| s.declares) >= 1
            });
            router.send(Command::PushStamped("demo/ts/a", b"v"));
            sim.reads_until(&engine, "the stamped sample", || {
                !seen.lock().unwrap().is_empty()
            });
            assert_eq!(
                *seen.lock().unwrap(),
                [shown],
                "opened under {opt_in:?}, the subscriber sees the timestamp when it is {shown}"
            );
        }
    });
}

/// A get that states no choice sees the stamped reply's timestamp as the session's policy says,
/// and one that states a choice has it whatever the policy.
#[cfg(feature = "query")]
#[test]
fn a_get_sees_the_reply_timestamp_as_the_policy_says_unless_it_chooses() {
    each_seed(|seed| {
        use wz_capi_port::ReplyCallback;
        use wz_session_core::reply_sink::ReplyRef;

        use super::get::{remote_get, settle};

        for (opt_in, shown) in CASES {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let Some(engine) = opened_under(&sim, opt_in) else {
                continue;
            };
            settle(
                &sim,
                &router,
                &engine,
                Command::AnswerStamped("demo/ts/**", &[(0, b"r")]),
            );
            for (opts, want) in [
                (remote_get(), shown),
                (remote_get().with_expose_timestamp(!shown), !shown),
            ] {
                let seen = Arc::new(Mutex::new(Vec::<bool>::new()));
                let into = seen.clone();
                let callback = ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                    let stamped = reply.timestamp.is_some();
                    into.lock().unwrap().push(stamped);
                });
                let issued = engine.issue_get(
                    &wz_capi_port::GetOrder::plain(
                        "demo/ts/a",
                        &WireKey::literal(),
                        wz_capi_port::GetOf::Query(opts.ask()),
                    ),
                    None,
                    callback,
                );
                assert_eq!(issued, Ok(1), "one leg, to the router");
                sim.reads_until(&engine, "the stamped reply", || {
                    !seen.lock().unwrap().is_empty()
                });
                assert_eq!(
                    *seen.lock().unwrap(),
                    [want],
                    "opened under {opt_in:?}, the get sees the reply's timestamp when it is {want}"
                );
            }
        }
    });
}

/// A get told to hide the timestamp still keeps the latest reply of a key by it: of three replies
/// of one key, the newest between the others, the callback is handed the newest alone, with no
/// timestamp. The CONTROL is the same get that consolidates nothing, handed all three. A build that
/// shows every timestamp (`HIDES` false) refuses such a get by name and asks nobody. Turned red by
/// a build that takes a choice it cannot keep, or by a reply whose timestamp is hidden before the get consolidates it: the first or the last to
/// arrive is then the one kept, by the session's `consolidation-tie`.
#[cfg(feature = "query")]
#[test]
fn a_latest_get_orders_by_the_timestamp_it_does_not_show() {
    each_seed(|seed| {
        use wz_capi_port::ReplyCallback;
        use wz_session_core::query_mode::ConsolidationMode;
        use wz_session_core::reply_sink::ReplyRef;
        use wz_session_core::timestamp_visibility::HIDES;

        use super::get::{remote_get, settle};

        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        settle(
            &sim,
            &router,
            &engine,
            Command::AnswerStamped("demo/ts/**", &[(15, b"mid"), (20, b"new"), (10, b"old")]),
        );
        for (mode, want) in [
            (ConsolidationMode::None, &[&b"mid"[..], b"new", b"old"][..]),
            (ConsolidationMode::Latest, &[&b"new"[..]][..]),
        ] {
            // Held by the callback, which is dropped when the get ends.
            let seen = Arc::new(Mutex::new(Vec::<(Vec<u8>, bool)>::new()));
            let into = seen.clone();
            let callback = ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                into.lock()
                    .unwrap()
                    .push((reply.payload.to_vec(), reply.timestamp.is_some()));
            });
            let issued = engine.issue_get(
                &wz_capi_port::GetOrder::plain(
                    "demo/ts/a",
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(
                        remote_get()
                            .with_expose_timestamp(false)
                            .with_consolidation(mode)
                            .ask(),
                    ),
                ),
                None,
                callback,
            );
            if !HIDES {
                assert_eq!(
                    issued,
                    Err(wz_capi_port::Refusal::NotHonoured(
                        wz_capi_port::StatementNotHonoured::HiddenTimestamp
                    )),
                    "under {mode:?}, a build that hides none refuses the get by name"
                );
                assert!(
                    seen.lock().unwrap().is_empty(),
                    "the refused get is handed no reply"
                );
                continue;
            }
            assert_eq!(issued, Ok(1), "one leg, to the router");
            sim.reads_until(&engine, "the get to end", || Arc::strong_count(&seen) == 1);
            let want: Vec<_> = want.iter().map(|value| (value.to_vec(), false)).collect();
            assert_eq!(*seen.lock().unwrap(), want, "under {mode:?}");
        }
    });
}

/// A `Latest` get is handed the newest reply of each key and no other, however many keys answer it
/// and however long the values, those that cross in fragments among them: each key is answered by
/// an older and a newer value, which of the two comes first turning from key to key. The newer
/// values all bear one time, so replies of different keys that tie are each kept, where zenoh-pico
/// drops one of them. The CONTROL is the count of the replies sent, two a key. Turned red by a hold
/// of fewer keys or shorter replies than these, past which a key's older value is handed on too.
#[cfg(feature = "query")]
#[test]
fn a_latest_get_is_handed_the_newest_of_each_key_whatever_their_count_and_length() {
    use wz_session_core::caps;
    use wz_session_core::query_mode::ConsolidationMode;
    use wz_session_core::reply_sink::ReplyRef;

    use super::get::{remote_get, settle};

    // A build sized for a small target holds fewer and shorter ones.
    if caps::MAX_PENDING_REPLIES < 300 || caps::KEY_ARENA_BYTES < 16 << 20 {
        return;
    }
    let cases = [
        (1, 1_200),
        (9, 1_200),
        (20, 1_200),
        (300, 1_200),
        (1, 1_500),
        (9, 1_500),
        (1, 2_500),
        (300, 2_500),
        (1, 100_000),
        (9, 100_000),
    ]
    .map(|(keys, len)| {
        let [old, new]: [&'static [u8]; 2] =
            [b'o', b'n'].map(|value| &*Box::leak(vec![value; len].into_boxed_slice()));
        let mut replies = Vec::new();
        for n in 0..keys {
            let key = format!("demo/ts/{n}");
            let mut both = [(key.clone(), 10, old), (key, 20, new)];
            if n % 2 == 0 {
                both.reverse();
            }
            replies.extend(both);
        }
        (keys, new, &*Box::leak(replies.into_boxed_slice()))
    });
    each_seed(|seed| {
        for (keys, new, replies) in cases {
            assert_eq!(replies.len(), 2 * keys, "CONTROL: two a key");
            // A message the build does not rejoin reaches no get.
            if new.len() + caps::MAX_KEYEXPR_BYTES > caps::PICO_FRAG_MAX_BYTES {
                continue;
            }
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let answer = Command::AnswerOnKeysStamped("demo/ts/**", replies);
            settle(&sim, &router, &engine, answer);
            // Held by the callback, which is dropped when the get ends.
            let seen = Arc::new(Mutex::new(Vec::<(String, bool)>::new()));
            let into = seen.clone();
            let callback = wz_capi_port::ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                into.lock()
                    .unwrap()
                    .push((reply.keyexpr.to_string(), reply.payload.to_vec() == new));
            });
            let issued = engine.issue_get(
                &wz_capi_port::GetOrder::plain(
                    "demo/ts/**",
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(
                        remote_get()
                            .with_consolidation(ConsolidationMode::Latest)
                            .ask(),
                    ),
                ),
                None,
                callback,
            );
            assert_eq!(issued, Ok(1), "one leg, to the router");
            sim.reads_until(&engine, "the get to end", || Arc::strong_count(&seen) == 1);
            let want: Vec<_> = (0..keys).map(|n| (format!("demo/ts/{n}"), true)).collect();
            assert!(
                *seen.lock().unwrap() == want,
                "{keys} keys of {} bytes: {} replies handed, {} of them the newest",
                new.len(),
                seen.lock().unwrap().len(),
                seen.lock()
                    .unwrap()
                    .iter()
                    .filter(|(_, newest)| *newest)
                    .count()
            );
        }
    });
}

/// A Put the session receives bare is handed to its subscriber stamped off the session's clock,
/// with the session's id, where the clock stamps for the session's role; where the role does not
/// stamp (the CONTROL, zenoh's default map, a router's alone), it is handed as it came. Turned red
/// by a receive path that leaves a bare Put bare under a stamping clock, or one that stamps under a
/// clock whose role does not.
#[cfg(feature = "stamp-received")]
#[test]
fn a_bare_put_received_is_stamped_where_the_sessions_role_stamps() {
    each_seed(|seed| {
        use wz_node_time::node_clock::{NodeClockLimits, TimestampingEnabled};
        use wz_session_core::sample::TimestampHint;

        for (enabled, stamps) in [
            (TimestampingEnabled::all(true), true),
            (TimestampingEnabled::default(), false),
        ] {
            let mut policy = SessionPolicy::defaults();
            if policy
                .select_entity_timestamp_opt_in(EntityTimestampOptIn::Off)
                .is_err()
            {
                return;
            }
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip_under(
                sim.config().with(|config| crate::CoopConfig {
                    node_clock: Some(crate::NodeClockAsk {
                        enabled,
                        limits: NodeClockLimits::BUILD,
                        max_delta_ms: None,
                        drop_future_timestamp: false,
                    }),
                    ..config
                }),
                policy,
            );
            let seen = Arc::new(Mutex::new(Vec::<Option<TimestampHint>>::new()));
            let into = seen.clone();
            engine
                .declare_entity_on_wire(
                    "demo/ts/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                            into.lock().unwrap().push(sample.timestamp_hint());
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
            sim.reads_until(&engine, "the router to see the subscriber", || {
                router.seen(|s| s.declares) >= 1
            });
            router.send(Command::PushBatch("demo/ts/a", 3));
            sim.reads_until(&engine, "the samples", || seen.lock().unwrap().len() == 3);
            #[cfg(wz_push_runs)]
            assert_eq!(
                engine
                    .takes
                    .repeats
                    .load(std::sync::atomic::Ordering::SeqCst),
                2,
                "CONTROL: each Push after the first was known by its bytes"
            );
            let handed = seen.lock().unwrap().clone();
            if stamps {
                let zid = wz_capi_port::SessionApi::zid(&*engine);
                let stamps: Vec<_> = handed
                    .iter()
                    .map(|stamp| {
                        let stamp = stamp
                            .as_ref()
                            .expect("a bare Put is stamped where the role stamps");
                        assert_eq!(stamp.zid_prefix(), &zid[..], "with the session's id");
                        stamp.time
                    })
                    .collect();
                assert!(
                    stamps.is_sorted_by(|one, next| one < next),
                    "each Put a time of its own: {stamps:?}"
                );
            } else {
                assert_eq!(
                    handed,
                    [None, None, None],
                    "CONTROL: a role that does not stamp"
                );
            }
        }
    });
}
