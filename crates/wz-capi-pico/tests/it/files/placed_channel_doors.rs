// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The channels a program places in its own memory (`zext_channel_*`), fed by sessions: a
//! queryable whose callback is a query channel the program answers as queries come, a get whose
//! callback is a reply channel, and a subscriber whose callback is a ring. Every call is an
//! exported symbol, as a C program makes it (`docs/design/zext-channels-in-program-memory.md`).
//! A receive that waits on one thread for what another hands over is the subject of the
//! channel's own tests; here every receive finds its answer already there.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "placed-channels",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::cell::{Cell, RefCell};
use std::ffi::{c_ulong, c_void, CStr};
use std::sync::Arc;

use wz_capi_pico::placed_channel::{
    zext_channel_counts_t, zext_channel_full_t, zext_channel_options_default,
    zext_channel_options_t, zext_channel_query_drop, zext_channel_query_loan,
    zext_channel_query_move, zext_channel_query_new_in, zext_channel_query_try_recv,
    zext_channel_reply_drop, zext_channel_reply_get_counts, zext_channel_reply_loan,
    zext_channel_reply_move, zext_channel_reply_new_in, zext_channel_reply_try_recv,
    zext_channel_sample_drop, zext_channel_sample_get_counts, zext_channel_sample_loan,
    zext_channel_sample_move, zext_channel_sample_new_in, zext_channel_sample_recv,
    zext_channel_sample_try_recv, zext_channel_storage_held, zext_loaned_channel_query_t,
    zext_owned_channel_query_t, zext_owned_channel_reply_t, zext_owned_channel_sample_t,
    ZEXT_CHANNEL_FULL_DROP_OLDEST, ZEXT_CHANNEL_FULL_REFUSE,
};
use wz_capi_pico::platform::{z_clock_advance_ms, z_clock_now, z_clock_t};
use wz_capi_pico::query::{
    z_declare_queryable, z_owned_closure_query_t, z_owned_query_t, z_owned_queryable_t,
    z_query_drop, z_query_keyexpr, z_query_loan, z_query_move, z_query_reply, z_queryable_drop,
    z_queryable_move,
};
use wz_capi_pico::result::{Z_RES_CHANNEL_CLOSED, Z_RES_CHANNEL_NODATA};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_bytes_to_slice, z_closure_query_move,
    z_closure_reply_move, z_closure_sample_move, z_config_default, z_declare_subscriber, z_get,
    z_get_options_default, z_get_options_t, z_loaned_bytes_t, z_owned_bytes_t,
    z_owned_closure_reply_t, z_owned_closure_sample_t, z_owned_config_t, z_owned_reply_t,
    z_owned_sample_t, z_owned_session_t, z_owned_slice_t, z_owned_subscriber_t, z_put,
    z_put_options_default, z_put_options_t, z_query_consolidation_none, z_reply_drop, z_reply_loan,
    z_reply_move, z_reply_ok, z_sample_drop, z_sample_loan, z_sample_move, z_sample_payload,
    z_session_loan, z_slice_data, z_slice_drop, z_slice_len, z_slice_loan, z_slice_move,
    z_subscriber_drop, z_subscriber_move, z_view_keyexpr_from_str, z_view_keyexpr_loan,
    z_view_keyexpr_t, ZResult, Z_OK,
};

use crate::streams::Streams;
use crate::world::{Node, World};

const KEY: &CStr = c"demo/placed";

/// World time past a declaration by which the other session holds it: a few turns.
const DECLARED_MS: u64 = 100;

/// Storage a program hands over, aligned as the doors ask, larger than any channel here needs.
#[repr(C, align(16))]
struct Storage([u8; 16 * 1024]);

impl Storage {
    fn boxed() -> Box<Self> {
        Box::new(Self([0; 16 * 1024]))
    }

    fn at(&mut self) -> *mut c_void {
        self.0.as_mut_ptr().cast()
    }
}

