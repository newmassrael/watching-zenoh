// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;

use std::sync::Mutex;

use wz_node_time::node_clock::NodeHlc;

#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
use wz_session_core::zid_hex::zid_to_zenoh_hex;
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[cfg(any(feature = "number-after-time", not(feature = "number-before-time")))]
use wz_session_core::{
    query_sink::{AnswerParts, ErrParts, QueryRef, ReplyError, ReplyOut},
    sample::QosLevel,
};

/// One sample a host sent: its kind, its payload's length, its time word and its number.
type SentSample = (SampleKind, usize, Option<u64>, Option<u32>);

/// What a host sent through its publisher, in order.
#[derive(Default)]
struct Sent(Mutex<Vec<SentSample>>);

impl Sent {
    /// Send one sample, as a host's publisher does: every byte taken.
    fn send(&self, payload: &[u8], options: PublishOptions<'_>) -> Result<usize, PublishError> {
        self.0.lock().unwrap().push((
            options.kind,
            payload.len(),
            options.timestamp.map(|timestamp| timestamp.time),
            options.source_info.map(|source| source.sn()),
        ));
        Ok(payload.len())
    }

    fn all(&self) -> Vec<SentSample> {
        self.0.lock().unwrap().clone()
    }
}

/// Options with no cache and no detection, numbered by sequence number.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
fn plain() -> AdvancedPublisherOptions {
    AdvancedPublisherOptions {
        cache: None,
        publisher_detection: false,
        ..AdvancedPublisherOptions::default()
    }
}

/// The block of a publisher on `key` with `options`, its plain publisher holding id 7.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
fn block_on(
    key: &str,
    options: AdvancedPublisherOptions,
    cache: Option<CacheStore>,
) -> PublisherBlock {
    PublisherPlan::check(key, options, SessionZid::from([0x01]), true)
        .expect("the plan is accepted")
        .into_block(7, cache)
}

/// A plan that cannot stamp refuses timestamp sequencing and one that can accepts it: the
/// precondition is the host's answer, which is what lets a host with its own clock answer for
/// itself. Turned red by a plan that ignores `stamps`.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn timestamp_sequencing_follows_the_hosts_answer() {
    let options = AdvancedPublisherOptions {
        sequencing: Sequencing::Timestamp,
        ..plain()
    };
    assert!(matches!(
        PublisherPlan::check("demo/ts", options.clone(), SessionZid::from([0x01]), false),
        Err(AdvancedPublisherError::TimestampingDisabled)
    ));
    assert!(PublisherPlan::check("demo/ts", options, SessionZid::from([0x01]), true).is_ok());
}

/// Asking for miss detection asks for sequence numbers: a publisher asked for a heartbeat under
/// timestamp sequencing is numbered, so a host with no clock accepts it and its `@adv` key names
/// its entity id. Turned red by a plan that keeps the sequencing it was given.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn miss_detection_numbers_the_samples_whatever_the_sequencing_said() {
    let options = AdvancedPublisherOptions {
        sequencing: Sequencing::Timestamp,
        sample_miss_detection: MissDetectionConfig::default().heartbeat(Duration::from_secs(1)),
        ..plain()
    };
    let plan = PublisherPlan::check("demo/hb", options, SessionZid::from([0x01]), false)
        .expect("a numbered publisher needs no clock");
    assert_eq!(
        plan.adv_keyexpr(7),
        format!("demo/hb/@adv/pub/{}/7/_", zid_to_zenoh_hex(&[0x01]))
    );
}

/// The `@adv` key names the entity id under sequence numbers and the timestamped chunk otherwise.
/// Turned red by a key that names the id whatever the sequencing.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn the_adv_key_names_the_id_only_for_a_numbered_publisher() {
    let zid = zid_to_zenoh_hex(&[0x01]);
    let numbered =
        PublisherPlan::check("demo/k", plain(), SessionZid::from([0x01]), true).expect("accepted");
    assert_eq!(
        numbered.adv_keyexpr(7),
        format!("demo/k/@adv/pub/{zid}/7/_")
    );
    let stamped = PublisherPlan::check(
        "demo/k",
        AdvancedPublisherOptions {
            sequencing: Sequencing::Timestamp,
            ..plain()
        },
        SessionZid::from([0x01]),
        true,
    )
    .expect("accepted");
    assert_eq!(
        stamped.adv_keyexpr(7),
        format!(
            "demo/k/@adv/pub/{zid}/{}/_",
            crate::advanced_ke::KE_ADV_UHLC
        )
    );
}

/// A publisher whose `@adv` key is no key expression is refused by the plan, before anything is
/// declared, whatever it declares: for a base out of form, one a canonizer would rewrite among
/// them, and for metadata out of form. A key a zenoh-pico peer's canonizer stops on is a key
/// expression and is admitted. Turned red by a plan that judges nothing, or the grammar alone.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_base_whose_adv_key_is_refused_is_refused_before_anything_is_declared() {
    let check = |base: &str, options| {
        PublisherPlan::check(base, options, SessionZid::from([0x01]), true).map(|_| ())
    };
    for base in [
        "demo//data",
        "demo/data/",
        "demo/foo?bar",
        "demo/$*/data",
        "demo/**/*",
    ] {
        assert!(
            matches!(
                check(base, plain()),
                Err(AdvancedPublisherError::InvalidAdvKeyexpr(_))
            ),
            "{base}"
        );
    }
    let mut metadata = plain();
    metadata.publisher_detection_metadata = Some("bad?chunk".to_owned());
    assert!(matches!(
        check("demo/data", metadata),
        Err(AdvancedPublisherError::InvalidAdvKeyexpr(_))
    ));
    assert!(check("demo/**/c/*", plain()).is_ok());
}

/// The plain publisher is declared with the publisher's own wire knobs, so its matching reads the
/// locality its samples go out with. Turned red by a publisher declared with a bare put's options.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn the_plain_publisher_is_declared_with_the_samples_knobs() {
    let plan = PublisherPlan::check(
        "demo/local",
        AdvancedPublisherOptions {
            allowed_destination: Locality::SessionLocal,
            ..plain()
        },
        SessionZid::from([0x01]),
        true,
    )
    .expect("accepted");
    assert_eq!(
        plan.publisher_options().allowed_destination,
        Locality::SessionLocal
    );
}

