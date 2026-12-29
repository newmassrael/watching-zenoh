// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! Sessions of the simulated world (`crate::sim_world`) whose config says that what they write is
//! stamped (`Z_CONFIG_ADD_TIMESTAMP_KEY`): what a subscriber hears of each write of the session's and
//! of its publishers, and of a session that states nothing.

use core::ffi::{c_void, CStr};
use std::sync::{Arc, Mutex};

use wz_capi_port::SessionApi as _;

use crate::abi::{z_loaned_keyexpr_t, z_owned_bytes_t};
use crate::config::ADD_TIMESTAMP_KEY;
use crate::pubsub::{
    z_delete, z_publisher_delete, z_sample_kind, z_sample_kind_t, z_sample_timestamp,
    z_timestamp_t, Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT,
};
use crate::result::Z_OK;
use crate::sim_world::{Node, World};
use crate::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move,
    z_declare_publisher, z_declare_subscriber, z_loaned_sample_t, z_loaned_session_t,
    z_owned_closure_sample_t, z_owned_publisher_t, z_owned_subscriber_t, z_publisher_drop,
    z_publisher_loan, z_publisher_move, z_publisher_put, z_put, z_put_options_default,
    z_put_options_t, z_session_loan, z_subscriber_drop, z_subscriber_move,
};

/// What a subscriber heard of a sample: its kind, and its time with the id that gave it.
type Stamped = (z_sample_kind_t, Option<(u64, [u8; 16])>);

/// The samples a subscriber heard, in order.
type Heard = Mutex<Vec<Stamped>>;

unsafe extern "C" fn hear(sample: *const z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: the context is a list of the test's that outlives its subscriber, and the sample is
    // the call's.
    unsafe {
        let heard = &*context.cast::<Heard>();
        let stamp = z_sample_timestamp(sample);
        let stamp = (!stamp.is_null()).then(|| ((*stamp).time, (*stamp).id.id));
        heard
            .lock()
            .expect("the list")
            .push((z_sample_kind(sample), stamp));
    }
}

fn key(text: &'static str) -> z_loaned_keyexpr_t {
    z_loaned_keyexpr_t::borrowed(text.as_ptr(), text.len())
}

fn payload() -> z_owned_bytes_t {
    let mut bytes = z_owned_bytes_t::null_value();
    // SAFETY: a null value of this frame and a C string.
    assert_eq!(
        unsafe { z_bytes_copy_from_str(&mut bytes, c"x".as_ptr()) },
        Z_OK
    );
    bytes
}

/// The next session `world` opens states `stamps`, where it states any, for the stamping of what it
/// writes, and hands its own subscribers what it writes where the build lets a config say so. Whether
/// they are handed it.
fn state_next(world: &Arc<World>, stamps: Option<&'static CStr>) -> bool {
    world.configure_next_open(move |config| {
        // SAFETY: the config the open is about to consume, loaned, and C strings.
        unsafe {
            if let Some(stamps) = stamps {
                let stated = crate::zp_config_insert(config, ADD_TIMESTAMP_KEY, stamps.as_ptr());
                assert_eq!(stated, Z_OK);
            }
            #[cfg(all(feature = "local-subscriber", feature = "config-policy"))]
            assert_eq!(
                crate::config_policy::zext_config_set_policy(
                    config,
                    c"local-subscriber".as_ptr(),
                    c"on".as_ptr()
                ),
                Z_OK
            );
        }
    });
    cfg!(all(feature = "local-subscriber", feature = "config-policy"))
        || crate::session::opening_policy().local_subscriber()
}

/// A subscriber of `node`'s session that keeps what it hears in `heard`.
unsafe fn subscribe(node: &Node, at: &z_loaned_keyexpr_t, heard: &Heard) -> z_owned_subscriber_t {
    let context = core::ptr::from_ref(heard).cast_mut().cast::<c_void>();
    // SAFETY: every pointer is to a live value of this frame or of the node's session, and the
    // caller keeps `heard` past the subscriber.
    unsafe {
        let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
        assert_eq!(
            z_closure_sample(&mut closure, Some(hear), None, context),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(node.place()),
                &mut subscriber,
                at,
                z_closure_sample_move(&mut closure),
                core::ptr::null(),
            ),
            Z_OK
        );
        subscriber
    }
}

