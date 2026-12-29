// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A sample that carried no encoding reads as the default encoding, measured between two
//! sessions of the simulated world (`crate::world`) over streams of the program's transport
//! (`crate::streams`), right after one that carried an encoding with a schema: a get's second
//! reply, and a subscriber's second sample. Every wait is a count of turns.
//!
//! zenoh-pico's sample holds its encoding by value, the null encoding when the message carried
//! none, and `z_sample_encoding` answers its address
//! (`vendor/zenoh-pico/src/api/api.c` @ `z_sample_encoding(const z_loaned_sample_t *sample) { return &sample->encoding; }`):
//! never NULL, and equal to `z_encoding_loan_default()`. A program compares it without a check
//! for NULL.
//!
//! A put through a publisher that states no encoding of its own carries the one the publisher was
//! declared with, as zenoh-pico's publisher keeps it for every write
//! (`vendor/zenoh-pico/src/net/primitives.c` @
//! `publisher->_encoding = encoding == NULL ? _z_encoding_null() : _z_encoding_steal(encoding);`).
//!
//! A message that states the default encoding, id 0 with no schema, carries none on the wire:
//! zenoh-pico writes the field of another alone (`vendor/zenoh-pico/include/zenoh-pico/net/encoding.h`
//! @ `((encoding->id != _Z_ENCODING_ID_DEFAULT) || _z_string_check(&encoding->schema))`).

// These ask with a querier, answer with a queryable and publish to a subscriber, the two sessions
// driven by the program on its own time over the program's transport.
#![cfg(all(
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_pico::matching::z_matching_status_t;
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_query, z_closure_reply, z_closure_sample,
    z_config_default, z_config_loan_mut, z_declare_publisher, z_declare_querier,
    z_declare_queryable, z_declare_subscriber, z_encoding_clone, z_encoding_equals,
    z_encoding_from_str, z_encoding_loan_default, z_encoding_move, z_encoding_to_string,
    z_encoding_zenoh_bytes, z_loaned_encoding_t, z_loaned_query_t, z_loaned_reply_t,
    z_loaned_sample_t, z_owned_config_t, z_owned_encoding_t, z_owned_publisher_t,
    z_owned_querier_t, z_owned_queryable_t, z_owned_subscriber_t, z_publisher_loan,
    z_publisher_move, z_publisher_options_default, z_publisher_options_t, z_publisher_put,
    z_publisher_put_options_default, z_publisher_put_options_t, z_put, z_put_options_default,
    z_put_options_t, z_querier_get, z_querier_get_matching_status, z_querier_get_options_default,
    z_querier_get_options_t, z_querier_loan, z_querier_move, z_query_reply, z_query_reply_err,
    z_query_reply_err_options_default, z_query_reply_err_options_t, z_query_reply_options_default,
    z_query_reply_options_t, z_reply_is_ok, z_reply_ok, z_sample_encoding, z_session_loan,
    z_undeclare_publisher, z_undeclare_querier, z_undeclare_subscriber, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_LISTEN_KEY, Z_OK,
};

use crate::streams::Streams;
use crate::world::{Node, World};

const QUERY_KEY: &std::ffi::CStr = c"demo/encoding/absent/query";
const PUT_KEY: &std::ffi::CStr = c"demo/encoding/absent/put";
const CARRIED: &std::ffi::CStr = c"text/plain;demo.encoding.carried";

/// How a sample's encoding read: whether the accessor answered NULL, whether it equals the
/// default encoding, and its rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Seen {
    null: bool,
    default: bool,
    rendered: String,
}

/// How the encoding a sample's accessor answered reads.
unsafe fn seen(encoding: *const z_loaned_encoding_t) -> Seen {
    let mut out: wz_capi_pico::z_owned_string_t = std::mem::zeroed();
    assert_eq!(z_encoding_to_string(encoding, &mut out), Z_OK);
    let loaned = wz_capi_pico::z_string_loan(&out);
    let rendered = String::from_utf8_lossy(std::slice::from_raw_parts(
        wz_capi_pico::z_string_data(loaned).cast::<u8>(),
        wz_capi_pico::z_string_len(loaned),
    ))
    .into_owned();
    wz_capi_pico::z_string_drop(wz_capi_pico::z_string_move(&mut out));
    Seen {
        null: encoding.is_null(),
        default: !encoding.is_null() && z_encoding_equals(encoding, z_encoding_loan_default()),
        rendered,
    }
}