/// A delete is the put's one body with the Del kind and no value: it goes out as a Del with no
/// payload, takes the next number of the same counter, and its cache keeps it beside the puts.
/// Turned red by a delete that leaves the kind of the put it is written with.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[cfg(any(feature = "number-after-time", not(feature = "number-before-time")))]
#[test]
fn a_delete_is_sent_and_kept_as_a_del_through_the_puts_body() {
    let config = CacheConfig {
        max_samples: 3,
        ..CacheConfig::default()
    };
    let block = block_on("demo/del", plain(), Some(CacheStore::new(config)));
    let (hlc, sent) = (NodeHlc::disabled(), Sent::default());
    block
        .put_with(hlc.view(), b"xy", AdvancedPutOptions::default(), |p, o| {
            sent.send(p, o)
        })
        .expect("a put is accepted");
    assert_eq!(
        block.delete(hlc.view(), |p, o| sent.send(p, o)),
        Ok(0),
        "a Del carries no payload"
    );
    block
        .put_with(hlc.view(), b"z", AdvancedPutOptions::default(), |p, o| {
            sent.send(p, o)
        })
        .expect("a put is accepted");
    let all = sent.all();
    assert_eq!(
        all.iter().map(|s| (s.0, s.1)).collect::<Vec<_>>(),
        [
            (SampleKind::Put, 2),
            (SampleKind::Del, 0),
            (SampleKind::Put, 1)
        ]
    );
    assert_eq!(
        all.iter().map(|s| s.3).collect::<Vec<_>>(),
        [Some(0), Some(1), Some(2)],
        "one counter numbers the puts and the Del"
    );
    assert!(all.iter().all(|s| s.2.is_some()), "every sample is stamped");
    assert_eq!(
        block.cache().map(CacheStore::len),
        Some(3),
        "the Del is kept too"
    );
}

/// A timestamp the caller hands a put or a delete is the one the sample is sent with, in place of
/// the publisher's stamp, and the number is taken as for any sample; the put that hands none is
/// sent with the publisher's. Turned red by `publish_sample` stamping over the caller's timestamp.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[cfg(any(feature = "number-after-time", not(feature = "number-before-time")))]
#[test]
fn a_callers_timestamp_replaces_the_publishers_stamp() {
    let config = CacheConfig {
        max_samples: 3,
        ..CacheConfig::default()
    };
    let block = block_on("demo/given", plain(), Some(CacheStore::new(config)));
    let (hlc, sent) = (NodeHlc::disabled(), Sent::default());
    let given = |time| TimestampHint::new(time, &[0x07]).expect("a short id");
    block
        .put_with(
            hlc.view(),
            b"x",
            AdvancedPutOptions::default().with_timestamp(&given(42)),
            |p, o| sent.send(p, o),
        )
        .expect("a put is accepted");
    block
        .put_with(hlc.view(), b"y", AdvancedPutOptions::default(), |p, o| {
            sent.send(p, o)
        })
        .expect("a put is accepted");
    block
        .delete_at(hlc.view(), Some(&given(43)), |p, o| sent.send(p, o))
        .expect("a delete is accepted");
    let all = sent.all();
    assert_eq!(all[0].2, Some(42), "the caller's timestamp");
    assert_eq!(all[2].2, Some(43), "the caller's timestamp on a delete");
    let stamped = all[1]
        .2
        .expect("the publisher stamps a put that hands none");
    assert!(stamped >> 32 > 1_700_000_000, "the wall clock: {stamped}");
    assert_eq!(
        all.iter().map(|s| s.3).collect::<Vec<_>>(),
        [Some(0), Some(1), Some(2)],
        "every sample takes its number"
    );
    assert_eq!(block.cache().map(CacheStore::len), Some(3));
}

/// A node clock under the `trusted-only` policy (`true`) or `always` (`false`).
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[cfg(any(feature = "number-after-time", not(feature = "number-before-time")))]
fn node_clock(trusted_only: bool) -> NodeHlc {
    NodeHlc::for_node_over_source_by(
        &[0x01],
        wz_session_core::WhatAmI::Peer,
        wz_node_time::node_clock::TimestampingEnabled::all(true),
        wz_node_time::timestamp_source::SystemEpoch,
        &wz_session_core::policy::SessionPolicy::defaults(),
        &wz_session_core::limits::RuntimeLimits::BUILD,
    )
    .with_trusted_only_stamping(trusted_only)
}

/// `trusted-only` stamps no data with a clock that is not trusted, and an advanced publisher's
/// sample cannot go out without a time: it is refused, nothing is sent, and no number is taken.
/// Once the clock is reported synchronised the sample carries its time. Turned red by a refused
/// sample that took a number, or one stamped from the wall clock instead.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[cfg(any(feature = "number-after-time", not(feature = "number-before-time")))]
#[test]
fn a_trusted_only_node_refuses_a_sample_until_its_clock_is_trusted() {
    let hlc = node_clock(true);
    let block = block_on("demo/untrusted", plain(), None);
    let sent = Sent::default();
    assert_eq!(
        block.put_with(hlc.view(), b"x", AdvancedPutOptions::default(), |p, o| sent
            .send(p, o)),
        Err(PublishError::ClockUntrusted)
    );
    assert_eq!(
        block.delete(hlc.view(), |p, o| sent.send(p, o)),
        Err(PublishError::ClockUntrusted)
    );
    assert!(sent.all().is_empty(), "nothing went out");

    assert!(hlc.report_sync_acquired());
    block
        .put_with(hlc.view(), b"x", AdvancedPutOptions::default(), |p, o| {
            sent.send(p, o)
        })
        .expect("a trusted clock stamps the sample");
    let all = sent.all();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].3, Some(0), "the refused samples took no number");
    let time = all[0].2.expect("the sample carries a time");
    assert!(
        time >> 32 > 1_700_000_000,
        "the clock's time: {}",
        time >> 32
    );
}