/// The id of `node`'s session.
fn zid_of(node: &Node) -> [u8; 16] {
    // SAFETY: a session of the world's, whose handle stands while the test holds the node.
    unsafe { crate::session::session_handle(z_session_loan(node.place())) }
        .map(|handle| crate::session::engine_held(handle).zid())
        .expect("an open session")
}

/// What `heard` holds once `write` was made and one more sample was heard.
fn one(world: &World, heard: &Heard, write: &dyn Fn()) -> Stamped {
    let count = || heard.lock().expect("the list").len();
    let before = count();
    write();
    world.turns_until("one write", || count() > before);
    world.turns_to_rest();
    assert_eq!(count(), before + 1, "a write is heard once");
    *heard.lock().expect("the list").last().expect("one heard")
}

unsafe fn put(session: *const z_loaned_session_t, at: &z_loaned_keyexpr_t) {
    let mut bytes = payload();
    // SAFETY: the caller's session, live, and values of this frame.
    let sent = unsafe { z_put(session, at, z_bytes_move(&mut bytes), core::ptr::null()) };
    assert_eq!(sent, Z_OK);
}

/// Each write of a session told to stamp, a put and a delete of its own and of its publisher, is
/// heard with the session's id and a time later than the write before, by the peer's subscriber and,
/// where the session hands its own subscribers what it writes, by its own; a time a put states is kept. The CONTROLS are a session that states nothing
/// and one that states `false`, whose writes are heard with no time. Turned red by a door that sends
/// past the key (`send_on_session`), a publisher declared without it (`publisher_asks`), a put sent
/// the plain way past the stamp, or a stamp laid over a stated time.
#[test]
#[cfg_attr(
    miri,
    ignore = "a stamp reads the host's wall clock, which the interpreter keeps from its run"
)]
fn what_a_session_told_to_stamp_writes_is_heard_with_its_times() {
    for stated in [Some(c"true"), Some(c"false"), None] {
        let world = World::new();
        let listener = world.listening();
        let hears_itself = state_next(&world, stated);
        let dialler = world.dialling();
        let zid = zid_of(&dialler);
        let at = key("demo/stamped/a");
        let (far, own) = (Heard::default(), Heard::default());
        // SAFETY: every pointer is to a live value of this frame or of a session of the world;
        // each owned value is let go of once, before the sessions end.
        unsafe {
            let mut subscribers = [
                subscribe(&listener, &at, &far),
                subscribe(&dialler, &at, &own),
            ];
            let session = z_session_loan(dialler.place());
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(session, &mut publisher, &at, core::ptr::null()),
                Z_OK
            );
            world.turns_to_rest();
            let published = z_publisher_loan(&publisher);
            let writes: [(&dyn Fn(), z_sample_kind_t); 4] = [
                (&|| put(session, &at), Z_SAMPLE_KIND_PUT),
                (
                    &|| assert_eq!(z_delete(session, &at, core::ptr::null()), Z_OK),
                    Z_SAMPLE_KIND_DELETE,
                ),
                (
                    &|| {
                        let mut bytes = payload();
                        assert_eq!(
                            z_publisher_put(published, z_bytes_move(&mut bytes), core::ptr::null()),
                            Z_OK
                        );
                    },
                    Z_SAMPLE_KIND_PUT,
                ),
                (
                    &|| assert_eq!(z_publisher_delete(published, core::ptr::null()), Z_OK),
                    Z_SAMPLE_KIND_DELETE,
                ),
            ];
            let mut before = 0;
            for (n, (write, kind)) in writes.into_iter().enumerate() {
                let (heard, stamp) = one(&world, &far, write);
                assert_eq!(heard, kind, "{stated:?}: write {n}");
                if stated != Some(c"true") {
                    assert_eq!(stamp, None, "CONTROL: {stated:?}: write {n}");
                    continue;
                }
                let (time, id) = stamp.expect("a stamped write");
                assert_eq!(id, zid, "write {n}: the session's id");
                assert!(time > before, "write {n}: {time} after {before}");
                before = time;
            }
            assert_eq!(
                *own.lock().expect("the list"),
                if hears_itself {
                    far.lock().expect("the list").clone()
                } else {
                    Vec::new()
                },
                "{stated:?}: the session's own subscriber hears the same"
            );

            let mut options = core::mem::MaybeUninit::<z_put_options_t>::uninit();
            z_put_options_default(options.as_mut_ptr());
            let mut options = options.assume_init();
            let mut time = z_timestamp_t {
                valid: true,
                id: crate::zid::z_id_t { id: [7; 16] },
                time: 42,
            };
            options.timestamp = &raw mut time;
            let options = &options;
            let (_, kept) = one(&world, &far, &|| {
                let mut bytes = payload();
                assert_eq!(z_put(session, &at, z_bytes_move(&mut bytes), options), Z_OK);
            });
            assert_eq!(
                kept,
                Some((42, [7; 16])),
                "{stated:?}: a stated time is kept"
            );

            z_publisher_drop(z_publisher_move(&mut publisher));
            for subscriber in &mut subscribers {
                z_subscriber_drop(z_subscriber_move(subscriber));
            }
        }
        world.end([dialler, listener]);
    }
}

