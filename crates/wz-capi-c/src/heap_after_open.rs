// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the zenoh-c ABI allocates after a session opens, counted per operation family, as
//! `crates/wz-capi-pico/tests/no_heap_after_open.rs` counts the pico ABI's. The families that
//! allocate nothing, sending among them, are held there; the others are only read.
//!
//! The sessions are two peers, a hub that listens and one that dials it, in the simulated world
//! (`crate::sim_world`). One thread steps both, so what that thread takes is what a family takes at
//! both ends, whatever the tests beside it take, and a round has ended when the world rests. The
//! world's own blocks are none of a family's, and the payloads a program makes are families of their
//! own (`bytes-`), counted in no other. What a put takes over a link of the host is
//! `tests/system/files/heap_over_links.rs`'s.

use std::cell::Cell;
use std::ffi::{c_void, CStr};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::thread::LocalKey;

use wz_host_test_support::heap_count::{uncounted, CountedHeap, Families, Whose};

use crate::abi::*;
use crate::bytes::*;
use crate::cancellation::*;
use crate::config::*;
use crate::encoding::*;
use crate::events::*;
use crate::get::*;
use crate::handlers::*;
use crate::keyexpr::*;
use crate::liveliness::*;
use crate::matching::*;
use crate::publisher::*;
use crate::put::*;
use crate::querier::*;
use crate::query::*;
use crate::result::Z_OK;
use crate::sample::*;
use crate::serde::*;
use crate::session::*;
use crate::sim_world::{Node, World};
use crate::slice::*;
use crate::string::*;
use crate::string_array::*;
use crate::sub::*;
use crate::sync::*;
use crate::timestamp::*;
use crate::zid::*;

#[global_allocator]
static HEAP: CountedHeap = CountedHeap;

const DATA: &CStr = c"noheap/data";
const OWN: &CStr = c"noheap/own";
const ASK: &CStr = c"noheap/ask";
const ASK_ERR: &CStr = c"noheap/err";
const ASK_KEPT: &CStr = c"noheap/kept";
const ALIVE: &CStr = c"noheap/alive/node";
const LATE: &CStr = c"noheap/late";
const SMALL: &[u8] = b"12345678";

thread_local! {
    /// The samples heard, the replies, the gets ended and the links and zids told, on the thread
    /// that steps the sessions.
    static HEARD: Cell<usize> = const { Cell::new(0) };
    static REPLIES: Cell<usize> = const { Cell::new(0) };
    static ENDED: Cell<usize> = const { Cell::new(0) };
    static TOLD: Cell<usize> = const { Cell::new(0) };
}

fn add(to: &'static LocalKey<Cell<usize>>) {
    to.set(to.get() + 1);
}

unsafe extern "C" fn hear(_: *const z_loaned_sample_t, _: *mut c_void) {
    add(&HEARD);
}

unsafe extern "C" fn keep_sample(sample: *const z_loaned_sample_t, _: *mut c_void) {
    let mut kept: z_owned_sample_t = std::mem::zeroed();
    z_sample_clone(&mut kept, sample);
    z_sample_drop(mv(&mut kept));
    add(&HEARD);
}

unsafe extern "C" fn reply_heard(reply: *mut z_loaned_reply_t, _: *mut c_void) {
    if z_reply_is_ok(reply) {
        add(&REPLIES);
    }
}

unsafe extern "C" fn get_ended(_: *mut c_void) {
    add(&ENDED);
}

unsafe extern "C" fn answer(query: *mut z_loaned_query_t, _: *mut c_void) {
    let mut bytes = payload(SMALL);
    ok(z_query_reply(
        query,
        z_query_keyexpr(query),
        mv(&mut bytes),
        null_mut(),
    ));
}

unsafe extern "C" fn answer_err(query: *mut z_loaned_query_t, _: *mut c_void) {
    let mut bytes = payload(SMALL);
    ok(z_query_reply_err(query, mv(&mut bytes), null_mut()));
}

unsafe extern "C" fn told_zid(_: *const z_id_t, _: *mut c_void) {
    add(&TOLD);
}

unsafe extern "C" fn told_link(_: *mut z_loaned_link_t, _: *mut c_void) {
    add(&TOLD);
}

unsafe extern "C" fn told_link_event(_: *mut z_loaned_link_event_t, _: *mut c_void) {}

unsafe extern "C" fn told_transport(_: *mut z_loaned_transport_t, _: *mut c_void) {
    add(&TOLD);
}

unsafe extern "C" fn told_transport_event(_: *mut z_loaned_transport_event_t, _: *mut c_void) {}