/// With the policy off (`always`, the default and upstream's) the node's clock stamps every
/// sample whatever its standing. Turned red by a refusal under `always`.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[cfg(any(feature = "number-after-time", not(feature = "number-before-time")))]
#[test]
fn with_the_policy_off_every_sample_carries_the_node_clocks_time() {
    let hlc = node_clock(false);
    let block = block_on("demo/always", plain(), None);
    let sent = Sent::default();
    block
        .put_with(hlc.view(), b"x", AdvancedPutOptions::default(), |p, o| {
            sent.send(p, o)
        })
        .expect("stamped with the clock as it stands");
    block
        .delete(hlc.view(), |p, o| sent.send(p, o))
        .expect("and a delete too");
    let all = sent.all();
    let (first, second) = (all[0].2.unwrap(), all[1].2.unwrap());
    assert!(second > first, "one clock: {first} then {second}");
}

/// The one put body carries the time word its host's session orders, and a sample refused for
/// want of a time sends nothing, as zenoh-pico refuses the put whose `z_timestamp_new` failed;
/// taking the number after the time it takes none. Turned red by `publish_sample` taking the
/// number before the time, or the proposal sent in place of the ordered word.
#[cfg(any(feature = "number-after-time", not(feature = "number-before-time")))]
#[test]
fn the_put_body_carries_the_hosts_time_and_a_refused_time_takes_no_number_after_it() {
    refused_time_and_numbers(NumberOrder::AfterTime, 1);
}

/// Taking the number before the time, as zenoh-pico does, a sample refused its time spends one.
/// Turned red by `publish_sample` taking the number after the time.
#[cfg(any(feature = "number-before-time", not(feature = "number-after-time")))]
#[test]
fn a_refused_time_spends_a_number_taken_before_it() {
    refused_time_and_numbers(NumberOrder::BeforeTime, 2);
}

/// The order each value is read as, in the form the test is built in. With both features on or
/// neither, each value as the door handed it and the default after the time, as before the
/// features; with one alone, that order, which is the default too. Turned red by a put body that
/// reads another value than the one handed where both are linked, or by a build of one order
/// whose default is the other.
#[test]
fn an_order_is_read_as_handed_unless_the_image_links_one_alone() {
    use NumberOrder::{AfterTime, BeforeTime};
    match (
        cfg!(feature = "number-after-time"),
        cfg!(feature = "number-before-time"),
    ) {
        (true, false) => {
            assert_eq!(AfterTime.linked(), AfterTime);
            assert_eq!(NumberOrder::default(), AfterTime);
        }
        (false, true) => {
            assert_eq!(BeforeTime.linked(), BeforeTime);
            assert_eq!(NumberOrder::default(), BeforeTime);
        }
        _ => {
            assert_eq!(AfterTime.linked(), AfterTime);
            assert_eq!(BeforeTime.linked(), BeforeTime);
            assert_eq!(NumberOrder::default(), AfterTime);
        }
    }
}

/// An image of the number before the time alone refuses, in a debug build, the order after it:
/// no door of it hands that order. Turned red by `linked` reading it as handed.
#[cfg(all(
    feature = "number-before-time",
    not(feature = "number-after-time"),
    debug_assertions
))]
#[test]
#[should_panic(expected = "no door of this image hands this order of a number and its time")]
fn an_image_of_the_number_before_the_time_refuses_it_after() {
    let _ = NumberOrder::AfterTime.linked();
}

/// An image of the number after the time alone refuses, in a debug build, the order before it.
/// Turned red by `linked` reading it as handed.
#[cfg(all(
    feature = "number-after-time",
    not(feature = "number-before-time"),
    debug_assertions
))]
#[test]
#[should_panic(expected = "no door of this image hands this order of a number and its time")]
fn an_image_of_the_number_after_the_time_refuses_it_before() {
    let _ = NumberOrder::BeforeTime.linked();
}

/// Three puts numbered in `order`, the second refused its time: the third's number is
/// `after_refusal`.
fn refused_time_and_numbers(order: NumberOrder, after_refusal: u32) {
    let counter = AtomicU32::new(0);
    let sent = Sent::default();
    let put = |time: Result<u64, PublishError>| {
        publish_sample(
            &OnePut {
                keyexpr: "demo/ordered",
                payload: SamplePayload::Bytes(b"x"),
                options: AdvancedPutOptions::default(),
                kind: SampleKind::Put,
            },
            SampleStamps {
                zid: &[0x01],
                eid: 7,
                counter: Some(&counter),
                order,
            },
            None::<&CacheStore>,
            || time,
            &mut PublishOptions::put(),
            |options| sent.send(b"x", options.clone()),
        )
    };
    assert_eq!(put(Ok(42)), Ok(1));
    assert_eq!(
        put(Err(PublishError::TimestampExhausted)),
        Err(PublishError::TimestampExhausted)
    );
    assert_eq!(put(Ok(43)), Ok(1));
    assert_eq!(
        sent.all()
            .iter()
            .map(|sample| (sample.2, sample.3))
            .collect::<Vec<_>>(),
        [(Some(42), Some(0)), (Some(43), Some(after_refusal))],
        "{order:?}"
    );
}

/// A refusal of the host's send is the put's, and the sample is kept all the same, as zenoh-pico's
/// put and zenoh's keep it before they send it: a subscriber that asks for its number after is
/// answered with it. Turned red by a sample kept only once it was sent.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[cfg(any(feature = "number-after-time", not(feature = "number-before-time")))]
#[test]
fn a_sample_whose_send_failed_answers_a_later_query() {
    let store = CacheStore::new(CacheConfig::default());
    let block = block_on("demo/held", plain(), Some(store.clone()));
    let refused = block.put_with(
        NodeHlc::disabled().view(),
        b"x",
        AdvancedPutOptions::default(),
        |_, _| Err(PublishError::HeldConduit),
    );
    assert_eq!(refused, Err(PublishError::HeldConduit));

    let mut answered = Numbers::default();
    let asked = QueryRef {
        parameters: Some(b"_sn=0..0"),
        ..QueryRef::new(0, "demo/held", QosLevel::DEFAULT)
    };
    store.query_handler(|| 0)(&asked, &mut answered);
    assert_eq!(answered.0, [Some(0)]);
}