/// The bytes of an element the channels here reserve: more than any element they keep holds, and
/// few enough that their reservations leave the sessions beside them the arena they need.
const ELEMENT_BYTES: usize = 1024;

unsafe fn options(capacity: usize, full: zext_channel_full_t) -> zext_channel_options_t {
    let mut options: zext_channel_options_t = std::mem::zeroed();
    options.struct_size = std::mem::size_of::<zext_channel_options_t>();
    zext_channel_options_default(&mut options);
    options.capacity = capacity;
    options.full = full;
    options.element_bytes = ELEMENT_BYTES;
    options
}

unsafe fn counts_struct() -> zext_channel_counts_t {
    let mut counts: zext_channel_counts_t = std::mem::zeroed();
    counts.struct_size = std::mem::size_of::<zext_channel_counts_t>();
    counts
}

/// A reading of the monotonic clock `ms` ahead.
unsafe fn deadline_in(ms: c_ulong) -> z_clock_t {
    let mut at = z_clock_now();
    z_clock_advance_ms(&mut at, ms);
    at
}

unsafe fn key() -> z_view_keyexpr_t {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, KEY.as_ptr()), Z_OK);
    ke
}

unsafe fn payload(text: &CStr) -> z_owned_bytes_t {
    let mut bytes: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut bytes, text.as_ptr()), Z_OK);
    bytes
}

/// The text of a payload, copied out.
unsafe fn text_of(bytes: *const z_loaned_bytes_t) -> String {
    assert!(!bytes.is_null(), "a payload");
    let mut slice: z_owned_slice_t = std::mem::zeroed();
    assert_eq!(z_bytes_to_slice(bytes, &mut slice), Z_OK);
    let loaned = z_slice_loan(&slice);
    // A slice of no bytes starts nowhere.
    let bytes = match z_slice_len(loaned) {
        0 => &[],
        len => std::slice::from_raw_parts(z_slice_data(loaned), len),
    };
    let text = String::from_utf8_lossy(bytes).into_owned();
    z_slice_drop(z_slice_move(&mut slice));
    text
}

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// A listening session of `world` and a session that dialled it, each with its link up.
unsafe fn two_sessions(world: &World, streams: &Arc<Streams>) -> (Node, Node) {
    let listener = streams.open_listening(world, &mut config());
    let dialer = streams.open_dialling(world, &mut config());
    world.until("both links to come up", || {
        world.faces_up(&listener) > 0 && world.faces_up(&dialer) > 0
    });
    (listener, dialer)
}

/// The program's side of a query channel: it answers each query the channel holds with
/// `replies` in order and lets it go, as often as it is asked to serve.
struct Answering {
    channel: *const zext_loaned_channel_query_t,
    replies: &'static [&'static CStr],
    answered: Cell<usize>,
    /// What the last receive answered once the channel held nothing more.
    end: Cell<ZResult>,
}

impl Answering {
    /// Answer every query the channel holds now.
    ///
    /// # Safety
    /// The channel's handle is live.
    unsafe fn serve(&self) {
        loop {
            let mut query: z_owned_query_t = std::mem::zeroed();
            match zext_channel_query_try_recv(self.channel, &mut query) {
                Z_OK => {
                    let loaned = z_query_loan(&query);
                    for reply in self.replies {
                        let mut bytes = payload(reply);
                        assert_eq!(
                            z_query_reply(
                                loaned,
                                z_query_keyexpr(loaned),
                                z_bytes_move(&mut bytes),
                                std::ptr::null()
                            ),
                            Z_OK
                        );
                    }
                    // Letting the copy go is what ends the query with its final.
                    z_query_drop(z_query_move(&mut query));
                    self.answered.set(self.answered.get() + 1);
                }
                other => {
                    self.end.set(other);
                    return;
                }
            }
        }
    }
}