unsafe extern "C" fn told_matching(_: *const z_matching_status_t, _: *mut c_void) {}

/// The moved form of an owned value: the same address.
fn mv<Owned, Moved>(owned: &mut Owned) -> *mut Moved {
    (owned as *mut Owned).cast()
}

#[track_caller]
fn ok(rc: i8) {
    assert_eq!(rc, Z_OK, "the door takes its call");
}

unsafe fn view(key: &CStr) -> z_view_keyexpr_t {
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    ok(z_view_keyexpr_from_str(&mut view, key.as_ptr()));
    view
}

/// A payload the family that sends it does not count.
unsafe fn payload(bytes: &[u8]) -> z_owned_bytes_t {
    uncounted(|| made(bytes))
}

unsafe fn made(bytes: &[u8]) -> z_owned_bytes_t {
    let mut payload: z_owned_bytes_t = std::mem::zeroed();
    ok(z_bytes_copy_from_buf(
        &mut payload,
        bytes.as_ptr(),
        bytes.len(),
    ));
    payload
}

unsafe fn sample_closure(call: z_closure_sample_callback_t) -> z_owned_closure_sample_t {
    let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
    z_closure_sample(&mut closure, call, None, null_mut());
    closure
}

unsafe fn reply_closure() -> z_owned_closure_reply_t {
    let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
    z_closure_reply(&mut closure, Some(reply_heard), Some(get_ended), null_mut());
    closure
}