/// The encoding and the attachment a put names go out with the sample itself, and not only with
/// the record its cache answers with; a put that names neither goes out with neither. Turned red
/// by a stamp that leaves either out of the options the host sends with, which a test of the
/// cache's answer does not see.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[cfg(any(feature = "number-after-time", not(feature = "number-before-time")))]
#[cfg(all(feature = "pubsub-encoding", feature = "pubsub-attachment"))]
#[test]
fn a_puts_encoding_and_attachment_go_out_with_it() {
    let block = block_on("demo/with", plain(), None);
    let hlc = NodeHlc::disabled();
    let mut sent = Vec::new();
    for options in [
        AdvancedPutOptions::default()
            .with_encoding(EncodingHint {
                packed_id: 0x0B,
                schema: None,
            })
            .with_attachment(b"side-band".to_vec()),
        AdvancedPutOptions::default(),
    ] {
        block
            .put_with(hlc.view(), b"x", options, |payload, options| {
                sent.push((
                    options.encoding.as_ref().map(|e| e.view().packed_id),
                    options.attachment.map(<[u8]>::to_vec),
                ));
                Ok(payload.len())
            })
            .expect("a put is accepted");
    }
    assert_eq!(
        sent,
        [(Some(0x0B), Some(b"side-band".to_vec())), (None, None)]
    );
}

/// A chunk of shared memory put through the publisher is kept and answered as the chunk, so a
/// subscriber that recovers it is sent its descriptor; the bytes put after it are answered as
/// bytes, the CONTROL. Turned red by a put that keeps a copy of the chunk's bytes, or an answer
/// that stages one.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[cfg(any(feature = "number-after-time", not(feature = "number-before-time")))]
#[cfg(feature = "transport-shm")]
#[test]
fn a_chunk_is_kept_and_answered_as_the_chunk() {
    use wz_session_core::extshm::{ShmReservation, ShmSendBuffer, ShmSendHandle};
    use wz_session_core::query_sink::PartsBody;

    /// A chunk of a test's own.
    struct Page;

    impl ShmSendBuffer for Page {
        fn bytes(&self) -> &[u8] {
            b"chunk"
        }
        fn protocol(&self) -> u32 {
            0
        }
        fn receiver_view(&self) -> Option<wz_session_core::link::RxBytes> {
            None
        }
        fn reserve_for_receiver(self: Arc<Self>) -> Box<dyn ShmReservation> {
            unreachable!("nothing here sends a descriptor")
        }
    }

    impl ShmChunk for Page {
        fn bytes(&self) -> &[u8] {
            b"chunk"
        }
        fn send_handle(self: Arc<Self>) -> ShmSendHandle {
            ShmSendHandle::new(self)
        }
        fn into_any(self: Arc<Self>) -> Arc<dyn core::any::Any + Send + Sync> {
            self
        }
    }

    /// Each answered payload, and whether it was answered as a chunk.
    #[derive(Default)]
    struct Answered(Vec<(Vec<u8>, bool)>);

    impl ReplyOut for Answered {
        fn send(&mut self, parts: AnswerParts<'_>) -> Result<(), ReplyError> {
            self.0.push((
                parts.body.bytes().expect("a payload in one slice").to_vec(),
                matches!(parts.body, PartsBody::Shared(_)),
            ));
            Ok(())
        }
        fn send_err(&mut self, _: ErrParts<'_>) -> Result<(), ReplyError> {
            Ok(())
        }
        fn with_responder(&mut self, _: &[u8], _: u32) {}
        fn clear_responder(&mut self) {}
        fn responder(&self) -> Option<(&[u8], u32)> {
            None
        }
    }

    let store = CacheStore::new(CacheConfig {
        max_samples: 2,
        ..CacheConfig::default()
    });
    let block = block_on("demo/chunk", plain(), Some(store.clone()));
    let hlc = NodeHlc::disabled();
    let page = Arc::new(Page);
    let chunk: Arc<dyn ShmChunk> = page.clone();
    block
        .put_shm_with(hlc.view(), &chunk, AdvancedPutOptions::default(), |_| Ok(5))
        .expect("a chunk is accepted");
    assert_eq!(
        Arc::strong_count(&page),
        3,
        "the test's two handles and the cache's"
    );
    block
        .put_with(
            hlc.view(),
            b"bytes",
            AdvancedPutOptions::default(),
            |p, _| Ok(p.len()),
        )
        .expect("a put is accepted");

    let mut answered = Answered::default();
    store.query_handler(|| 0)(
        &QueryRef::new(0, "demo/chunk", QosLevel::DEFAULT),
        &mut answered,
    );
    assert_eq!(
        answered.0,
        [(b"chunk".to_vec(), true), (b"bytes".to_vec(), false)]
    );
}

/// The numbers of the samples a cache answered with, in order.
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[cfg(any(feature = "number-after-time", not(feature = "number-before-time")))]
#[derive(Default)]
struct Numbers(Vec<Option<u32>>);

#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[cfg(any(feature = "number-after-time", not(feature = "number-before-time")))]
impl ReplyOut for Numbers {
    fn send(&mut self, parts: AnswerParts<'_>) -> Result<(), ReplyError> {
        self.0.push(parts.source_info.map(|source| source.sn()));
        Ok(())
    }
    fn send_err(&mut self, _: ErrParts<'_>) -> Result<(), ReplyError> {
        Ok(())
    }
    fn with_responder(&mut self, _: &[u8], _: u32) {}
    fn clear_responder(&mut self) {}
    fn responder(&self) -> Option<(&[u8], u32)> {
        None
    }
}

/// A cache of `config` in `memory`, which its caller keeps where it is past the cache's use.
#[cfg(any(feature = "number-after-time", not(feature = "number-before-time")))]
fn cache_in(
    memory: &crate::advanced_cache::CacheMemory,
    config: CacheConfig,
    overflow: crate::advanced_cache::Overflow,
) -> CacheIn {
    let rows = memory.declare(config, overflow).expect("a block free");
    // SAFETY: the caller's.
    let at = unsafe { crate::advanced_cache::CacheMemoryAt::new(core::ptr::NonNull::from(memory)) };
    CacheIn::new(rows, at)
}