/// A reply of a session told to stamp what it writes is heard with no time, as zenoh's queryable
/// sends it: a reply carries the time its options state. Turned red by a reply stamped as a put is.
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn a_reply_of_a_session_told_to_stamp_carries_no_time_of_its_own() {
    use crate::query::{
        z_closure_query, z_closure_query_move, z_declare_queryable, z_loaned_query_t,
        z_owned_closure_query_t, z_owned_queryable_t, z_query_reply, z_queryable_drop,
        z_queryable_move,
    };
    use crate::{
        z_closure_reply, z_closure_reply_move, z_get, z_loaned_reply_t, z_owned_closure_reply_t,
        z_reply_ok,
    };

    unsafe extern "C" fn answer(query: *const z_loaned_query_t, _context: *mut c_void) {
        let mut bytes = payload();
        // SAFETY: the query is the call's, and the payload this frame's.
        let sent = unsafe {
            z_query_reply(
                query,
                crate::lent_query::z_query_keyexpr(query),
                z_bytes_move(&mut bytes),
                core::ptr::null(),
            )
        };
        assert_eq!(sent, Z_OK);
    }

    unsafe extern "C" fn hear_reply(reply: *mut z_loaned_reply_t, context: *mut c_void) {
        // SAFETY: the reply is the call's, and the context the test's list.
        unsafe { hear(z_reply_ok(reply), context) };
    }

    let world = World::new();
    let listener = world.listening();
    state_next(&world, Some(c"true"));
    let dialler = world.dialling();
    let at = key("demo/stamped/asked");
    let heard = Heard::default();
    let context = core::ptr::from_ref(&heard).cast_mut().cast::<c_void>();
    // SAFETY: as above.
    unsafe {
        let mut closure: z_owned_closure_query_t = core::mem::zeroed();
        assert_eq!(
            z_closure_query(&mut closure, Some(answer), None, core::ptr::null_mut()),
            Z_OK
        );
        let mut queryable: z_owned_queryable_t = core::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(dialler.place()),
                &mut queryable,
                &at,
                z_closure_query_move(&mut closure),
                core::ptr::null(),
            ),
            Z_OK
        );
        world.turns_to_rest();
        let (kind, stamp) = one(&world, &heard, &|| {
            let mut replies: z_owned_closure_reply_t = core::mem::zeroed();
            assert_eq!(
                z_closure_reply(&mut replies, Some(hear_reply), None, context),
                Z_OK
            );
            assert_eq!(
                z_get(
                    z_session_loan(listener.place()),
                    &at,
                    c"".as_ptr(),
                    z_closure_reply_move(&mut replies),
                    core::ptr::null_mut(),
                ),
                Z_OK
            );
        });
        assert_eq!((kind, stamp), (Z_SAMPLE_KIND_PUT, None));
        z_queryable_drop(z_queryable_move(&mut queryable));
    }
    world.end([dialler, listener]);
}