/// What the default encoding reads as.
fn default_seen() -> Seen {
    Seen {
        null: false,
        default: true,
        rendered: "zenoh/bytes".to_owned(),
    }
}

/// What the carried encoding reads as.
fn carried_seen() -> Seen {
    Seen {
        null: false,
        default: false,
        rendered: CARRIED.to_str().unwrap().to_owned(),
    }
}

static REPLIES: Mutex<Vec<Seen>> = Mutex::new(Vec::new());
static SAMPLES: Mutex<Vec<Seen>> = Mutex::new(Vec::new());
static QUERIES: AtomicU32 = AtomicU32::new(0);

/// The queryable: the first query is answered with the carried encoding, every later one with
/// none.
unsafe extern "C" fn on_query(query: *const z_loaned_query_t, _ctx: *mut c_void) {
    let first = QUERIES.fetch_add(1, Ordering::SeqCst) == 0;
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, QUERY_KEY.as_ptr()), Z_OK);
    let mut payload = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, c"reply".as_ptr()), Z_OK);
    let mut options: z_query_reply_options_t = std::mem::zeroed();
    z_query_reply_options_default(&mut options);
    let mut encoding: z_owned_encoding_t = std::mem::zeroed();
    if first {
        assert_eq!(z_encoding_from_str(&mut encoding, CARRIED.as_ptr()), Z_OK);
        options.encoding = z_encoding_move(&mut encoding);
    }
    assert_eq!(
        z_query_reply(
            query,
            z_view_keyexpr_loan(&ke),
            z_bytes_move(&mut payload),
            &options,
        ),
        Z_OK
    );
}

unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, _ctx: *mut c_void) {
    if z_reply_is_ok(reply) {
        let read = seen(z_sample_encoding(z_reply_ok(reply)));
        REPLIES.lock().unwrap().push(read);
    }
}

/// The end of a get, whose context counts it: the get's own, as the tests of this file run together.
unsafe extern "C" fn on_reply_drop(ended: *mut c_void) {
    (*ended.cast::<AtomicU32>()).fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, _ctx: *mut c_void) {
    let read = seen(z_sample_encoding(sample));
    SAMPLES.lock().unwrap().push(read);
}

/// A session of `world` over `streams` whose `key` names the streams' locator.
unsafe fn open(world: &World, streams: &Arc<Streams>, key: u8) -> Node {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(z_config_loan_mut(&mut cfg), key, Streams::LOCATOR.as_ptr()),
        Z_OK
    );
    streams.carry(&mut cfg);
    world.open(&mut cfg).expect("a session of the world opens")
}

/// One plain get through `querier`, its replies handed to `on`; returns once its closure's drop has
/// run.
unsafe fn get(
    world: &World,
    querier: &z_owned_querier_t,
    on: unsafe extern "C" fn(*mut z_loaned_reply_t, *mut c_void),
) {
    let ended = AtomicU32::new(0);
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_reply(
            &mut closure,
            Some(on),
            Some(on_reply_drop),
            std::ptr::from_ref(&ended).cast_mut().cast()
        ),
        Z_OK
    );
    let mut options: z_querier_get_options_t = std::mem::zeroed();
    z_querier_get_options_default(&mut options);
    assert_eq!(
        z_querier_get(
            z_querier_loan(querier),
            std::ptr::null(),
            wz_capi_pico::z_closure_reply_move(&mut closure),
            &mut options,
        ),
        Z_OK
    );
    world.until("the get's end", || ended.load(Ordering::SeqCst) > 0);
}