/// A cache in lent bytes that refuses a new sample refuses the put past its depth before it is
/// sent or numbered. A put the clock refused gives its room back, so the next put is admitted, and
/// one the send refused keeps its sample and its room. Turned red by a put body that does not
/// withdraw the room of a sample it never stamped (the third put is refused), one that withdraws a
/// failed send's (the fourth is admitted), or a cache that lets its oldest go.
#[cfg(any(feature = "number-after-time", not(feature = "number-before-time")))]
#[test]
fn a_lent_cache_that_refuses_new_refuses_past_its_depth_and_an_unstamped_put_gives_its_room_back() {
    let mut words = vec![0u64; 1024 / 8];
    let span = core::ptr::NonNull::from(&mut words[..]).cast::<u8>();
    let span = core::ptr::NonNull::slice_from_raw_parts(span, 1024);
    // SAFETY: `words` outlives the memory, and nothing else touches it.
    let memory = unsafe { crate::advanced_cache::CacheMemory::lent(span) }.expect("a table");
    let lent = cache_in(
        &memory,
        CacheConfig {
            max_samples: 2,
            ..CacheConfig::default()
        },
        crate::advanced_cache::Overflow::RefuseNew,
    );
    let counter = AtomicU32::new(0);
    let sent = Sent::default();
    let put = |payload: &'static [u8], time: Result<u64, PublishError>, send_ok: bool| {
        publish_sample(
            &OnePut {
                keyexpr: "demo/lent",
                payload: SamplePayload::Bytes(payload),
                options: AdvancedPutOptions::default(),
                kind: SampleKind::Put,
            },
            SampleStamps {
                zid: &[0x01],
                eid: 7,
                counter: Some(&counter),
                order: NumberOrder::AfterTime,
            },
            Some(&lent),
            || time,
            &mut PublishOptions::put(),
            |options| {
                if send_ok {
                    sent.send(payload, options.clone())
                } else {
                    Err(PublishError::HeldConduit)
                }
            },
        )
    };
    assert_eq!(put(b"a", Ok(10), true), Ok(1));
    assert_eq!(
        put(b"b", Err(PublishError::ClockUntrusted), true),
        Err(PublishError::ClockUntrusted),
        "the clock refused it"
    );
    assert_eq!(
        put(b"b", Ok(12), false),
        Err(PublishError::HeldConduit),
        "admitted to the room the clock's refusal gave back, and refused by the send"
    );
    assert_eq!(
        put(b"c", Ok(13), true),
        Err(PublishError::ExceedsCacheRoom),
        "the cache is full and keeps what it holds"
    );
    assert_eq!(lent.len(), 2);
    assert_eq!(
        sent.all()
            .iter()
            .map(|sample| (sample.2, sample.3))
            .collect::<Vec<_>>(),
        [(Some(10), Some(0))],
        "the refused put past the depth sent nothing"
    );
    assert_eq!(
        counter.load(Ordering::Relaxed),
        2,
        "nor took a number, where the failed send's sample keeps the one it took"
    );
    memory.let_go();
    assert_eq!(lent.len(), 0);
}

/// What a keep was handed, sample by sample: its time word and its number.
#[derive(Default)]
struct KeptStamps(Mutex<Vec<(u64, Option<u32>)>>);

impl SampleKeep for KeptStamps {
    fn check_room(&self, _body: &SampleBody<'_>) -> Result<CacheRoom, PublishError> {
        Ok(CacheRoom::unreserved())
    }

    fn withdraw(&self, room: CacheRoom) {
        drop(room);
    }

    fn keep(
        &self,
        room: CacheRoom,
        _body: &SampleBody<'_>,
        source_info: Option<SourceRef<'_>>,
        timestamp: &TimestampHint,
    ) {
        drop(room);
        self.0
            .lock()
            .unwrap()
            .push((timestamp.time, source_info.map(|source| source.sn())));
    }
}

/// A put's kept record carries the stamps its wire carries, and is made before the host sends: a
/// subscriber that asks for a sample as soon as it learns of its number finds it kept. Turned red
/// by a keep that stamps for itself, or one after the send.
#[test]
fn a_puts_kept_record_carries_the_stamps_the_wire_carried() {
    let counter = AtomicU32::new(5);
    let keep = KeptStamps::default();
    let sent = Sent::default();
    let put = |time: u64| {
        publish_sample(
            &OnePut {
                keyexpr: "demo/kept",
                payload: SamplePayload::Bytes(b"x"),
                options: AdvancedPutOptions::default(),
                kind: SampleKind::Put,
            },
            SampleStamps {
                zid: &[0x01],
                eid: 7,
                counter: Some(&counter),
                order: NumberOrder::default(),
            },
            Some(&keep),
            || Ok(time),
            &mut PublishOptions::put(),
            |options| {
                assert_eq!(
                    keep.0.lock().unwrap().last().map(|kept| kept.0),
                    Some(time),
                    "kept before it is sent"
                );
                sent.send(b"x", options.clone())
            },
        )
    };
    assert_eq!(put(42), Ok(1));
    assert_eq!(put(99), Ok(1));
    let wire: Vec<(u64, Option<u32>)> = sent
        .all()
        .iter()
        .map(|sample| (sample.2.expect("every put is stamped"), sample.3))
        .collect();
    assert_eq!(wire, [(42, Some(5)), (99, Some(6))]);
    assert_eq!(
        *keep.0.lock().unwrap(),
        wire,
        "the cache keeps what the wire carries"
    );
}

