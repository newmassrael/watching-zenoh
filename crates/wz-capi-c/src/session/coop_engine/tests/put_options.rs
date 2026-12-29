// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a put's options state of a sample is read back off the sample: the timestamp and the source
//! identity, and what an advanced publisher's options state. Each is stated on a put a session of the simulated world (`crate::sim_world`) makes to
//! its own subscriber, which hears it inside the call, so what is read is the option's value and
//! nothing of a link's.

#[cfg(feature = "timestamping")]
use super::pair::each_alone;
use super::pair::{alone, on_key, undeclare_subscriber};
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Mutex;

use crate::abi::{
    z_loaned_sample_t, z_moved_bytes_t, z_moved_closure_sample_t, z_owned_bytes_t,
    z_owned_closure_sample_t, z_owned_subscriber_t,
};
use crate::put::{z_put_options_default, z_put_options_t};

const KEY: &str = "wz/coop/put/options";

/// What a sample says of itself, read by the subscriber's call that stands for it.
type Read<T> = unsafe fn(*const z_loaned_sample_t) -> T;

/// How many samples a subscriber was handed, and what the last said, as `read` reads it.
struct Said<T: 'static> {
    read: Read<T>,
    samples: AtomicUsize,
    last: Mutex<Option<T>>,
}

unsafe extern "C" fn note<T: 'static>(
    sample: *const z_loaned_sample_t,
    context: *mut std::ffi::c_void,
) {
    // SAFETY: the context is a leaked `Said` of the test's; the sample is live for the call.
    unsafe {
        let said = &*(context as *const Said<T>);
        let read = (said.read)(sample);
        *said.last.lock().unwrap() = Some(read);
        said.samples.fetch_add(1, SeqCst);
    }
}

/// A subscriber of [`KEY`] on `session` that notes what `read` reads of each sample.
fn noting<T: 'static>(
    session: &z_owned_session_t,
    read: Read<T>,
) -> (z_owned_subscriber_t, &'static Said<T>) {
    let said: &'static Said<T> = Box::leak(Box::new(Said {
        read,
        samples: AtomicUsize::new(0),
        last: Mutex::new(None),
    }));
    let subscriber = on_key(KEY, |ke| {
        // SAFETY: the closure and the subscriber are locals handed on; the context is 'static,
        // and the session and the key stand for the call.
        unsafe {
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(note::<T>),
                None,
                (said as *const Said<T>).cast_mut().cast(),
            );
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::z_declare_subscriber(
                    z_session_loan(session),
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            subscriber
        }
    });
    (subscriber, said)
}