/// How the reply channel of a get is read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Read {
    /// Each reply as it arrives, with a receive that waits until a deadline.
    AsTheyArrive,
    /// Only once the get has ended and the channel is closed.
    AfterTheClose,
}

/// Ask `KEY` once on `session` with a reply channel of `capacity` places in `storage`, refusing
/// when full, the queryable's program serving at each turn of `world`; the payloads received
/// until the channel answered closed, and its counts then.
unsafe fn ask(
    world: &World,
    answering: &Answering,
    session: &z_owned_session_t,
    storage: &mut Storage,
    capacity: usize,
    read: Read,
) -> (Vec<String>, zext_channel_counts_t) {
    let mut callback: z_owned_closure_reply_t = std::mem::zeroed();
    let mut handle: zext_owned_channel_reply_t = std::mem::zeroed();
    assert!(!zext_channel_storage_held(storage.at()));
    assert_eq!(
        zext_channel_reply_new_in(
            &mut callback,
            &mut handle,
            storage.at(),
            std::mem::size_of::<Storage>(),
            &options(capacity, ZEXT_CHANNEL_FULL_REFUSE)
        ),
        Z_OK
    );
    let ke = key();
    let mut get_options: z_get_options_t = std::mem::zeroed();
    z_get_options_default(&mut get_options);
    get_options.timeout_ms = 5_000;
    // Every reply is on one key, of which the default consolidation keeps the latest alone.
    get_options.consolidation = z_query_consolidation_none();
    assert_eq!(
        z_get(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            std::ptr::null(),
            z_closure_reply_move(&mut callback),
            &mut get_options
        ),
        Z_OK
    );
    let channel = zext_channel_reply_loan(&handle);
    let received = RefCell::new(Vec::new());
    // Each reply the channel holds now, read and let go; whether the channel answered closed.
    let drain = |empty_is_open: bool| -> bool {
        loop {
            let mut reply: z_owned_reply_t = std::mem::zeroed();
            match zext_channel_reply_try_recv(channel, &mut reply) {
                Z_OK => {
                    received
                        .borrow_mut()
                        .push(text_of(z_sample_payload(z_reply_ok(z_reply_loan(&reply)))));
                    z_reply_drop(z_reply_move(&mut reply));
                }
                Z_RES_CHANNEL_CLOSED => return true,
                Z_RES_CHANNEL_NODATA if empty_is_open => return false,
                other => panic!("a receive answered {other} before the get ended"),
            }
        }
    };
    match read {
        Read::AsTheyArrive => world.until("the get to end, its replies read as they came", || {
            answering.serve();
            drain(true)
        }),
        Read::AfterTheClose => {
            world.until("the get to end", || {
                answering.serve();
                let mut counts = counts_struct();
                assert_eq!(zext_channel_reply_get_counts(channel, &mut counts), Z_OK);
                counts.closed
            });
            assert!(drain(false), "an ended get's channel answers closed");
        }
    }
    let received = received.into_inner();
    let mut counts = counts_struct();
    assert_eq!(zext_channel_reply_get_counts(channel, &mut counts), Z_OK);
    zext_channel_reply_drop(zext_channel_reply_move(&mut handle));
    assert!(
        !zext_channel_storage_held(storage.at()),
        "the ended get and the dropped handle give the storage back"
    );
    (received, counts)
}