/// A cache in lent bytes that refuses new samples refuses one longer than they hold before the
/// sample takes a time or a number, and nothing is sent; one that lets its oldest go sends it
/// unkept, numbered, as both upstreams' caches do. A sample they hold is sent and kept. A lent
/// attachment and schema take bytes as the payload does. Turned red by a room check after the
/// send, one that leaves the lent parts out of the sample's length, or one policy for both.
#[cfg(any(feature = "number-after-time", not(feature = "number-before-time")))]
#[test]
fn a_sample_past_a_caches_bytes_is_refused_or_sent_unkept_as_its_policy_says() {
    use crate::advanced_cache::Overflow;
    static LONG: [u8; 1100] = [0; 1100];
    static SIDE: [u8; 1000] = [7; 1000];
    for overflow in [Overflow::RefuseNew, Overflow::EvictOldest] {
        let len = crate::advanced_cache::lent_span_bytes(1, 100).expect("a size");
        let mut words = vec![0u64; len.div_ceil(8)];
        let span = core::ptr::NonNull::from(&mut words[..]).cast::<u8>();
        let span = core::ptr::NonNull::slice_from_raw_parts(span, len);
        // SAFETY: `words` outlives the memory, which nothing else touches.
        let memory = unsafe { crate::advanced_cache::CacheMemory::lent(span) }.expect("an arena");
        let lent = cache_in(&memory, CacheConfig::default(), overflow);
        let counter = AtomicU32::new(0);
        let sent = Sent::default();
        let put = |payload: &'static [u8], options: AdvancedPutOptions<'static>| {
            publish_sample(
                &OnePut {
                    keyexpr: "demo/lent",
                    payload: SamplePayload::Bytes(payload),
                    options,
                    kind: SampleKind::Put,
                },
                SampleStamps {
                    zid: &[0x01],
                    eid: 7,
                    counter: Some(&counter),
                    order: NumberOrder::AfterTime,
                },
                Some(&lent),
                || Ok(10),
                &mut PublishOptions::put(),
                |options| sent.send(payload, options.clone()),
            )
        };
        let long = put(&LONG, AdvancedPutOptions::default());
        let side = put(
            b"x",
            AdvancedPutOptions::default()
                .with_attachment_lent(&SIDE)
                .with_encoding_ref(EncodingRef {
                    packed_id: 3,
                    schema: Some(b"text/plain"),
                }),
        );
        let unkept = if overflow == Overflow::RefuseNew {
            assert_eq!(long, Err(PublishError::ExceedsCacheRoom));
            assert_eq!(
                side,
                Err(PublishError::ExceedsCacheRoom),
                "the lent attachment counts"
            );
            0
        } else {
            assert_eq!((long, side), (Ok(LONG.len()), Ok(1)));
            2
        };
        assert_eq!(sent.all().len(), unkept as usize, "{overflow:?}");
        assert_eq!(lent.len(), 0, "{overflow:?}: neither is kept");
        assert_eq!(put(&LONG[..100], AdvancedPutOptions::default()), Ok(100));
        assert_eq!(sent.all().last().map(|s| s.3), Some(Some(unkept)));
        assert_eq!(lent.len(), 1);
    }
}

/// What a test's beacon was sent: the key, the payload and the arm.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[derive(Default)]
struct Beacons(Mutex<Vec<(String, Vec<u8>, bool)>>, AtomicBool);

#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
impl Beacons {
    fn record(&self, keyexpr: &str, payload: &[u8], sporadic: bool) -> bool {
        self.0
            .lock()
            .unwrap()
            .push((keyexpr.to_owned(), payload.to_vec(), sporadic));
        !self.1.load(Ordering::Relaxed)
    }

    #[cfg(any(feature = "number-after-time", not(feature = "number-before-time")))]
    fn all(&self) -> Vec<(String, Vec<u8>, bool)> {
        self.0.lock().unwrap().clone()
    }
}

/// The job's tick is the beacon's whole decision: a periodic beacon says the last number every
/// period, a sporadic one only when it moved, and neither says anything before a first sample. The
/// tick answers `false` once its host let go of what the beacon is sent on, which is how a job that
/// outlives the publisher is told to stop. Turned red by a sporadic beacon repeated unmoved, or a
/// tick that holds the beacon strongly.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[cfg(any(feature = "number-after-time", not(feature = "number-before-time")))]
#[test]
fn the_tick_is_the_beacons_decision_and_ends_with_its_holder() {
    let declare = |sporadic: bool| {
        let config = MissDetectionConfig::default();
        let config = if sporadic {
            config.sporadic_heartbeat(Duration::from_secs(1))
        } else {
            config.heartbeat(Duration::from_secs(1))
        };
        block_on(
            "demo/beacon",
            AdvancedPublisherOptions {
                sample_miss_detection: config,
                ..plain()
            },
            None,
        )
    };
    let hlc = NodeHlc::disabled();
    let sent = Sent::default();
    let put = |block: &PublisherBlock| {
        block
            .put_with(
                hlc.view(),
                b"x",
                AdvancedPutOptions::default(),
                |payload, options| sent.send(payload, options),
            )
            .expect("a put is accepted");
    };

    let block = declare(false);
    let beacons = Arc::new(Beacons::default());
    let (period, tick) = block
        .beacon_tick(&beacons, Beacons::record)
        .expect("a heartbeat was asked for");
    assert_eq!(period, Duration::from_secs(1));
    assert!(tick());
    assert!(beacons.all().is_empty(), "nothing published, nothing said");
    put(&block);
    put(&block);
    assert!(tick());
    assert!(tick());
    let said = beacons.all();
    assert_eq!(said.len(), 2, "a periodic beacon repeats every tick");
    assert!(said.iter().all(|b| b.1 == 1u32.to_le_bytes() && !b.2));
    assert!(said[0].0.starts_with("demo/beacon/@adv/pub/"));
    drop(beacons);
    assert!(!tick(), "a tick after its holder let go answers false");

    let block = declare(true);
    let beacons = Arc::new(Beacons::default());
    let (_, tick) = block
        .beacon_tick(&beacons, Beacons::record)
        .expect("a heartbeat was asked for");
    put(&block);
    assert!(tick());
    assert!(tick());
    assert_eq!(beacons.all().len(), 1, "an unmoved number is not repeated");
    put(&block);
    assert!(tick());
    assert_eq!(beacons.all().len(), 2, "a moved one is announced");
    assert!(beacons.all()[1].2, "on the sporadic arm");
    // A link had no room for the next: it is said again until it had, and then no more.
    beacons.1.store(true, Ordering::Relaxed);
    put(&block);
    assert!(tick());
    assert!(tick());
    assert_eq!(beacons.all().len(), 4, "one no link took is said again");
    beacons.1.store(false, Ordering::Relaxed);
    assert!(tick());
    assert!(tick());
    let said = beacons.all();
    assert_eq!(said.len(), 5, "and once it was taken, no more");
    assert!(said[2..].iter().all(|b| b.1 == 2u32.to_le_bytes()));
}

/// A sporadic beacon a link did not take is due until every link took one of the same number: a number
/// that moved meanwhile was told to the links it was owed alone, so it is due to the others. Turned red
/// by a beacon counted as sent as it is made, or by one that paid what was owed counted as told to all.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[test]
fn a_beacon_counts_as_sent_once_every_link_took_one_of_its_number() {
    let told = BeaconTold::new(true);
    assert!(told.is_due(3));
    told.told(3, false);
    assert!(told.is_due(3), "a link had no room for it");
    told.told(3, true);
    assert!(!told.is_due(3), "it was paid");
    told.told(4, false);
    told.told(5, true);
    assert!(told.is_due(5), "those that took the fourth had no fifth");
    told.told(5, true);
    assert!(!told.is_due(5));
}