/// A get's reply that carried no encoding, after one of the same querier that carried an encoding
/// with a schema, reads as the default encoding: not NULL, equal to `z_encoding_loan_default()`,
/// rendered `zenoh/bytes`. Turned red by an accessor that answers NULL for an encoding the reply
/// did not carry, or one that reads the encoding an earlier reply carried.
#[test]
fn a_reply_with_no_encoding_after_one_with_an_encoding_reads_as_the_default() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();

    // SAFETY: fresh configs, sessions, a queryable and a querier of this frame, all released
    // before it returns; each call is handed what the C API asks of it, as a C program hands it.
    unsafe {
        let responder = open(&world, &streams, Z_CONFIG_LISTEN_KEY);
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        let mut qclosure = std::mem::zeroed();
        assert_eq!(
            z_closure_query(&mut qclosure, Some(on_query), None, std::ptr::null_mut()),
            Z_OK
        );
        let mut qke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut qke, QUERY_KEY.as_ptr()), Z_OK);
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&*responder),
                &mut queryable,
                z_view_keyexpr_loan(&qke),
                wz_capi_pico::z_closure_query_move(&mut qclosure),
                std::ptr::null(),
            ),
            Z_OK
        );

        let getter = open(&world, &streams, Z_CONFIG_CONNECT_KEY);
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, QUERY_KEY.as_ptr()), Z_OK);
        let mut querier: z_owned_querier_t = std::mem::zeroed();
        assert_eq!(
            z_declare_querier(
                z_session_loan(&*getter),
                &mut querier,
                z_view_keyexpr_loan(&ke),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        world.until("the queryable to match the querier", || {
            let mut status = z_matching_status_t { matching: false };
            assert_eq!(
                z_querier_get_matching_status(z_querier_loan(&querier), &mut status),
                Z_OK
            );
            status.matching
        });

        get(&world, &querier, on_reply);
        get(&world, &querier, on_reply);

        assert_eq!(
            REPLIES.lock().unwrap().clone(),
            vec![carried_seen(), default_seen()],
            "the first reply reads the encoding it carried, the second the default"
        );

        z_undeclare_querier(z_querier_move(&mut querier));
        wz_capi_pico::z_undeclare_queryable(wz_capi_pico::z_queryable_move(&mut queryable));
        world.close(getter);
        world.close(responder);
    }
}

/// A put of `payload` on `key` through `session`, with `encoding` moved in when one is given.
unsafe fn put(session: &Node, key: &z_view_keyexpr_t, encoding: Option<&std::ffi::CStr>) {
    let mut payload = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_str(&mut payload, c"sample".as_ptr()),
        Z_OK
    );
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    let mut owned: z_owned_encoding_t = std::mem::zeroed();
    if let Some(encoding) = encoding {
        assert_eq!(z_encoding_from_str(&mut owned, encoding.as_ptr()), Z_OK);
        options.encoding = z_encoding_move(&mut owned).cast();
    }
    assert_eq!(
        z_put(
            z_session_loan(&**session),
            z_view_keyexpr_loan(key),
            z_bytes_move(&mut payload),
            &options,
        ),
        Z_OK
    );
}

/// How many samples the subscriber has.
fn samples() -> usize {
    SAMPLES.lock().unwrap().len()
}

/// A subscriber's sample that carried no encoding, after one that carried an encoding with a
/// schema, reads as the default encoding. Turned red as the get's reply above is.
#[test]
fn a_sample_with_no_encoding_after_one_with_an_encoding_reads_as_the_default() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();

    // SAFETY: fresh configs, sessions and a subscriber of this frame, all released before it
    // returns; each call is handed what the C API asks of it, as a C program hands it.
    unsafe {
        let listener = open(&world, &streams, Z_CONFIG_LISTEN_KEY);
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(&mut closure, Some(on_sample), None, std::ptr::null_mut()),
            Z_OK
        );
        let mut ske: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ske, PUT_KEY.as_ptr()), Z_OK);
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&*listener),
                &mut subscriber,
                z_view_keyexpr_loan(&ske),
                wz_capi_pico::z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );

        let publisher = open(&world, &streams, Z_CONFIG_CONNECT_KEY);
        world.until("the publisher's link to come up", || {
            world.faces_up(&publisher) > 0
        });
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, PUT_KEY.as_ptr()), Z_OK);
        // Put with the encoding until the subscriber's declaration has reached the publisher.
        for _ in 0..250 {
            if samples() > 0 {
                break;
            }
            put(&publisher, &ke, Some(CARRIED));
            world.for_ms(20);
        }
        assert!(samples() > 0, "the subscriber never received a sample");
        let before = samples();
        put(&publisher, &ke, None);
        world.until("the plain sample", || samples() > before);

        let samples = SAMPLES.lock().unwrap().clone();
        assert!(
            samples[..before].iter().all(|read| *read == carried_seen()),
            "every sample put with the encoding reads it: {samples:?}"
        );
        assert_eq!(
            samples.last(),
            Some(&default_seen()),
            "the sample put with none reads the default: {samples:?}"
        );

        z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
        world.close(publisher);
        world.close(listener);
    }
}

const PUBLISHED_KEY: &std::ffi::CStr = c"demo/encoding/absent/publisher";

static PUBLISHED: Mutex<Vec<Seen>> = Mutex::new(Vec::new());