/// Two sessions, the listener's queryable on `KEY` a query channel its program answers with
/// `replies` at each turn, and `asking` run with the dialler once a get of it is answered. The
/// queryable's drop closes the query channel, which the program's next receive answers.
unsafe fn with_a_placed_queryable(
    replies: &'static [&'static CStr],
    asking: impl FnOnce(&World, &Answering, &z_owned_session_t, &mut Storage),
) {
    let world = World::new();
    let streams = Streams::new();
    let (responder, getter) = two_sessions(&world, &streams);
    let mut query_storage = Storage::boxed();
    let mut callback: z_owned_closure_query_t = std::mem::zeroed();
    let mut queries: zext_owned_channel_query_t = std::mem::zeroed();
    assert_eq!(
        zext_channel_query_new_in(
            &mut callback,
            &mut queries,
            query_storage.at(),
            std::mem::size_of::<Storage>(),
            &options(4, ZEXT_CHANNEL_FULL_REFUSE)
        ),
        Z_OK
    );
    let ke = key();
    let mut queryable: z_owned_queryable_t = std::mem::zeroed();
    assert_eq!(
        z_declare_queryable(
            z_session_loan(&*responder),
            &mut queryable,
            z_view_keyexpr_loan(&ke),
            z_closure_query_move(&mut callback),
            std::ptr::null()
        ),
        Z_OK
    );
    let answering = Answering {
        channel: zext_channel_query_loan(&queries),
        replies,
        answered: Cell::new(0),
        end: Cell::new(Z_OK),
    };
    let mut reply_storage = Storage::boxed();
    // A get that goes out before the dialler has heard of the queryable ends with nothing.
    world.for_ms(DECLARED_MS);
    let (received, _) = ask(
        &world,
        &answering,
        &getter,
        &mut reply_storage,
        8,
        Read::AsTheyArrive,
    );
    assert!(
        !received.is_empty(),
        "no get was answered, so nothing below measures the channels"
    );
    asking(&world, &answering, &getter, &mut reply_storage);
    z_queryable_drop(z_queryable_move(&mut queryable));
    answering.serve();
    assert!(answering.answered.get() >= 1);
    assert_eq!(
        answering.end.get(),
        Z_RES_CHANNEL_CLOSED,
        "the queryable's drop closes its channel"
    );
    zext_channel_query_drop(zext_channel_query_move(&mut queries));
    assert!(!zext_channel_storage_held(query_storage.at()));
    world.close(getter);
    world.close(responder);
}

/// A get whose replies go to a reply channel receives every reply the queryable's program sent,
/// in order, and then the close the get's end makes. Turned red by a reply channel that loses a
/// reply, a get end that does not close it, or a query channel whose kept query cannot answer.
#[test]
fn a_get_through_placed_channels_receives_every_reply_then_the_close() {
    let _program = crate::programs::admit();
    // SAFETY: every pointer is a live local or a boxed storage that outlives its channel.
    unsafe {
        with_a_placed_queryable(&[c"1", c"2", c"3"], |world, answering, getter, storage| {
            let (received, counts) = ask(world, answering, getter, storage, 4, Read::AsTheyArrive);
            assert_eq!(received, ["1", "2", "3"]);
            assert_eq!((counts.taken, counts.refused, counts.dropped), (3, 0, 0));
            assert_eq!((counts.held, counts.not_kept), (0, 0));
            assert!(counts.closed);
        });
    }
}

/// A reply channel of one place, read only after the get has ended, holds the first reply and
/// refuses the two after it, counted. Turned red by a full channel that waits, evicts, or
/// refuses unseen.
#[test]
fn a_full_reply_channel_refuses_what_it_cannot_hold() {
    let _program = crate::programs::admit();
    // SAFETY: every pointer is a live local or a boxed storage that outlives its channel.
    unsafe {
        with_a_placed_queryable(&[c"1", c"2", c"3"], |world, answering, getter, storage| {
            let (received, counts) = ask(world, answering, getter, storage, 1, Read::AfterTheClose);
            assert_eq!(received, ["1"]);
            assert_eq!((counts.taken, counts.refused, counts.most_held), (1, 2, 1));
            assert_eq!(counts.capacity, 1);
        });
    }
}

unsafe fn put(session: &z_owned_session_t, text: &CStr) {
    let ke = key();
    let mut bytes = payload(text);
    let mut options: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut options);
    assert_eq!(
        z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            z_bytes_move(&mut bytes),
            &options
        ),
        Z_OK
    );
}