/// Entries of a config: each a key and its JSON5 value.
type Entries = [(&'static str, String)];

/// A hub that listens and a session that dialled it, in a world of their own.
struct Pair {
    world: Arc<World>,
    hub: Node,
    dialler: Node,
}

impl Pair {
    /// Two peers met and at rest, each with `given` among its entries. Neither is south of the
    /// other, so neither becomes a node, whose router takes blocks for what it hands on
    /// ([`count_nodes`]).
    fn peers(given: &Entries) -> Self {
        Self::met("peer", "peer", given)
    }

    /// The two met and at rest, the hub in `mode` and the one that dials it in `dials_as`, each
    /// with `given` among its entries.
    fn met(mode: &str, dials_as: &str, given: &Entries) -> Self {
        let world = World::new();
        // A put of any length is one call of the one thread that also reads it down.
        world.carries_all();
        let opened = |mode: &str, end: &'static str| {
            let mut entries = vec![
                ("mode", format!("{mode:?}")),
                (end, format!("[{:?}]", World::locator(0))),
            ];
            entries.extend_from_slice(given);
            world.opened(&entries, mode)
        };
        let hub = opened(mode, "listen/endpoints");
        let dialler = opened(dials_as, "connect/endpoints");
        world.turns_to_rest();
        Self {
            world,
            hub,
            dialler,
        }
    }

    fn end(self) {
        self.world.end([self.dialler, self.hub]);
    }
}

unsafe fn subscribe(
    session: &z_owned_session_t,
    key: &CStr,
    call: z_closure_sample_callback_t,
) -> z_owned_subscriber_t {
    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
    let mut closure = sample_closure(call);
    ok(z_declare_subscriber(
        z_session_loan(session),
        &mut subscriber,
        z_view_keyexpr_loan(&view(key)),
        mv(&mut closure),
        null_mut(),
    ));
    subscriber
}

unsafe fn serve(
    session: &z_owned_session_t,
    key: &CStr,
    call: z_closure_query_callback_t,
) -> z_owned_queryable_t {
    let mut queryable: z_owned_queryable_t = std::mem::zeroed();
    let mut closure: z_owned_closure_query_t = std::mem::zeroed();
    z_closure_query(&mut closure, call, None, null_mut());
    ok(z_declare_queryable(
        z_session_loan(session),
        &mut queryable,
        z_view_keyexpr_loan(&view(key)),
        mv(&mut closure),
        null_mut(),
    ));
    queryable
}

/// Put `bytes` on `key` from the dialler of `pair`, delivered whatever the link holds, with what
/// `given` states, and carry it to whoever hears it.
unsafe fn put_heard(
    pair: &Pair,
    key: *const z_loaned_keyexpr_t,
    bytes: &[u8],
    given: impl FnOnce(&mut z_put_options_t),
) {
    let heard = HEARD.get();
    let dialler: &z_owned_session_t = &pair.dialler;
    let mut bytes = payload(bytes);
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    options.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    given(&mut options);
    ok(z_put(
        z_session_loan(dialler),
        key,
        mv(&mut bytes),
        &mut options,
    ));
    pair.world.turns_to_rest();
    assert!(HEARD.get() > heard, "a put is heard");
}

/// Ask by `ask`, given the closure of the replies, and carry the get to its end.
unsafe fn asked(pair: &Pair, ask: impl FnOnce(*mut z_moved_closure_reply_t)) {
    let ended = ENDED.get();
    let mut closure = reply_closure();
    ask(mv(&mut closure));
    pair.world.turns_to_rest();
    assert!(ENDED.get() > ended, "a get ends");
}

unsafe fn get(
    pair: &Pair,
    key: &CStr,
    parameters: *const std::ffi::c_char,
    given: impl FnOnce(&mut z_get_options_t),
) {
    let dialler: &z_owned_session_t = &pair.dialler;
    let mut options: z_get_options_t = std::mem::zeroed();
    z_get_options_default(&mut options);
    given(&mut options);
    asked(pair, |closure| {
        ok(z_get(
            z_session_loan(dialler),
            z_view_keyexpr_loan(&view(key)),
            parameters,
            closure,
            &mut options,
        ))
    });
}

/// The values a program makes with no session.
unsafe fn count_values(families: &mut Families) {
    families.count("bytes-copy", || {
        let mut bytes = made(SMALL);
        z_bytes_drop(mv(&mut bytes));
    });
    let long = vec![7u8; 1_024];
    families.count("bytes-copy-1k", || {
        let mut bytes = made(&long);
        z_bytes_drop(mv(&mut bytes));
    });
    families.count("bytes-clone", || {
        let (mut bytes, mut copy) = (made(SMALL), std::mem::zeroed::<z_owned_bytes_t>());
        z_bytes_clone(&mut copy, z_bytes_loan(&bytes));
        z_bytes_drop(mv(&mut copy));
        z_bytes_drop(mv(&mut bytes));
    });
    let mut read = made(SMALL);
    families.count("bytes-read", || {
        let mut slice: z_owned_slice_t = std::mem::zeroed();
        ok(z_bytes_to_slice(z_bytes_loan(&read), &mut slice));
        z_slice_drop(mv(&mut slice));
        let mut text: z_owned_string_t = std::mem::zeroed();
        ok(z_bytes_to_string(z_bytes_loan(&read), &mut text));
        z_string_drop(mv(&mut text));
    });
    families.held("bytes-reader", || {
        let mut reader = z_bytes_get_reader(z_bytes_loan(&read));
        let mut out = [0u8; 8];
        assert_eq!(z_bytes_reader_read(&mut reader, out.as_mut_ptr(), 8), 8);
    });
    z_bytes_drop(mv(&mut read));
    families.count("bytes-writer", || {
        let mut writer: z_owned_bytes_writer_t = std::mem::zeroed();
        ok(z_bytes_writer_empty(&mut writer));
        for _ in 0..2 {
            ok(z_bytes_writer_write_all(
                z_bytes_writer_loan_mut(&mut writer),
                SMALL.as_ptr(),
                SMALL.len(),
            ));
        }
        let mut bytes: z_owned_bytes_t = std::mem::zeroed();
        z_bytes_writer_finish(mv(&mut writer), &mut bytes);
        z_bytes_drop(mv(&mut bytes));
    });
    families.count("serialize", || {
        let mut bytes: z_owned_bytes_t = std::mem::zeroed();
        ok(ze_serialize_str(&mut bytes, c"text".as_ptr()));
        let mut text: z_owned_string_t = std::mem::zeroed();
        ok(ze_deserialize_string(z_bytes_loan(&bytes), &mut text));
        z_string_drop(mv(&mut text));
        z_bytes_drop(mv(&mut bytes));
    });
    families.held("keyexpr-view", || {
        let _ = view(DATA);
    });
    families.count("keyexpr-owned", || {
        let mut key: z_owned_keyexpr_t = std::mem::zeroed();
        ok(z_keyexpr_from_str(&mut key, DATA.as_ptr()));
        z_keyexpr_drop(mv(&mut key));
    });
    families.count("keyexpr-join", || {
        let mut key: z_owned_keyexpr_t = std::mem::zeroed();
        let (left, right) = (view(DATA), view(OWN));
        ok(z_keyexpr_join(
            &mut key,
            z_view_keyexpr_loan(&left),
            z_view_keyexpr_loan(&right),
        ));
        z_keyexpr_drop(mv(&mut key));
    });
    families.count("string", || {
        let mut text: z_owned_string_t = std::mem::zeroed();
        ok(z_string_copy_from_str(&mut text, DATA.as_ptr()));
        z_string_drop(mv(&mut text));
    });
    families.count("string-array", || {
        let mut array: z_owned_string_array_t = std::mem::zeroed();
        z_string_array_new(&mut array);
        let mut text: z_owned_string_t = std::mem::zeroed();
        ok(z_string_copy_from_str(&mut text, DATA.as_ptr()));
        z_string_array_push_by_copy(z_string_array_loan_mut(&mut array), z_string_loan(&text));
        z_string_drop(mv(&mut text));
        z_string_array_drop(mv(&mut array));
    });
    families.count("encoding", || {
        let mut encoding: z_owned_encoding_t = std::mem::zeroed();
        ok(z_encoding_from_str(
            &mut encoding,
            c"text/plain;utf8".as_ptr(),
        ));
        let mut text: z_owned_string_t = std::mem::zeroed();
        z_encoding_to_string(z_encoding_loan(&encoding), &mut text);
        z_string_drop(mv(&mut text));
        z_encoding_drop(mv(&mut encoding));
    });
    families.count("cancellation-token", || {
        let mut token: z_owned_cancellation_token_t = std::mem::zeroed();
        ok(z_cancellation_token_new(&mut token));
        z_cancellation_token_drop(mv(&mut token));
    });
    families.count("mutex-condvar", || {
        let mut mutex: z_owned_mutex_t = std::mem::zeroed();
        ok(z_mutex_init(&mut mutex));
        z_mutex_drop(mv(&mut mutex));
        let mut condvar: z_owned_condvar_t = std::mem::zeroed();
        z_condvar_init(&mut condvar);
        z_condvar_drop(mv(&mut condvar));
    });
    families.count("config", || {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        ok(z_config_default(&mut cfg));
        z_config_drop(mv(&mut cfg));
    });
}

/// Puts and deletes from the dialler to the hub.
unsafe fn count_puts(families: &mut Families, pair: &Pair) {
    let dialler: &z_owned_session_t = &pair.dialler;
    let put = |bytes: &[u8], given: &mut dyn FnMut(&mut z_put_options_t)| {
        put_heard(pair, z_view_keyexpr_loan(&view(DATA)), bytes, given)
    };
    families.held("put-small", || put(SMALL, &mut |_| ()));
    let long = vec![7u8; 1_024];
    families.held("put-1k", || put(&long, &mut |_| ()));
    let fragmented = vec![7u8; 200_000];
    families.count("put-fragmented", || put(&fragmented, &mut |_| ()));
    families.count("put-encoded", || {
        let mut encoding: z_owned_encoding_t = std::mem::zeroed();
        ok(z_encoding_from_str(
            &mut encoding,
            c"text/plain;utf8".as_ptr(),
        ));
        put(SMALL, &mut |options| options.encoding = mv(&mut encoding));
    });
    families.held("put-attached", || {
        let mut attachment = payload(SMALL);
        put(SMALL, &mut |options| {
            options.attachment = mv(&mut attachment)
        });
    });
    families.held("put-timestamped", || {
        let mut stamp: z_timestamp_t = std::mem::zeroed();
        ok(z_timestamp_new(&mut stamp, z_session_loan(dialler)));
        put(SMALL, &mut |options| {
            options.timestamp = (&raw const stamp).cast()
        });
    });
    let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
    ok(z_declare_keyexpr(
        z_session_loan(dialler),
        &mut declared,
        z_view_keyexpr_loan(&view(DATA)),
    ));
    families.held("put-declared-key", || {
        put_heard(pair, z_keyexpr_loan(&declared), SMALL, |_| ())
    });
    ok(z_undeclare_keyexpr(
        z_session_loan(dialler),
        mv(&mut declared),
    ));
    families.held("delete", || {
        let heard = HEARD.get();
        let mut options: z_delete_options_t = std::mem::zeroed();
        z_delete_options_default(&mut options);
        options.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
        ok(z_delete(
            z_session_loan(dialler),
            z_view_keyexpr_loan(&view(DATA)),
            &mut options,
        ));
        pair.world.turns_to_rest();
        assert!(HEARD.get() > heard, "a delete is heard");
    });

    let mut publisher: z_owned_publisher_t = std::mem::zeroed();
    let mut options: z_publisher_options_t = std::mem::zeroed();
    z_publisher_options_default(&mut options);
    options.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    ok(z_declare_publisher(
        z_session_loan(dialler),
        &mut publisher,
        z_view_keyexpr_loan(&view(DATA)),
        &mut options,
    ));
    let send = |given: &mut dyn FnMut(&mut z_publisher_put_options_t)| {
        let heard = HEARD.get();
        let mut bytes = payload(SMALL);
        let mut options: z_publisher_put_options_t = std::mem::zeroed();
        z_publisher_put_options_default(&mut options);
        given(&mut options);
        ok(z_publisher_put(
            z_publisher_loan(&publisher),
            mv(&mut bytes),
            &mut options,
        ));
        pair.world.turns_to_rest();
        assert!(HEARD.get() > heard, "a publisher's put is heard");
    };
    families.held("publisher-put", || send(&mut |_| ()));
    families.held("publisher-put-attached", || {
        let mut attachment = payload(SMALL);
        send(&mut |options| options.attachment = mv(&mut attachment));
    });
    families.held("publisher-matching-status", || {
        let mut status: z_matching_status_t = std::mem::zeroed();
        ok(z_publisher_get_matching_status(
            z_publisher_loan(&publisher),
            &mut status,
        ));
    });
    families.count("matching-listener", || {
        let mut closure: z_owned_closure_matching_status_t = std::mem::zeroed();
        z_closure_matching_status(&mut closure, Some(told_matching), None, null_mut());
        let mut listener: z_owned_matching_listener_t = std::mem::zeroed();
        ok(z_publisher_declare_matching_listener(
            z_publisher_loan(&publisher),
            &mut listener,
            mv(&mut closure),
        ));
        ok(z_undeclare_matching_listener(mv(&mut listener)));
    });
    ok(z_undeclare_publisher(mv(&mut publisher)));
}

/// What a subscriber does with a sample, and the session's own subscriber.
unsafe fn count_receives(families: &mut Families, pair: &Pair) {
    let dialler: &z_owned_session_t = &pair.dialler;
    let mut kept = subscribe(dialler, OWN, Some(keep_sample));
    families.count("local-put-kept", || {
        put_heard(pair, z_view_keyexpr_loan(&view(OWN)), SMALL, |_| ())
    });
    ok(z_undeclare_subscriber(mv(&mut kept)));
    let mut own = subscribe(dialler, OWN, Some(hear));
    families.held("local-put", || {
        put_heard(pair, z_view_keyexpr_loan(&view(OWN)), SMALL, |_| ())
    });
    ok(z_undeclare_subscriber(mv(&mut own)));

    let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
    let mut handler: z_owned_ring_handler_sample_t = std::mem::zeroed();
    z_ring_channel_sample_new(&mut closure, &mut handler, 4);
    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
    ok(z_declare_subscriber(
        z_session_loan(dialler),
        &mut subscriber,
        z_view_keyexpr_loan(&view(OWN)),
        mv(&mut closure),
        null_mut(),
    ));
    families.count("sample-ring", || {
        let mut bytes = payload(SMALL);
        ok(z_put(
            z_session_loan(dialler),
            z_view_keyexpr_loan(&view(OWN)),
            mv(&mut bytes),
            null_mut(),
        ));
        let mut sample: z_owned_sample_t = std::mem::zeroed();
        pair.world.turns_to_rest();
        ok(z_ring_handler_sample_try_recv(
            z_ring_handler_sample_loan(&handler),
            &mut sample,
        ));
        z_sample_drop(mv(&mut sample));
    });
    ok(z_undeclare_subscriber(mv(&mut subscriber)));
    z_ring_handler_sample_drop(mv(&mut handler));
}

/// Gets from the dialler that the hub answers.
unsafe fn count_gets(families: &mut Families, pair: &Pair) {
    let hub: &z_owned_session_t = &pair.hub;
    let dialler: &z_owned_session_t = &pair.dialler;
    let mut answering = serve(hub, ASK, Some(answer));
    let mut refusing = serve(hub, ASK_ERR, Some(answer_err));
    pair.world.turns_to_rest();
    let replies = REPLIES.get();
    get(pair, ASK, null(), |_| ());
    assert!(REPLIES.get() > replies, "a get is answered");
    families.count("get", || get(pair, ASK, null(), |_| ()));
    families.count("get-with-payload", || {
        let (mut bytes, mut attachment) = (payload(SMALL), payload(SMALL));
        get(pair, ASK, c"a=1;b=2".as_ptr(), |options| {
            options.payload = mv(&mut bytes);
            options.attachment = mv(&mut attachment);
        });
    });
    families.count("get-err", || get(pair, ASK_ERR, null(), |_| ()));
    let mut querier: z_owned_querier_t = std::mem::zeroed();
    ok(z_declare_querier(
        z_session_loan(dialler),
        &mut querier,
        z_view_keyexpr_loan(&view(ASK)),
        null_mut(),
    ));
    families.count("querier-get", || {
        asked(pair, |closure| {
            ok(z_querier_get(
                z_querier_loan(&querier),
                null(),
                closure,
                null_mut(),
            ))
        })
    });
    ok(z_undeclare_querier(mv(&mut querier)));
    families.count("get-channel", || {
        let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
        let mut handler: z_owned_fifo_handler_reply_t = std::mem::zeroed();
        z_fifo_channel_reply_new(&mut closure, &mut handler, 4);
        ok(z_get(
            z_session_loan(dialler),
            z_view_keyexpr_loan(&view(ASK)),
            null(),
            mv(&mut closure),
            null_mut(),
        ));
        pair.world.turns_to_rest();
        let mut reply: z_owned_reply_t = std::mem::zeroed();
        while z_fifo_handler_reply_recv(z_fifo_handler_reply_loan(&handler), &mut reply) == Z_OK {
            z_reply_drop(mv(&mut reply));
        }
        z_fifo_handler_reply_drop(mv(&mut handler));
    });
    ok(z_undeclare_queryable(mv(&mut refusing)));
    ok(z_undeclare_queryable(mv(&mut answering)));

    let mut closure: z_owned_closure_query_t = std::mem::zeroed();
    let mut handler: z_owned_fifo_handler_query_t = std::mem::zeroed();
    z_fifo_channel_query_new(&mut closure, &mut handler, 4);
    let mut queryable: z_owned_queryable_t = std::mem::zeroed();
    ok(z_declare_queryable(
        z_session_loan(hub),
        &mut queryable,
        z_view_keyexpr_loan(&view(ASK_KEPT)),
        mv(&mut closure),
        null_mut(),
    ));
    pair.world.turns_to_rest();
    families.count("query-kept", || {
        asked(pair, |closure| {
            ok(z_get(
                z_session_loan(dialler),
                z_view_keyexpr_loan(&view(ASK_KEPT)),
                null(),
                closure,
                null_mut(),
            ));
            pair.world.turns_to_rest();
            let mut query: z_owned_query_t = std::mem::zeroed();
            ok(z_fifo_handler_query_recv(
                z_fifo_handler_query_loan(&handler),
                &mut query,
            ));
            let mut bytes = payload(SMALL);
            let query_loan = z_query_loan(&query);
            ok(z_query_reply(
                query_loan,
                z_query_keyexpr(query_loan),
                mv(&mut bytes),
                null_mut(),
            ));
            z_query_drop(mv(&mut query));
        })
    });
    ok(z_undeclare_queryable(mv(&mut queryable)));
    z_fifo_handler_query_drop(mv(&mut handler));

    let mut own = serve(dialler, OWN, Some(answer));
    families.count("local-get", || get(pair, OWN, null(), |_| ()));
    ok(z_undeclare_queryable(mv(&mut own)));
}

/// Each entity declared and undeclared.
unsafe fn count_declarations(families: &mut Families, pair: &Pair) {
    let dialler: &z_owned_session_t = &pair.dialler;
    let session = z_session_loan(dialler);
    families.count("keyexpr-declare", || {
        let mut key: z_owned_keyexpr_t = std::mem::zeroed();
        ok(z_declare_keyexpr(
            session,
            &mut key,
            z_view_keyexpr_loan(&view(LATE)),
        ));
        ok(z_undeclare_keyexpr(session, mv(&mut key)));
    });
    families.count("publisher-declare", || {
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        ok(z_declare_publisher(
            session,
            &mut publisher,
            z_view_keyexpr_loan(&view(LATE)),
            null_mut(),
        ));
        ok(z_undeclare_publisher(mv(&mut publisher)));
    });
    families.count("querier-declare", || {
        let mut querier: z_owned_querier_t = std::mem::zeroed();
        ok(z_declare_querier(
            session,
            &mut querier,
            z_view_keyexpr_loan(&view(LATE)),
            null_mut(),
        ));
        ok(z_undeclare_querier(mv(&mut querier)));
    });
    families.count("subscriber-declare", || {
        let mut subscriber = subscribe(dialler, LATE, Some(hear));
        ok(z_undeclare_subscriber(mv(&mut subscriber)));
    });
    families.count("queryable-declare", || {
        let mut queryable = serve(dialler, LATE, Some(answer));
        ok(z_undeclare_queryable(mv(&mut queryable)));
    });
    let token = || {
        let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
        ok(z_liveliness_declare_token(
            session,
            &mut token,
            z_view_keyexpr_loan(&view(ALIVE)),
            null(),
        ));
        token
    };
    families.count("liveliness-token", || {
        ok(z_liveliness_undeclare_token(mv(&mut token())))
    });
    families.count("liveliness-subscriber", || {
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        let mut closure = sample_closure(Some(hear));
        ok(z_liveliness_declare_subscriber(
            session,
            &mut subscriber,
            z_view_keyexpr_loan(&view(ALIVE)),
            mv(&mut closure),
            null_mut(),
        ));
        ok(z_undeclare_subscriber(mv(&mut subscriber)));
    });
}

/// The dialler's get of the tokens the hub holds.
unsafe fn count_liveliness_get(families: &mut Families, pair: &Pair) {
    let hub: &z_owned_session_t = &pair.hub;
    let dialler: &z_owned_session_t = &pair.dialler;
    let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
    ok(z_liveliness_declare_token(
        z_session_loan(hub),
        &mut token,
        z_view_keyexpr_loan(&view(ALIVE)),
        null(),
    ));
    pair.world.turns_to_rest();
    families.count("liveliness-get", || {
        asked(pair, |closure| {
            ok(z_liveliness_get(
                z_session_loan(dialler),
                z_view_keyexpr_loan(&view(ALIVE)),
                closure,
                null_mut(),
            ))
        })
    });
    ok(z_liveliness_undeclare_token(mv(&mut token)));
}

/// What a session answers of itself.
unsafe fn count_session_reads(families: &mut Families, pair: &Pair) {
    let dialler: &z_owned_session_t = &pair.dialler;
    let session = z_session_loan(dialler);
    families.held("timestamp", || {
        let mut stamp: z_timestamp_t = std::mem::zeroed();
        ok(z_timestamp_new(&mut stamp, session));
    });
    families.count("session-ids", || {
        let _ = z_info_zid(session);
        let mut closure: z_owned_closure_zid_t = std::mem::zeroed();
        z_closure_zid(&mut closure, Some(told_zid), None, null_mut());
        ok(z_info_peers_zid(session, mv(&mut closure)));
    });
    families.count("links-list", || {
        let told = TOLD.get();
        let mut closure: z_owned_closure_link_t = std::mem::zeroed();
        z_closure_link(&mut closure, Some(told_link), None, null_mut());
        ok(z_info_links(session, mv(&mut closure), null_mut()));
        assert!(TOLD.get() > told, "the dialler has a link");
    });
    families.count("transports-list", || {
        let told = TOLD.get();
        let mut closure: z_owned_closure_transport_t = std::mem::zeroed();
        z_closure_transport(&mut closure, Some(told_transport), None, null_mut());
        ok(z_info_transports(session, mv(&mut closure)));
        assert!(TOLD.get() > told, "the dialler has a transport");
    });
    families.count("link-events-listener", || {
        let mut closure: z_owned_closure_link_event_t = std::mem::zeroed();
        z_closure_link_event(&mut closure, Some(told_link_event), None, null_mut());
        let mut listener: z_owned_link_events_listener_t = std::mem::zeroed();
        ok(z_declare_link_events_listener(
            session,
            &mut listener,
            mv(&mut closure),
            null_mut(),
        ));
        ok(z_undeclare_link_events_listener(mv(&mut listener)));
    });
    families.count("transport-events-listener", || {
        let mut closure: z_owned_closure_transport_event_t = std::mem::zeroed();
        z_closure_transport_event(&mut closure, Some(told_transport_event), None, null_mut());
        let mut listener: z_owned_transport_events_listener_t = std::mem::zeroed();
        ok(z_declare_transport_events_listener(
            session,
            &mut listener,
            mv(&mut closure),
            null(),
        ));
        ok(z_undeclare_transport_events_listener(mv(&mut listener)));
    });
}

/// The advanced publisher with its cache and its numbers, and the subscriber that recovers.
#[cfg(feature = "advanced")]
unsafe fn count_advanced(families: &mut Families, pair: &Pair) {
    let hub: &z_owned_session_t = &pair.hub;
    let dialler: &z_owned_session_t = &pair.dialler;
    use crate::advanced::*;
    const ADVANCED: &CStr = c"noheap/advanced";
    let publisher = || {
        let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut options);
        options.publisher_options.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
        options.cache.is_enabled = true;
        options.cache.max_samples = 4;
        options.sample_miss_detection.is_enabled = true;
        let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
        ok(ze_declare_advanced_publisher(
            z_session_loan(dialler),
            &mut publisher,
            z_view_keyexpr_loan(&view(ADVANCED)),
            &mut options,
        ));
        publisher
    };
    let subscriber = || {
        let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
        ze_advanced_subscriber_options_default(&mut options);
        options.history.is_enabled = true;
        options.recovery.is_enabled = true;
        let mut closure = sample_closure(Some(hear));
        let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
        ok(ze_declare_advanced_subscriber(
            z_session_loan(hub),
            &mut subscriber,
            z_view_keyexpr_loan(&view(ADVANCED)),
            mv(&mut closure),
            &mut options,
        ));
        subscriber
    };
    let mut hearing = subscriber();
    let mut sending = publisher();
    pair.world.turns_to_rest();
    families.count("advanced-put", || {
        let heard = HEARD.get();
        let mut bytes = payload(SMALL);
        ok(ze_advanced_publisher_put(
            ze_advanced_publisher_loan(&sending),
            mv(&mut bytes),
            null_mut(),
        ));
        pair.world.turns_to_rest();
        assert!(HEARD.get() > heard, "an advanced put is heard");
    });
    ok(ze_undeclare_advanced_publisher(mv(&mut sending)));
    ok(ze_undeclare_advanced_subscriber(mv(&mut hearing)));
    families.count("advanced-publisher-declare", || {
        ok(ze_undeclare_advanced_publisher(mv(&mut publisher())))
    });
    families.count("advanced-subscriber-declare", || {
        ok(ze_undeclare_advanced_subscriber(mv(&mut subscriber())))
    });
}

