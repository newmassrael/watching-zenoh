// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Whose clock a sample is stamped by, between two sessions of this library that meet in the
//! simulated world (`crate::sim_world`).

use super::pair::{
    met, on_key, publisher_of, undeclare_publisher, undeclare_subscriber, Sender, Via,
};
use super::*;

use crate::abi::{z_moved_closure_sample_t, z_owned_closure_sample_t, z_owned_subscriber_t};
use crate::timestamp::z_timestamp_t;

const ON: &str = "wz/coop/stamped";

/// The timestamp each sample a subscriber was handed carried.
type Stamps = std::sync::Mutex<Vec<Option<z_timestamp_t>>>;

unsafe extern "C" fn hear_stamp(
    sample: *const crate::abi::z_loaned_sample_t,
    context: *mut std::ffi::c_void,
) {
    // SAFETY: the context is a leaked `Stamps` of the test's; the sample is the door's, live for
    // this call, and so is the timestamp it lends.
    unsafe {
        let stamp = crate::sample::z_sample_timestamp(sample).as_ref().copied();
        (*(context as *const Stamps)).lock().unwrap().push(stamp);
    }
}

/// A subscriber of [`ON`] on `session` whose samples' timestamps `stamps` keeps.
fn subscriber_of(session: &z_owned_session_t, stamps: &'static Stamps) -> z_owned_subscriber_t {
    on_key(ON, |ke| {
        // SAFETY: the closure and the subscriber are locals handed on; the context is 'static, and
        // the session and the key stand for the call.
        unsafe {
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(hear_stamp),
                None,
                (stamps as *const Stamps).cast_mut().cast(),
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
    })
}

/// A session whose config enables timestamping for its role stamps its own puts off its node clock,
/// with its own id, and `z_timestamp_new` reads the same clock: the time it gives is after the one
/// the put carried. It stamps a bare put it receives too, with its own id; the CONTROL is the
/// client, whose role zenoh's default map does not enable, and whose put therefore reaches the peer
/// bare. Turned red by an open that drops the document's roles, a put that leaves its time to no
/// one, a received put handed on bare, or a `z_timestamp_new` that reads the system time beside the
/// clock.
#[test]
fn a_stamping_role_stamps_its_puts_and_its_new_timestamps_off_one_clock() {
    let stamping = ("timestamping", "{ enabled: { peer: true } }".to_owned());
    let (world, peer, client) = met(&[stamping], &[]);
    // SAFETY: a live session of the test's.
    let peer_zid = unsafe { crate::zid::z_info_zid(z_session_loan(&*peer)) }.id;
    // The one stamp the subscriber on `to` hears of one put `from` makes.
    let carried = |from: &z_owned_session_t, to: &z_owned_session_t| {
        let stamps: &'static Stamps = Box::leak(Box::default());
        let subscriber = subscriber_of(to, stamps);
        world.turns_to_rest();
        let sender = Sender::new(from, Via::SessionPut, ON);
        sender.put(3);
        world.turns_to_rest();
        sender.end();
        undeclare_subscriber(subscriber);
        world.turns_to_rest();
        let heard = core::mem::take(&mut *stamps.lock().unwrap());
        let [Some(stamp)] = heard[..] else {
            panic!("one sample, stamped: {} heard", heard.len());
        };
        stamp
    };

    let put = carried(&peer, &client);
    assert_eq!(put._id, peer_zid, "stamped with the peer's own id");
    let mut minted = z_timestamp_t::empty();
    // SAFETY: a local the door writes, and a live session.
    let code = unsafe { crate::timestamp::z_timestamp_new(&mut minted, z_session_loan(&*peer)) };
    assert_eq!(code, Z_OK);
    assert_eq!(minted._id, peer_zid);
    assert!(
        minted._time > put._time,
        "one clock: the put's {} before the new {}",
        put._time,
        minted._time
    );

    // The client's role stamps nothing, so its put leaves bare, and the peer, whose role stamps,
    // stamps it as it receives it, as zenoh's node treats a Put it routes.
    let received = carried(&client, &peer);
    assert_eq!(
        received._id, peer_zid,
        "CONTROL: stamped with the receiver's id, the client's role stamping nothing"
    );
    world.end([client, peer]);
}

/// A put and a delete that state a time of their own, on a publisher of a session whose
/// `entity-timestamp-opt-in` is `on`, are answered `Z_EUNAVAILABLE` and reach nobody: zenoh-c has
/// no publisher declared to stamp. The CONTROLS are the publisher's put that states no time and the
/// session's own put that states one, which are heard under the same policy, and the four writes on
/// a session whose policy is `off`, each heard with what it stated. Turned red by a door that does
/// not ask the policy (`z_publisher_put`, `z_publisher_delete`), or one that asks it of a write that
/// states no time or of the session's own put.
#[test]
fn a_publishers_write_with_a_time_is_refused_where_stamping_is_opted_in() {
    let stated = z_timestamp_t {
        _time: 42,
        _id: [7; 16],
    };
    let halves = |stamp: &z_timestamp_t| (stamp._time, stamp._id);
    for (policy, answered) in [("on", crate::result::Z_EUNAVAILABLE), ("off", Z_OK)] {
        let opt_in = (
            "zext/policies/entity-timestamp-opt-in",
            format!("\"{policy}\""),
        );
        let (world, listener, dialler) = met(&[], &[opt_in]);
        let stamps: &'static Stamps = Box::leak(Box::default());
        let subscriber = subscriber_of(&listener, stamps);
        let publisher = publisher_of(&dialler, ON);
        world.turns_to_rest();
        // What the subscriber heard of what `write` sent.
        let heard = |write: &dyn Fn()| {
            write();
            world.turns_to_rest();
            let heard = core::mem::take(&mut *stamps.lock().unwrap());
            heard
                .iter()
                .map(|stamp| stamp.as_ref().map(halves))
                .collect::<Vec<_>>()
        };
        let reached = match answered {
            Z_OK => vec![Some(halves(&stated))],
            _ => vec![],
        };
        // SAFETY: the publisher and the session are live; the options, the payloads and the
        // timestamp are locals that stand for each call.
        unsafe {
            let loaned = crate::publisher::z_publisher_loan(&publisher);
            let put = |timed: bool| {
                let mut options: crate::publisher::z_publisher_put_options_t = std::mem::zeroed();
                crate::publisher::z_publisher_put_options_default(&mut options);
                if timed {
                    options.timestamp = std::ptr::from_ref(&stated).cast();
                }
                let mut payload = payload_of(3);
                crate::publisher::z_publisher_put(
                    loaned,
                    (&mut payload as *mut crate::abi::z_owned_bytes_t)
                        .cast::<crate::abi::z_moved_bytes_t>(),
                    &mut options,
                )
            };
            assert_eq!(
                heard(&|| assert_eq!(put(true), answered, "{policy}: a put with a time")),
                reached,
                "{policy}: a put with a time"
            );
            let delete = || {
                let mut options: crate::publisher::z_publisher_delete_options_t =
                    std::mem::zeroed();
                crate::publisher::z_publisher_delete_options_default(&mut options);
                options.timestamp = &stated;
                crate::publisher::z_publisher_delete(loaned, &mut options)
            };
            assert_eq!(
                heard(&|| assert_eq!(delete(), answered, "{policy}: a delete with a time")),
                reached,
                "{policy}: a delete with a time"
            );
            assert_eq!(
                heard(&|| assert_eq!(put(false), Z_OK, "{policy}: a put with no time")),
                [None],
                "CONTROL, {policy}: a put with no time"
            );
            let of_the_session = || {
                let mut options: crate::put::z_put_options_t = std::mem::zeroed();
                crate::put::z_put_options_default(&mut options);
                options.timestamp = std::ptr::from_ref(&stated).cast();
                let mut payload = payload_of(3);
                let put = on_key(ON, |ke| {
                    crate::put::z_put(
                        z_session_loan(&*dialler),
                        ke,
                        (&mut payload as *mut crate::abi::z_owned_bytes_t)
                            .cast::<crate::abi::z_moved_bytes_t>(),
                        &mut options,
                    )
                });
                assert_eq!(put, Z_OK, "{policy}: the session's own put");
            };
            assert_eq!(
                heard(&of_the_session),
                [Some(halves(&stated))],
                "CONTROL, {policy}: the session's own put"
            );
        }
        undeclare_publisher(publisher);
        undeclare_subscriber(subscriber);
        world.end([dialler, listener]);
    }
}