/// A publisher asked for no heartbeat has no job; one asked for a period under a millisecond gets
/// one of a millisecond, on which a job cannot spin. Turned red by a period taken as given.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn no_heartbeat_is_no_job_and_a_period_is_at_least_a_millisecond() {
    let beacons = Arc::new(Beacons::default());
    let none = block_on("demo/none", plain(), None);
    assert!(none.beacon_tick(&beacons, Beacons::record).is_none());
    let fast = block_on(
        "demo/fast",
        AdvancedPublisherOptions {
            sample_miss_detection: MissDetectionConfig::default()
                .heartbeat(Duration::from_micros(10)),
            ..plain()
        },
        None,
    );
    let (period, _) = fast
        .beacon_tick(&beacons, Beacons::record)
        .expect("a heartbeat was asked for");
    assert_eq!(period, Duration::from_millis(1));
}

/// An on-demand beacon says the last number on the `@adv` key once a sample was numbered, and
/// nothing before or from a publisher that numbers none. Turned red by a beacon of the next number.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[cfg(any(feature = "number-after-time", not(feature = "number-before-time")))]
#[test]
fn an_on_demand_beacon_says_the_last_number() {
    let hlc = NodeHlc::disabled();
    let sent = Sent::default();
    let block = block_on("demo/once", plain(), None);
    let beacons = Beacons::default();
    assert!(!block.emit_heartbeat_once(|k, p, s| {
        beacons.record(k, p, s);
    }));
    block
        .put_with(
            hlc.view(),
            b"x",
            AdvancedPutOptions::default(),
            |payload, options| sent.send(payload, options),
        )
        .expect("a put is accepted");
    assert!(block.emit_heartbeat_once(|k, p, s| {
        beacons.record(k, p, s);
    }));
    let said = beacons.all();
    assert_eq!(said.len(), 1);
    let plan = PublisherPlan::check("demo/once", plain(), SessionZid::from([0x01]), true)
        .expect("accepted");
    assert_eq!(said[0].0, plan.adv_keyexpr(7));
    assert_eq!(said[0].1, 0u32.to_le_bytes());

    let unnumbered = block_on(
        "demo/once",
        AdvancedPublisherOptions {
            sequencing: Sequencing::None,
            ..plain()
        },
        None,
    );
    assert!(!unnumbered.emit_heartbeat_once(|k, p, s| {
        beacons.record(k, p, s);
    }));
}

/// R311y93 (review V1) — the sporadic-heartbeat emit gate. Non-sporadic emits
/// every tick regardless of sn movement; sporadic emits only when the put-count
/// advanced past `last_emitted`, so a stalled publisher (sn unchanged) stops
/// re-beaconing. Previously this decision was only compiled inside the spawn
/// loop, never asserted.
/// R2558 — the beacon's congestion asymmetry, as a PAIR so the asymmetry
/// itself is what is asserted rather than one arm's value.
///
/// Upstream blocks on the SPORADIC arm only — that
/// `.congestion_control(CongestionControl::Block)` occurs exactly once in
/// its advanced publisher and it is on that side. A test that pinned just
/// the sporadic arm would pass equally on a build that blocked BOTH, which
/// would be a different (and wrong) publisher: the periodic beacon restates
/// the same number every tick, so blocking it buys latency for nothing.
///
/// This asserts the pure decision function both ways. ⚠ WHAT IT DOES NOT
/// REACH, stated rather than implied: it pins the DECISION, not the wiring
/// that carries `sporadic` from the spawn params and from
/// `heartbeat_sporadic` into it. No fixture in this module reads an emitted
/// frame's QoS back, so that hop is currently unwitnessed.
#[cfg(all(feature = "ext-pubsub-sample-miss-detection", feature = "pubsub-qos"))]
#[test]
fn only_the_sporadic_beacon_blocks_under_congestion() {
    use wz_session_core::qos::CongestionControl;

    let sporadic = heartbeat_publish_options(true);
    assert_eq!(
        sporadic
            .qos
            .expect("the sporadic arm names a QoS")
            .congestion(),
        CongestionControl::Block,
        "a sporadic beacon fires only when the sn MOVED, so each emission is \
         the sole carrier of that advance and must not be dropped"
    );

    let periodic = heartbeat_publish_options(false);
    assert!(
        periodic
            .qos
            .map(|q| q.congestion() != CongestionControl::Block)
            .unwrap_or(true),
        "a periodic beacon restates the same sn every tick, so a dropped one \
         is repaired by the next: blocking it is latency for nothing, and \
         upstream does not"
    );
}

/// Each beacon says that it restates, which is what has a link with less room than publishers pass it
/// over for the publisher whose turn it is. Turned red by an arm that leaves the mark out, whose beacons
/// then take the link's place ahead of the others'.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[test]
fn every_beacon_says_that_it_restates() {
    assert!(heartbeat_publish_options(false).restates);
    assert!(heartbeat_publish_options(true).restates);
}

#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[test]
fn should_emit_heartbeat_gates_sporadic_on_advance() {
    // Non-sporadic: always emit (every period), even at an unchanged sn.
    assert!(should_emit_heartbeat(false, 0, 0));
    assert!(should_emit_heartbeat(false, 5, 5));
    assert!(should_emit_heartbeat(false, 3, 7));
    // Sporadic: emit only when sn advanced past last_emitted.
    assert!(should_emit_heartbeat(true, 5, 3), "advanced -> emit");
    assert!(!should_emit_heartbeat(true, 3, 3), "unchanged -> skip");
    assert!(!should_emit_heartbeat(true, 2, 3), "behind -> skip");
    assert!(
        !should_emit_heartbeat(true, 0, 0),
        "nothing published -> skip"
    );
}