/// A subscriber whose callback is a ring of two places, left unread while five samples arrive,
/// holds the newest two and counts the three it dropped; the subscriber's drop closes it. Turned
/// red by a ring that refuses the newest, or a subscriber drop that leaves the receive waiting.
#[test]
fn a_subscriber_through_a_placed_ring_keeps_the_newest() {
    let _program = crate::programs::admit();
    // SAFETY: every pointer is a live local or the boxed storage, which outlives the channel.
    unsafe {
        let world = World::new();
        let streams = Streams::new();
        let (publisher, subscriber_session) = two_sessions(&world, &streams);
        let mut storage = Storage::boxed();
        let mut callback: z_owned_closure_sample_t = std::mem::zeroed();
        let mut handle: zext_owned_channel_sample_t = std::mem::zeroed();
        assert_eq!(
            zext_channel_sample_new_in(
                &mut callback,
                &mut handle,
                storage.at(),
                std::mem::size_of::<Storage>(),
                &options(2, ZEXT_CHANNEL_FULL_DROP_OLDEST)
            ),
            Z_OK
        );
        let ke = key();
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&*subscriber_session),
                &mut subscriber,
                z_view_keyexpr_loan(&ke),
                z_closure_sample_move(&mut callback),
                std::ptr::null()
            ),
            Z_OK
        );
        let channel = zext_channel_sample_loan(&handle);
        // A sample the channel handed over, read and dropped once.
        let take = |sample: &mut z_owned_sample_t| -> String {
            let text = text_of(z_sample_payload(z_sample_loan(sample)));
            z_sample_drop(z_sample_move(sample));
            text
        };
        // A put that goes out before the publisher has heard of the subscriber reaches nobody.
        world.for_ms(DECLARED_MS);
        put(&publisher, c"warm");
        let heard = Cell::new(false);
        world.until(
            "the warm sample, without which nothing below measures the ring",
            || {
                let mut sample: z_owned_sample_t = std::mem::zeroed();
                while zext_channel_sample_try_recv(channel, &mut sample) == Z_OK {
                    assert_eq!(take(&mut sample), "warm");
                    heard.set(true);
                }
                heard.get()
            },
        );
        let mut before = counts_struct();
        assert_eq!(zext_channel_sample_get_counts(channel, &mut before), Z_OK);
        for text in [c"1", c"2", c"3", c"4", c"5"] {
            put(&publisher, text);
        }
        world.until("the five samples", || {
            let mut now = counts_struct();
            assert_eq!(zext_channel_sample_get_counts(channel, &mut now), Z_OK);
            now.taken >= before.taken + 5
        });
        // Whatever else the puts would deliver has arrived by now.
        world.for_ms(DECLARED_MS);
        let mut counts = counts_struct();
        assert_eq!(zext_channel_sample_get_counts(channel, &mut counts), Z_OK);
        assert_eq!(
            counts.taken,
            before.taken + 5,
            "no warm sample arrives late"
        );
        assert_eq!(counts.dropped, before.dropped + 3);
        assert_eq!((counts.held, counts.refused), (2, 0));
        let mut received = Vec::new();
        let mut sample: z_owned_sample_t = std::mem::zeroed();
        while zext_channel_sample_try_recv(channel, &mut sample) == Z_OK {
            received.push(take(&mut sample));
        }
        assert_eq!(received, ["4", "5"]);
        z_subscriber_drop(z_subscriber_move(&mut subscriber));
        let deadline = deadline_in(5_000);
        assert_eq!(
            zext_channel_sample_recv(channel, &mut sample, &deadline),
            Z_RES_CHANNEL_CLOSED,
            "the subscriber's drop closes its channel"
        );
        zext_channel_sample_drop(zext_channel_sample_move(&mut handle));
        assert!(!zext_channel_storage_held(storage.at()));
        world.close(subscriber_session);
        world.close(publisher);
    }
}