/// A put over links whose batches are compressed.
#[cfg(feature = "transport_compression")]
unsafe fn count_compressed(families: &mut Families) {
    let on = [("transport/unicast/compression/enabled", "true".to_owned())];
    let pair = Pair::peers(&on);
    let mut subscriber = subscribe(&pair.hub, DATA, Some(hear));
    pair.world.turns_to_rest();
    families.count("link-compressed", || {
        put_heard(&pair, z_view_keyexpr_loan(&view(DATA)), SMALL, |_| ())
    });
    ok(z_undeclare_subscriber(mv(&mut subscriber)));
    pair.end();
}

/// A put to a node: one its own subscriber hears, the node a peer whose client dialled it, and one a
/// router passes from one client to another.
#[cfg(feature = "router-node")]
unsafe fn count_nodes(families: &mut Families) {
    let pair = Pair::met("peer", "client", &[]);
    let mut subscriber = subscribe(&pair.hub, DATA, Some(hear));
    pair.world.turns_to_rest();
    families.count("node-heard", || {
        put_heard(&pair, z_view_keyexpr_loan(&view(DATA)), SMALL, |_| ())
    });
    ok(z_undeclare_subscriber(mv(&mut subscriber)));
    pair.end();

    let pair = Pair::met("router", "client", &[]);
    let receiver = pair.world.opened(
        &[
            ("mode", "\"client\"".to_owned()),
            ("connect/endpoints", format!("[{:?}]", World::locator(0))),
        ],
        "the client that hears",
    );
    pair.world.turns_to_rest();
    let mut subscriber = subscribe(&receiver, DATA, Some(hear));
    pair.world.turns_to_rest();
    families.count("router-transit", || {
        put_heard(&pair, z_view_keyexpr_loan(&view(DATA)), SMALL, |_| ())
    });
    ok(z_undeclare_subscriber(mv(&mut subscriber)));
    pair.world.let_go([receiver]);
    pair.end();
}