/// A put on [`KEY`] with the options `state` states over the defaults.
fn put_stating(session: &z_owned_session_t, state: impl FnOnce(&mut z_put_options_t)) {
    let mut payload = payload_of(3);
    let put = on_key(KEY, |ke| {
        // SAFETY: the options are a local the default writes whole; the payload is a local moved
        // in, and the session and the key stand for the call.
        unsafe {
            let mut options: z_put_options_t = std::mem::zeroed();
            z_put_options_default(&mut options);
            state(&mut options);
            crate::put::z_put(
                z_session_loan(session),
                ke,
                (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                &mut options,
            )
        }
    });
    assert_eq!(put, Z_OK);
}

/// A timestamp minted on a session names that session, and set on a put it comes back on the sample
/// with both its halves; a put that states none hands a sample that says none, so the timestamp is
/// the caller's and not one the session gives every put. Turned red by an option that is not read,
/// a sample whose stamp is not, or a put stamped though its caller stated nothing.
#[cfg(feature = "timestamping")]
#[test]
fn a_timestamp_set_on_a_put_comes_back_on_the_sample() {
    use crate::timestamp::{
        z_timestamp_id, z_timestamp_new, z_timestamp_ntp64_time, z_timestamp_t,
    };

    /// The two halves of a timestamp.
    unsafe fn halves(stamp: *const z_timestamp_t) -> (u64, [u8; 16]) {
        // SAFETY: the caller's timestamp, live for the call.
        unsafe { (z_timestamp_ntp64_time(stamp), z_timestamp_id(stamp).id) }
    }
    unsafe fn stamp_of(sample: *const z_loaned_sample_t) -> Option<(u64, [u8; 16])> {
        // SAFETY: the sample is live for the call, and its timestamp with it.
        unsafe {
            let stamp = crate::sample::z_sample_timestamp(sample);
            (!stamp.is_null()).then(|| halves(stamp))
        }
    }

    each_alone(|world, session| {
        let (subscriber, said) = noting(&session, stamp_of);
        // SAFETY: the timestamp is a local the call writes; the session is live.
        let (stamp, minted, own) = unsafe {
            let mut stamp: z_timestamp_t = std::mem::zeroed();
            assert_eq!(z_timestamp_new(&mut stamp, z_session_loan(&*session)), Z_OK);
            let minted = halves(&stamp);
            let own = crate::zid::z_info_zid(z_session_loan(&*session)).id;
            (stamp, minted, own)
        };
        assert_eq!(
            minted.1, own,
            "a timestamp names the session that minted it"
        );
        assert_ne!(own, [0; 16]);

        put_stating(&session, |options| {
            assert!(options.timestamp.is_null(), "a put is unstamped by default");
            options.timestamp = std::ptr::from_ref(&stamp).cast();
        });
        assert_eq!(*said.last.lock().unwrap(), Some(Some(minted)));
        put_stating(&session, |_| {});
        assert_eq!(*said.last.lock().unwrap(), Some(None), "an unstamped put");
        assert_eq!(said.samples.load(SeqCst), 2);
        undeclare_subscriber(subscriber);
        world.end([session]);
    });
}

/// A source identity set on a put comes back on the sample, whole, and the caller's value stands
/// after the call, which borrows it; a put that states none hands a sample that says none. The
/// identity is one no session would mint for itself, so that it arrived and that it was sent are
/// told apart. Turned red by an option that is not read, one the put takes from its caller, or a
/// session that names itself where the caller named nobody.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[test]
fn a_source_identity_set_on_a_put_comes_back_on_the_sample() {
    use crate::entity::z_entity_global_id_t;
    use crate::source_info::{
        z_source_info_id, z_source_info_new, z_source_info_sn, z_source_info_t,
    };
    use crate::zid::z_id_t;

    /// What an identity says: the session, the entity and the sequence number.
    type Identity = ([u8; 16], u32, u32);
    unsafe fn identity(info: *const z_source_info_t) -> Identity {
        // SAFETY: the caller's identity, live for the call.
        unsafe {
            let id = z_source_info_id(info);
            (id.zid.id, id.eid, z_source_info_sn(info))
        }
    }
    unsafe fn source_of(sample: *const z_loaned_sample_t) -> Option<Identity> {
        // SAFETY: the sample is live for the call, and its source identity with it.
        unsafe {
            let info = crate::sample::z_sample_source_info(sample);
            (!info.is_null()).then(|| identity(info))
        }
    }

    let zid: [u8; 16] = std::array::from_fn(|at| 0xC1 + at as u8);
    let stated: Identity = (zid, 0x7070, 4242);
    let id = z_entity_global_id_t {
        zid: z_id_t { id: zid },
        eid: stated.1,
    };
    // SAFETY: the identifier is a live local.
    let info = unsafe { z_source_info_new(&id, stated.2) };

    let (world, session) = alone();
    let (subscriber, said) = noting(&session, source_of);
    put_stating(&session, |options| options.source_info = &info);
    // SAFETY: the identity is the test's own.
    assert_eq!(unsafe { identity(&info) }, stated, "the put borrowed it");
    assert_eq!(*said.last.lock().unwrap(), Some(Some(stated)));
    put_stating(&session, |_| {});
    assert_eq!(*said.last.lock().unwrap(), Some(None), "a put of no source");
    assert_eq!(said.samples.load(SeqCst), 2);
    undeclare_subscriber(subscriber);
    world.end([session]);
}

/// The label of a sample's encoding.
#[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
unsafe fn label_of(sample: *const z_loaned_sample_t) -> String {
    use crate::string::{z_string_data, z_string_drop, z_string_len, z_string_loan};
    // SAFETY: the sample is live for the call, and what it lends with it; the text is a local.
    unsafe {
        let mut text: crate::abi::z_owned_string_t = std::mem::zeroed();
        crate::encoding::z_encoding_to_string(crate::sample::z_sample_encoding(sample), &mut text);
        let lent = z_string_loan(&text);
        let label = std::slice::from_raw_parts(z_string_data(lent).cast(), z_string_len(lent));
        let label = String::from_utf8(label.to_vec()).expect("a label is text");
        z_string_drop((&raw mut text).cast());
        label
    }
}

/// What an advanced publisher's declaration states, its encoding, its priority, its congestion
/// control, its express flag and its reliability, goes out with each of its puts and, but for the
/// encoding, each of its deletes; a put that states an encoding carries its own. Turned red by a
/// field of the declaration that is not read, or an encoding laid over a put's.
#[cfg(all(feature = "advanced", not(feature = "zenoh-c-no-unstable-api")))]
#[test]
fn what_an_advanced_publisher_is_declared_with_goes_out_with_each_sample() {
    use crate::abi::{z_owned_encoding_t, Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT};
    use crate::advanced::{
        ze_advanced_publisher_delete, ze_advanced_publisher_loan,
        ze_advanced_publisher_options_default, ze_advanced_publisher_options_t,
        ze_advanced_publisher_put, ze_advanced_publisher_put_options_default,
        ze_advanced_publisher_put_options_t, ze_declare_advanced_publisher,
        ze_owned_advanced_publisher_t, ze_undeclare_advanced_publisher,
    };
    use crate::encoding::z_encoding_from_str;
    use crate::publisher::{
        Z_CONGESTION_CONTROL_BLOCK, Z_PRIORITY_REAL_TIME, Z_RELIABILITY_BEST_EFFORT,
    };
    use crate::sample::{
        z_sample_congestion_control, z_sample_express, z_sample_kind, z_sample_priority,
        z_sample_reliability,
    };

    /// A sample's encoding's label, and its kind, priority, congestion control, reliability and
    /// express flag.
    type Stated = (String, [std::ffi::c_int; 4], bool);

    unsafe fn stated(sample: *const z_loaned_sample_t) -> Stated {
        // SAFETY: the sample is live for the call.
        unsafe {
            (
                label_of(sample),
                [
                    z_sample_kind(sample),
                    z_sample_priority(sample),
                    z_sample_congestion_control(sample),
                    z_sample_reliability(sample),
                ],
                z_sample_express(sample),
            )
        }
    }
    let levels_of = |kind| {
        [
            kind,
            Z_PRIORITY_REAL_TIME,
            Z_CONGESTION_CONTROL_BLOCK,
            Z_RELIABILITY_BEST_EFFORT,
        ]
    };

    let (world, session) = alone();
    let (subscriber, said) = noting(&session, stated);
    let heard = || said.last.lock().unwrap().take().expect("a sample");
    // SAFETY: every handle and every option is a local of the test's, live for its calls.
    unsafe {
        let encoding_of = |label: &std::ffi::CStr| {
            let mut encoding: z_owned_encoding_t = std::mem::zeroed();
            assert_eq!(z_encoding_from_str(&mut encoding, label.as_ptr()), Z_OK);
            encoding
        };
        let mut encoding = encoding_of(c"text/plain");
        let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut options);
        let plain = &mut options.publisher_options;
        plain.encoding = (&raw mut encoding).cast();
        plain.priority = Z_PRIORITY_REAL_TIME;
        plain.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
        plain.is_express = true;
        plain.reliability = Z_RELIABILITY_BEST_EFFORT;
        let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
        let declared = on_key(KEY, |ke| {
            ze_declare_advanced_publisher(
                z_session_loan(&*session),
                &mut publisher,
                ke,
                &mut options,
            )
        });
        assert_eq!(declared, Z_OK);
        let lent = ze_advanced_publisher_loan(&publisher);
        let put = |options: *mut ze_advanced_publisher_put_options_t| {
            let mut payload = payload_of(3);
            ze_advanced_publisher_put(lent, (&raw mut payload).cast(), options)
        };

        assert_eq!(put(std::ptr::null_mut()), Z_OK);
        let put_levels = levels_of(Z_SAMPLE_KIND_PUT);
        assert_eq!(heard(), ("text/plain".to_owned(), put_levels, true));

        let mut own = encoding_of(c"text/json");
        let mut own_options: ze_advanced_publisher_put_options_t = std::mem::zeroed();
        ze_advanced_publisher_put_options_default(&mut own_options);
        own_options.put_options.encoding = (&raw mut own).cast();
        assert_eq!(put(&mut own_options), Z_OK);
        assert_eq!(heard(), ("text/json".to_owned(), put_levels, true));

        assert_eq!(put(std::ptr::null_mut()), Z_OK);
        assert_eq!(
            heard(),
            ("text/plain".to_owned(), put_levels, true),
            "a put's own encoding is that put's alone"
        );

        assert_eq!(
            ze_advanced_publisher_delete(lent, std::ptr::null_mut()),
            Z_OK
        );
        let (_, levels, express) = heard();
        assert_eq!((levels, express), (levels_of(Z_SAMPLE_KIND_DELETE), true));
        assert_eq!(
            ze_undeclare_advanced_publisher((&raw mut publisher).cast()),
            Z_OK
        );
    }
    undeclare_subscriber(subscriber);
    world.end([session]);
}