/// A beacon's payload is the last number taken, in the bytes the serializer writes for a `u32`,
/// and none before the first sample. Turned red by a payload that says the next number instead of
/// the last, or that differs from `z_serialize::<u32>`.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[test]
fn a_heartbeat_payload_is_the_last_number_as_the_serializer_writes_it() {
    assert_eq!(heartbeat_payload(0), None, "nothing published");
    for next in [1u32, 2, 0x4001, u32::MAX] {
        assert_eq!(
            heartbeat_payload(next).map(|payload| payload.to_vec()),
            Some(
                wz_session_core::serde_codec::z_serialize::<u32>(&(next - 1))
                    .expect("a test runs under no serialization quota")
            ),
            "the counter at {next}"
        );
    }
}

/// [`heartbeat_due`] of a publisher whose links all took the beacon made for `last`, 0 for none.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
fn due(
    contract: crate::advanced_contract::AdvancedContract,
    sporadic: bool,
    next: u32,
    last: u32,
) -> Option<[u8; 4]> {
    let told = BeaconTold::new(sporadic);
    told.told(last, true);
    heartbeat_due(contract, &told, next)
}

/// One run's beacon under zenoh's rule: periodic every run once a sample was published, sporadic
/// only when the counter moved past the last beacon. Turned red by the sporadic test read the
/// other way, or a beacon before the first sample.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[cfg(any(feature = "contract-zenoh", not(feature = "contract-zenoh-pico")))]
#[test]
fn a_heartbeat_is_due_as_the_mode_and_the_counter_say() {
    use crate::advanced_contract::AdvancedContract::Zenoh;
    assert_eq!(due(Zenoh, false, 0, 0), None, "nothing published");
    assert_eq!(due(Zenoh, true, 0, 0), None, "nothing published");
    assert_eq!(due(Zenoh, false, 3, 3), Some(2u32.to_le_bytes()));
    assert_eq!(due(Zenoh, true, 3, 0), Some(2u32.to_le_bytes()));
    assert_eq!(due(Zenoh, true, 3, 3), None, "the counter did not move");
}

/// One run's beacon under zenoh-pico's rule: a periodic beacon every run, before the first sample
/// too, with the number before the counter's, wrapping; a sporadic one as zenoh's. Turned red by
/// the zenoh-pico arm taking zenoh's payload (no beacon before the first sample).
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
#[cfg(any(feature = "contract-zenoh-pico", not(feature = "contract-zenoh")))]
#[test]
fn a_zenoh_pico_periodic_beacon_runs_before_the_first_sample_with_the_wrapped_number() {
    use crate::advanced_contract::AdvancedContract::ZenohPico;
    assert_eq!(
        due(ZenohPico, false, 0, 0),
        Some(u32::MAX.to_le_bytes()),
        "nothing published: the number before 0"
    );
    assert_eq!(due(ZenohPico, false, 3, 3), Some(2u32.to_le_bytes()));
    assert_eq!(due(ZenohPico, true, 0, 0), None, "nothing published");
    assert_eq!(due(ZenohPico, true, 3, 0), Some(2u32.to_le_bytes()));
    assert_eq!(due(ZenohPico, true, 3, 3), None);
}

/// A node with no clock proposes the wall clock's time for a sample. Turned red by a proposal
/// that refuses the sample, or carries no time, where the node holds no clock.
#[test]
fn a_node_without_a_clock_proposes_the_wall_clocks_time() {
    let proposed = proposed_stamp(NodeHlc::disabled().view()).expect("no clock is no refusal");
    assert!(
        proposed >> 32 > 1_700_000_000,
        "the wall clock's seconds: {}",
        proposed >> 32
    );
    assert_eq!(
        clock_proposal(NodeHlc::disabled().view()),
        Ok(None),
        "which is no proposal of a clock"
    );
}

/// The five publisher knobs reach the publish options, and a
/// DEFAULT config still publishes exactly what it did before they existed.
///
/// Upstream carries these on its advanced-publisher builder
/// (`zenoh-ext/src/advanced_publisher.rs` @ `pub fn allowed_destination(mut self, destination: Locality) -> Self {`
/// and its four siblings) where `AdvancedPublisherOptions` carried four
/// fields and none of them, which the atom's clause (2) called structural.
///
/// THE SECOND ARM IS THE CONTROL AND IT GRADES A CLAIM THIS ROUND MAKES IN
/// PROSE: the new defaults are the publish path's own, so a default-built
/// publisher emits what it emitted before. Asserting the folded options
/// equal a bare `PublishOptions::put()` is what stops that sentence being
/// decoration -- if any default were a second opinion about a wire value,
/// this arm fails rather than the claim quietly being false.
#[test]
fn the_publisher_knobs_reach_the_publish_options_and_default_changes_nothing() {
    // ARM 1: non-default knobs all land.
    let opts = AdvancedPublisherOptions {
        allowed_destination: Locality::SessionLocal,
        reliability: Reliability::BestEffort,
        priority: Priority::InteractiveHigh,
        congestion_control: CongestionControl::Block,
        express: true,
        ..AdvancedPublisherOptions::default()
    };
    let folded = WireQos::from_options(&opts).apply(PublishOptions::put());
    assert_eq!(folded.allowed_destination, Locality::SessionLocal);
    assert_eq!(folded.reliability, Reliability::BestEffort);
    #[cfg(feature = "pubsub-qos")]
    {
        let q = folded.qos.expect("the QoS knobs attach a qos byte");
        assert_eq!(q.priority(), Priority::InteractiveHigh);
        assert!(q.is_express(), "express rides the qos byte");
        assert_eq!(q.raw & (1 << 3), 1 << 3, "Block sets the nodrop bit");
    }

    // ARM 2 (CONTROL): the DEFAULT config folds to a bare put().
    let base = PublishOptions::put();
    let unchanged =
        WireQos::from_options(&AdvancedPublisherOptions::default()).apply(PublishOptions::put());
    assert_eq!(
        unchanged.allowed_destination, base.allowed_destination,
        "a default advanced publisher must not move the locality"
    );
    assert_eq!(
        unchanged.reliability, base.reliability,
        "a default advanced publisher must not move the reliability"
    );
    #[cfg(feature = "pubsub-qos")]
    assert_eq!(
        unchanged.qos.map(|q| q.raw),
        base.qos.map(|q| q.raw),
        "a default advanced publisher must not move the qos byte -- and \
         that includes not ATTACHING one where a bare put() has none, \
         which is the way this could regress silently"
    );
}