unsafe extern "C" fn on_published(sample: *const z_loaned_sample_t, _ctx: *mut c_void) {
    let read = seen(z_sample_encoding(sample));
    PUBLISHED.lock().unwrap().push(read);
}

/// How many samples the publisher's subscriber has.
fn published() -> usize {
    PUBLISHED.lock().unwrap().len()
}

/// A put through `publisher` that states no encoding: with null options where `null`, else with
/// the default ones, which carry nothing.
unsafe fn publisher_put(publisher: &z_owned_publisher_t, null: bool) {
    let mut payload = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_str(&mut payload, c"sample".as_ptr()),
        Z_OK
    );
    let mut options: z_publisher_put_options_t = std::mem::zeroed();
    z_publisher_put_options_default(&mut options);
    let options: *const z_publisher_put_options_t = if null { std::ptr::null() } else { &options };
    assert_eq!(
        z_publisher_put(
            z_publisher_loan(publisher),
            z_bytes_move(&mut payload),
            options
        ),
        Z_OK
    );
}

/// Every put through a publisher declared with an encoding that has a schema, which states no
/// encoding of its own (null options, then the default ones), carries the declared encoding,
/// schema and all. Turned red by such a put sent plain, which carries no encoding and reads as the
/// default (`publisher_ask` asking for the plain way of a publisher declared with an encoding).
#[test]
fn a_publishers_put_that_states_no_encoding_carries_the_declared_one() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();

    // SAFETY: fresh configs, sessions, a subscriber and a publisher of this frame, all released
    // before it returns; each call is handed what the C API asks of it, as a C program hands it.
    unsafe {
        let listener = open(&world, &streams, Z_CONFIG_LISTEN_KEY);
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(&mut closure, Some(on_published), None, std::ptr::null_mut()),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut ke, PUBLISHED_KEY.as_ptr()),
            Z_OK
        );
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&*listener),
                &mut subscriber,
                z_view_keyexpr_loan(&ke),
                wz_capi_pico::z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );

        let dialer = open(&world, &streams, Z_CONFIG_CONNECT_KEY);
        world.until("the dialer's link to come up", || {
            world.faces_up(&dialer) > 0
        });
        let mut encoding: z_owned_encoding_t = std::mem::zeroed();
        assert_eq!(z_encoding_from_str(&mut encoding, CARRIED.as_ptr()), Z_OK);
        let mut options: z_publisher_options_t = std::mem::zeroed();
        z_publisher_options_default(&mut options);
        options.encoding = z_encoding_move(&mut encoding).cast();
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(&*dialer),
                &mut publisher,
                z_view_keyexpr_loan(&ke),
                &options,
            ),
            Z_OK
        );
        // Put until the subscriber's declaration has reached the publisher's write filter.
        for _ in 0..250 {
            if published() > 0 {
                break;
            }
            publisher_put(&publisher, true);
            world.for_ms(20);
        }
        assert!(published() > 0, "the subscriber never received a sample");
        let before = published();
        publisher_put(&publisher, false);
        world.until("the put with the default options", || published() > before);

        let samples = PUBLISHED.lock().unwrap().clone();
        assert!(
            samples.iter().all(|read| *read == carried_seen()),
            "every put that states no encoding carries the declared one: {samples:?}"
        );

        z_undeclare_publisher(z_publisher_move(&mut publisher));
        z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
        world.close(dialer);
        world.close(listener);
    }
}