/// A put that states the default encoding is sent with it over its publisher's own, and one that
/// states none is sent with the publisher's: the options' second put is one that states none, the
/// first having taken what they pointed at. Turned red by a moved default read as nothing stated,
/// or by options that still point at the encoding a put took of them.
#[test]
fn a_default_encoding_a_put_states_goes_over_its_publishers() {
    use crate::abi::{
        z_moved_encoding_t, z_moved_publisher_t, z_owned_encoding_t, z_owned_publisher_t,
    };
    use crate::encoding::{encoding_label, z_encoding_from_str};
    use crate::publisher::{
        z_declare_publisher, z_publisher_loan, z_publisher_options_default, z_publisher_options_t,
        z_publisher_put, z_publisher_put_options_default, z_publisher_put_options_t,
        z_undeclare_publisher,
    };

    unsafe fn label_of(sample: *const z_loaned_sample_t) -> Option<String> {
        // SAFETY: the sample is live for the call, and its encoding with it.
        unsafe { encoding_label(crate::sample::z_sample_encoding(sample)) }
    }

    let (world, session) = alone();
    let (subscriber, said) = noting(&session, label_of);
    // SAFETY: every handle and every option is a local of the test's, live for its calls.
    unsafe {
        let mut own: z_owned_encoding_t = std::mem::zeroed();
        assert_eq!(z_encoding_from_str(&mut own, c"text/plain".as_ptr()), Z_OK);
        let mut declared: z_publisher_options_t = std::mem::zeroed();
        z_publisher_options_default(&mut declared);
        declared.encoding = (&mut own as *mut z_owned_encoding_t).cast::<z_moved_encoding_t>();
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        let made = on_key(KEY, |ke| {
            z_declare_publisher(z_session_loan(&*session), &mut publisher, ke, &mut declared)
        });
        assert_eq!(made, Z_OK);

        let mut stated: z_owned_encoding_t = std::mem::zeroed();
        let mut options: z_publisher_put_options_t = std::mem::zeroed();
        z_publisher_put_options_default(&mut options);
        options.encoding = (&mut stated as *mut z_owned_encoding_t).cast::<z_moved_encoding_t>();
        for sent_with in ["zenoh/bytes", "text/plain"] {
            let mut payload = payload_of(3);
            let put = z_publisher_put(
                z_publisher_loan(&publisher),
                (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                &mut options,
            );
            assert_eq!(put, Z_OK);
            assert!(options.encoding.is_null(), "the put took it of its options");
            let heard = said.last.lock().unwrap().take().expect("a sample");
            assert_eq!(heard.as_deref(), Some(sent_with));
        }
        assert_eq!(
            z_undeclare_publisher(
                (&mut publisher as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>()
            ),
            Z_OK
        );
    }
    undeclare_subscriber(subscriber);
    world.end([session]);
}

/// What an advanced publisher's program states of a put, its encoding, its attachment and its
/// timestamp, comes back on the sample, and what it moved in is taken; the timestamp of a delete
/// comes back on the delete. A put and a delete that state nothing go out with the publisher's own
/// stamp and nothing else, and a put on no publisher takes what it was moved all the same. Turned
/// red by a door that drops one of the options, or one that leaves the encoding it was moved with
/// its caller.
#[cfg(all(
    feature = "advanced",
    feature = "timestamping",
    not(feature = "zenoh-c-no-unstable-api")
))]
#[test]
fn what_an_advanced_publication_states_comes_back_on_the_sample() {
    use crate::abi::{
        z_moved_encoding_t, z_owned_encoding_t, z_sample_kind_t, Z_SAMPLE_KIND_DELETE,
        Z_SAMPLE_KIND_PUT,
    };
    use crate::advanced::{
        ze_advanced_publisher_delete, ze_advanced_publisher_delete_options_default,
        ze_advanced_publisher_delete_options_t, ze_advanced_publisher_loan,
        ze_advanced_publisher_put, ze_advanced_publisher_put_options_default,
        ze_advanced_publisher_put_options_t, ze_declare_advanced_publisher,
        ze_loaned_advanced_publisher_t, ze_moved_advanced_publisher_t,
        ze_owned_advanced_publisher_t, ze_undeclare_advanced_publisher,
    };
    use crate::encoding::{z_encoding_from_str, z_internal_encoding_check};
    use crate::result::Z_ENULL;
    use crate::sample::{z_sample_attachment, z_sample_kind, z_sample_timestamp};
    use crate::timestamp::{z_timestamp_new, z_timestamp_ntp64_time, z_timestamp_t};

    /// A sample's kind, its encoding's label, its attachment's length and its timestamp's time.
    type Stated = (z_sample_kind_t, String, Option<usize>, Option<u64>);

    unsafe fn stated(sample: *const z_loaned_sample_t) -> Stated {
        // SAFETY: the sample is live for the call, and what it lends with it.
        unsafe {
            let attachment = z_sample_attachment(sample);
            let stamp = z_sample_timestamp(sample);
            (
                z_sample_kind(sample),
                label_of(sample),
                (!attachment.is_null()).then(|| crate::bytes::z_bytes_len(attachment)),
                (!stamp.is_null()).then(|| z_timestamp_ntp64_time(stamp)),
            )
        }
    }

    /// A put through `publisher` that states all three, the encoding it was moved gone after it.
    unsafe fn put_stating_all(
        publisher: *const ze_loaned_advanced_publisher_t,
        stamp: &z_timestamp_t,
    ) -> ZResult {
        // SAFETY: the options are a local the default writes whole, and what they point at stands
        // for the call.
        unsafe {
            let mut encoding: z_owned_encoding_t = std::mem::zeroed();
            assert_eq!(
                z_encoding_from_str(&mut encoding, c"text/plain".as_ptr()),
                Z_OK
            );
            let mut attachment = payload_of(5);
            let mut payload = payload_of(3);
            let mut options: ze_advanced_publisher_put_options_t = std::mem::zeroed();
            ze_advanced_publisher_put_options_default(&mut options);
            options.put_options.encoding =
                (&mut encoding as *mut z_owned_encoding_t).cast::<z_moved_encoding_t>();
            options.put_options.attachment =
                (&mut attachment as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>();
            options.put_options.timestamp = std::ptr::from_ref(stamp).cast();
            let answered = ze_advanced_publisher_put(
                publisher,
                (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                &mut options,
            );
            assert!(
                !z_internal_encoding_check(&encoding),
                "the put took the encoding"
            );
            answered
        }
    }

    each_alone(|world, session| {
        let (subscriber, said) = noting(&session, stated);
        let heard = || said.last.lock().unwrap().take().expect("a sample");
        // SAFETY: every handle and every option is a local of the test's, live for its calls.
        unsafe {
            let mut stamp: z_timestamp_t = std::mem::zeroed();
            assert_eq!(z_timestamp_new(&mut stamp, z_session_loan(&*session)), Z_OK);
            let time = z_timestamp_ntp64_time(&stamp);
            let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
            let declared = on_key(KEY, |ke| {
                ze_declare_advanced_publisher(
                    z_session_loan(&*session),
                    &mut publisher,
                    ke,
                    std::ptr::null_mut(),
                )
            });
            assert_eq!(declared, Z_OK);
            let lent = ze_advanced_publisher_loan(&publisher);

            assert_eq!(put_stating_all(lent, &stamp), Z_OK);
            assert_eq!(
                heard(),
                (
                    Z_SAMPLE_KIND_PUT,
                    "text/plain".to_owned(),
                    Some(5),
                    Some(time)
                )
            );
            let mut payload = payload_of(3);
            assert_eq!(
                ze_advanced_publisher_put(
                    lent,
                    (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            let (kind, label, attachment, own) = heard();
            assert_eq!(
                (kind, label.as_str(), attachment),
                (Z_SAMPLE_KIND_PUT, "zenoh/bytes", None),
                "a put that states nothing"
            );
            assert!(own.is_some_and(|own| own != time), "the publisher's stamp");

            let mut options: ze_advanced_publisher_delete_options_t = std::mem::zeroed();
            ze_advanced_publisher_delete_options_default(&mut options);
            assert!(
                options.timestamp.is_null(),
                "a delete is unstamped by default"
            );
            options.timestamp = std::ptr::from_ref(&stamp).cast();
            assert_eq!(ze_advanced_publisher_delete(lent, &mut options), Z_OK);
            let (kind, _, attachment, at) = heard();
            assert_eq!(
                (kind, attachment, at),
                (Z_SAMPLE_KIND_DELETE, None, Some(time))
            );
            assert_eq!(
                ze_advanced_publisher_delete(lent, std::ptr::null_mut()),
                Z_OK
            );
            let (kind, _, attachment, last) = heard();
            assert_eq!(
                (kind, attachment),
                (Z_SAMPLE_KIND_DELETE, None),
                "a delete that states nothing"
            );
            assert!(
                last.is_some_and(|last| last != time) && last != own,
                "the publisher's next stamp"
            );

            assert_eq!(put_stating_all(std::ptr::null(), &stamp), Z_ENULL);
            assert_eq!(said.samples.load(SeqCst), 4);
            assert_eq!(
                ze_undeclare_advanced_publisher(
                    (&mut publisher as *mut ze_owned_advanced_publisher_t)
                        .cast::<ze_moved_advanced_publisher_t>()
                ),
                Z_OK
            );
        }
        undeclare_subscriber(subscriber);
        world.end([session]);
    });
}