/// Sending between peers allocates nothing after open, nor do the readers of what is there. Turned red
/// by a round of a family held here that takes a block.
#[test]
fn sending_allocates_nothing_after_open() {
    read(Families::new(Whose::ThisThread, false));
}

/// The reading of every family, one line each.
#[test]
#[ignore = "reads the families that allocate too, for their figures; run with --nocapture"]
fn allocations_after_open_are_counted_per_operation_family() {
    read(Families::new(Whose::ThisThread, true));
}

/// Read the families, and require those held at none to be there.
fn read(mut families: Families) {
    // SAFETY: every value is made by its door and dropped or closed once.
    unsafe {
        count_values(&mut families);

        let pair = Pair::peers(&[]);
        let mut subscriber = subscribe(&pair.hub, DATA, Some(hear));
        pair.world.turns_to_rest();
        families.held("idle", || pair.world.turns_to_rest());
        count_puts(&mut families, &pair);
        count_receives(&mut families, &pair);
        count_gets(&mut families, &pair);
        count_declarations(&mut families, &pair);
        count_liveliness_get(&mut families, &pair);
        count_session_reads(&mut families, &pair);
        #[cfg(feature = "advanced")]
        count_advanced(&mut families, &pair);
        ok(z_undeclare_subscriber(mv(&mut subscriber)));
        pair.end();

        if families.wide() {
            #[cfg(feature = "router-node")]
            count_nodes(&mut families);
            #[cfg(feature = "transport_compression")]
            count_compressed(&mut families);
        }
    }
    families.end();
}