/// How a write of the wire's test states its encoding.
#[derive(Clone, Copy, Debug)]
enum Stated {
    /// None: the options' default.
    Nothing,
    /// A clone of the well-known default encoding.
    TheDefault,
    /// The encoding of this text.
    Text(&'static std::ffi::CStr),
}

/// Each way of stating an encoding, the payload its write is found by, and the field zenoh's layout
/// gives it on the wire: the id over the schema's flag, then the schema behind its length. The last
/// two are the CONTROL.
const STATED: [(Stated, &std::ffi::CStr, &[u8]); 5] = [
    (Stated::Nothing, c"nothing", b""),
    (Stated::TheDefault, c"the-default", b""),
    (Stated::Text(c"zenoh/bytes"), c"the-default-by-name", b""),
    (Stated::Text(c"text/plain"), c"another-id", &[4 << 1]),
    (Stated::Text(c"zenoh/bytes;s"), c"a-schema", &[1, 1, b's']),
];
/// The field of [`CARRIED`].
const CARRIED_FIELD: &[u8] = b"\x09\x15demo.encoding.carried";

/// The ids of a Put and of an Err, and the flag of their headers that says an encoding follows.
const PUT: u8 = 0x01;
const ERR: u8 = 0x05;
const FLAG_ENCODING: u8 = 0x40;

/// `stated` in `owned`, and what an options' `encoding` slot is given for it.
unsafe fn moved(owned: &mut z_owned_encoding_t, stated: Stated) -> *mut c_void {
    let made = match stated {
        Stated::Nothing => return std::ptr::null_mut(),
        Stated::TheDefault => z_encoding_clone(owned, z_encoding_zenoh_bytes()),
        Stated::Text(text) => z_encoding_from_str(owned, text.as_ptr()),
    };
    assert_eq!(made, Z_OK);
    z_encoding_move(owned).cast()
}

/// Whether `sent` carries `payload` in a message of id `id` whose encoding field is `field`, none for
/// an empty one, with no other field before the payload.
fn carries(sent: &[u8], id: u8, field: &[u8], payload: &std::ffi::CStr) -> bool {
    let flag = if field.is_empty() { 0 } else { FLAG_ENCODING };
    let payload = payload.to_bytes();
    let body = [&[id | flag], field, &[payload.len() as u8], payload].concat();
    sent.windows(body.len()).any(|bytes| bytes == body)
}

static HEARD: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn on_heard(_sample: *const z_loaned_sample_t, _ctx: *mut c_void) {
    HEARD.fetch_add(1, Ordering::SeqCst);
}

/// A put that states the default encoding, by the well-known constant or by its name, is on the wire
/// the put that states none, with no encoding field, through `z_put` and through a publisher whose
/// own encoding it overrides; a put of another id, or of a schema on the default's, carries its
/// field. Turned red by a writer that writes the field for every encoding an option states, and by a
/// default taken for a put that states nothing, which would carry the publisher's own.
#[test]
fn a_put_that_states_the_default_encoding_carries_none() {
    let _program = crate::programs::admit();
    const KEY: &std::ffi::CStr = c"demo/encoding/absent/wire";
    let world = World::new();
    let streams = Streams::new();

    // SAFETY: fresh configs, sessions, a subscriber and a publisher of this frame, all released
    // before it returns; each call is handed what the C API asks of it, as a C program hands it.
    unsafe {
        let listener = open(&world, &streams, Z_CONFIG_LISTEN_KEY);
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(&mut closure, Some(on_heard), None, std::ptr::null_mut()),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, KEY.as_ptr()), Z_OK);
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&*listener),
                &mut subscriber,
                z_view_keyexpr_loan(&ke),
                wz_capi_pico::z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );

        let writer = streams.next_session();
        streams.record_next();
        let dialer = open(&world, &streams, Z_CONFIG_CONNECT_KEY);
        world.until("the dialer's link to come up", || {
            world.faces_up(&dialer) > 0
        });
        let mut own: z_owned_encoding_t = std::mem::zeroed();
        let mut declared: z_publisher_options_t = std::mem::zeroed();
        z_publisher_options_default(&mut declared);
        declared.encoding = moved(&mut own, Stated::Text(CARRIED)).cast();
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(&*dialer),
                &mut publisher,
                z_view_keyexpr_loan(&ke),
                &declared,
            ),
            Z_OK
        );
        let say = |published: bool, stated: Stated, text: &std::ffi::CStr| {
            let mut payload = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, text.as_ptr()), Z_OK);
            let mut encoding: z_owned_encoding_t = std::mem::zeroed();
            let encoding = moved(&mut encoding, stated);
            let said = if published {
                let mut options: z_publisher_put_options_t = std::mem::zeroed();
                z_publisher_put_options_default(&mut options);
                options.encoding = encoding;
                z_publisher_put(
                    z_publisher_loan(&publisher),
                    z_bytes_move(&mut payload),
                    &options,
                )
            } else {
                let mut options: z_put_options_t = std::mem::zeroed();
                z_put_options_default(&mut options);
                options.encoding = encoding.cast();
                z_put(
                    z_session_loan(&*dialer),
                    z_view_keyexpr_loan(&ke),
                    z_bytes_move(&mut payload),
                    &options,
                )
            };
            assert_eq!(said, Z_OK);
        };
        world.every_until(
            "the subscriber's declaration to reach the writer",
            20,
            || say(true, Stated::Nothing, c"first"),
            || HEARD.load(Ordering::SeqCst) > 0,
        );
        for published in [false, true] {
            for (stated, payload, field) in STATED {
                let field = match stated {
                    Stated::Nothing if published => CARRIED_FIELD,
                    _ => field,
                };
                let before = HEARD.load(Ordering::SeqCst);
                let from = streams.sent_by(writer).len();
                say(published, stated, payload);
                world.until("the put", || HEARD.load(Ordering::SeqCst) > before);
                let sent = streams.sent_by(writer)[from..].concat();
                assert!(
                    carries(&sent, PUT, field, payload),
                    "published {published}, {stated:?}: {sent:02x?}"
                );
            }
        }

        z_undeclare_publisher(z_publisher_move(&mut publisher));
        z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
        world.close(dialer);
        world.close(listener);
    }
}

/// The queryable of the wire's test: the query is answered with a reply and then an error for each way
/// of stating an encoding.
unsafe extern "C" fn on_query_each_way(query: *const z_loaned_query_t, _ctx: *mut c_void) {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, REPLIED_KEY.as_ptr()), Z_OK);
    for (stated, text, _) in STATED {
        let mut payload = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut payload, text.as_ptr()), Z_OK);
        let mut encoding: z_owned_encoding_t = std::mem::zeroed();
        let mut options: z_query_reply_options_t = std::mem::zeroed();
        z_query_reply_options_default(&mut options);
        options.encoding = moved(&mut encoding, stated).cast();
        let replied = z_query_reply(
            query,
            z_view_keyexpr_loan(&ke),
            z_bytes_move(&mut payload),
            &options,
        );
        assert_eq!(replied, Z_OK, "{stated:?}");

        assert_eq!(z_bytes_copy_from_str(&mut payload, text.as_ptr()), Z_OK);
        let mut options: z_query_reply_err_options_t = std::mem::zeroed();
        z_query_reply_err_options_default(&mut options);
        options.encoding = moved(&mut encoding, stated);
        assert_eq!(
            z_query_reply_err(query, z_bytes_move(&mut payload), &options),
            Z_OK,
            "{stated:?}"
        );
    }
}

const REPLIED_KEY: &std::ffi::CStr = c"demo/encoding/absent/replied";

unsafe extern "C" fn on_reply_unread(_reply: *mut z_loaned_reply_t, _ctx: *mut c_void) {}

/// A reply and an error that state the default encoding are on the wire those that state none, with
/// no encoding field; one of another id, or of a schema on the default's, carries its field. Turned
/// red by a writer that writes the field for every encoding an option states.
#[test]
fn a_reply_that_states_the_default_encoding_carries_none() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();

    // SAFETY: fresh configs, sessions, a queryable and a querier of this frame, all released
    // before it returns; each call is handed what the C API asks of it, as a C program hands it.
    unsafe {
        let writer = streams.next_session();
        streams.record_next();
        let responder = open(&world, &streams, Z_CONFIG_LISTEN_KEY);
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_query(
                &mut closure,
                Some(on_query_each_way),
                None,
                std::ptr::null_mut()
            ),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, REPLIED_KEY.as_ptr()), Z_OK);
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&*responder),
                &mut queryable,
                z_view_keyexpr_loan(&ke),
                wz_capi_pico::z_closure_query_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );

        let getter = open(&world, &streams, Z_CONFIG_CONNECT_KEY);
        let mut querier: z_owned_querier_t = std::mem::zeroed();
        assert_eq!(
            z_declare_querier(
                z_session_loan(&*getter),
                &mut querier,
                z_view_keyexpr_loan(&ke),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        world.until("the queryable to match the querier", || {
            let mut status = z_matching_status_t { matching: false };
            assert_eq!(
                z_querier_get_matching_status(z_querier_loan(&querier), &mut status),
                Z_OK
            );
            status.matching
        });

        get(&world, &querier, on_reply_unread);
        let sent = streams.sent_by(writer).concat();
        for (stated, payload, field) in STATED {
            for id in [PUT, ERR] {
                assert!(
                    carries(&sent, id, field, payload),
                    "a message of id {id}, {stated:?}: {sent:02x?}"
                );
            }
        }

        z_undeclare_querier(z_querier_move(&mut querier));
        wz_capi_pico::z_undeclare_queryable(wz_capi_pico::z_queryable_move(&mut queryable));
        world.close(getter);
        world.close(responder);
    }
}
