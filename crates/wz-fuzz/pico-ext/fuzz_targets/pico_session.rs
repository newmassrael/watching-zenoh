// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The doors that take a session, on a session the program drives and times, fed what its one
//! peer sends: a session opened with its declarations (`zext_open`) over a transport the
//! program supplies, stepped on the program's cycle (`zext_session_step` with its report,
//! `zext_session_task_*`) on a time base the target moves (`zext_time_base_*`), and asked in turn
//! what it holds again (`zext_session_redeclare`, `zext_*_redeclare`), where its token stands
//! (`zext_liveliness_token_get_state`), its links and its memory (`zext_session_get_links`,
//! `zext_session_get_memory*`), what its peers declare (`zext_*_declaration_listener`), writes with what the
//! program states beside them (`zext_put`, `zext_delete`, `zext_publisher_put`,
//! `zext_publisher_delete`, `zext_declare_publisher`), its publisher's settings
//! (`zext_publisher_get_settings`, `zext_publisher_set_settings`, `zext_publisher_get_encoding`), its
//! resource snapshot (`zext_snapshot_*`), and the node each sample and query came from
//! (`zext_sample_get_link_peer`, `zext_query_get_link_peer`). The harness is `wz_fuzz_pico_ext::far_end`.
//!
//! Input: the operations, each a unit behind its two-byte little-endian length whose first byte
//! chooses it and whose rest are its arguments:
//!
//! | op % 13 | operation |
//! |---------|-----------|
//! | 0       | the rest, as the network messages of a Frame the far end sends (reliable when `op / 13` is even) |
//! | 1       | the rest, as a transport message the far end sends |
//! | 2       | a step, with its report into a struct cut short by `arg` (one byte, modulo 3) |
//! | 3       | the program's time moves on by `arg` milliseconds (two bytes) |
//! | 4       | the session's declarations told again, or the subscriber's, the queryable's or the token's (`arg` modulo 4) |
//! | 5       | the token's state |
//! | 6       | the session's links and its memory, every row |
//! | 7       | a watch of what the peers declare: of kind `arg` (modulo 6), keyed on the rest when bit 2 of the byte after is set; or the oldest dropped when bit 0 is |
//! | 8       | a put or a delete with publication options the next bytes state, the payload the rest |
//! | 9       | the publisher's settings read and set from the next bytes, its encoding read, and a put or delete through it |
//! | 10      | a resource snapshot: the source set or cleared, a poll, the record read into `arg` bytes |
//! | 11      | the task doors of a session the program drives |
//! | 12      | a publisher declared to one node (the far end, a node the next 16 bytes name, or none) and undeclared |
//!
//! Held beside not crashing and the harness's own promises: each door but the writes answers a
//! code its documentation states, and the one the case calls for where it names one (a struct short of its
//! own, a row past the last, a task of a session the program drives); a step's report is written
//! only when the step answered `Z_OK`; the session counts no link it accepted and no more dialled
//! links than its one; the token's phase is one the header names; a watch is told events of the
//! kind it watches, in a struct of its size, a key whose length is zero exactly where it is null,
//! a node of no more than 16 bytes and a phase the header names, and its `drop(context)` runs once,
//! by its drop or at its refusal; a write's report states an outcome the header names; a
//! publisher's settings once set read back as set; a snapshot is read whole once one was taken and
//! refused into a buffer short of it; each sample and query the session hands on names the far end
//! or no node.

#![no_main]

use std::cell::Cell;
use std::ffi::{c_char, c_void, CStr};

use libfuzzer_sys::fuzz_target;
use wz_capi_pico::closures::{
    zext_closure_declaration_event, zext_closure_declaration_event_move,
    zext_declaration_event_t as Lent, zext_owned_closure_declaration_event_t,
};
use wz_capi_pico::decl_watch::*;
use wz_capi_pico::encoding_parts::zext_encoding_parts_t;
use wz_capi_pico::entity_kind::{
    ZEXT_ENTITY_LIVELINESS_TOKEN, ZEXT_ENTITY_QUERYABLE, ZEXT_ENTITY_SUBSCRIBER,
};
use wz_capi_pico::link_facts::*;
use wz_capi_pico::link_peer::{zext_query_get_link_peer, zext_sample_get_link_peer};
use wz_capi_pico::liveliness::{z_liveliness_token_loan, z_owned_liveliness_token_t};
use wz_capi_pico::open_declared::*;
use wz_capi_pico::publication::*;
use wz_capi_pico::publisher_settings::*;
use wz_capi_pico::redeclare::*;
use wz_capi_pico::result::{
    ZResult, ZEXT_ERR_APP_DRIVEN, ZEXT_ERR_NOT_FOUND, ZEXT_ERR_POLICY_OFF, ZEXT_ERR_UNSUPPORTED,
    Z_EINVAL, Z_ERR_GENERIC, Z_ERR_NULL, Z_ERR_OVERFLOW, Z_ERR_SESSION_CLOSED,
    Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
};
use wz_capi_pico::session_memory::*;
use wz_capi_pico::session_step::{zext_session_step, zext_session_step_report_t};
use wz_capi_pico::session_task::*;
use wz_capi_pico::snapshot::*;
use wz_capi_pico::token_state::*;
use wz_capi_pico::zid::z_id_t;
use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_move, z_closure_query, z_closure_query_move, z_closure_sample,
    z_closure_sample_move, z_loaned_query_t, z_loaned_sample_t, z_owned_bytes_t,
    z_owned_closure_query_t, z_owned_closure_sample_t, z_owned_publisher_t, z_owned_queryable_t,
    z_owned_subscriber_t, z_publisher_loan, z_publisher_move, z_query_keyexpr, z_queryable_loan,
    z_sample_payload, z_subscriber_loan, z_undeclare_publisher, z_view_keyexpr_from_str,
    z_view_keyexpr_from_substr, z_view_keyexpr_loan, z_view_keyexpr_t,
};
use wz_fuzz_pico_ext::far_end::{far_zid, FarEnd};
use wz_fuzz_pico_ext::{stated, Reader};
use wz_host_test_support::fed_input::units;

/// The keys the session declares on as it opens.
const EVERY: &CStr = c"**";
const PUBLISHED: &CStr = c"demo/fuzz/pub";
const TOKEN: &CStr = c"demo/fuzz/token";

/// The most watches one input keeps at once.
const WATCHES: usize = 4;

/// What the session handed the program.
#[derive(Default)]
struct Seen {
    samples: Cell<usize>,
    queries: Cell<usize>,
}

/// Hold the node a door says something came from: the far end, or no node it can name.
fn from_far_end(door: &str, rc: ZResult, id: &z_id_t) {
    stated(door, rc, &[Z_OK, Z_EINVAL, ZEXT_ERR_UNSUPPORTED]);
    if rc == Z_OK {
        assert_eq!(
            id.id,
            far_zid().id,
            "{door}: names a node other than the far end"
        );
    }
}

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let seen = &*(context as *const Seen);
    assert!(
        !z_sample_payload(sample).is_null(),
        "a sample handed on has no payload"
    );
    let mut id = z_id_t { id: [0xEE; 16] };
    from_far_end(
        "sample_link_peer",
        zext_sample_get_link_peer(sample, &mut id),
        &id,
    );
    seen.samples.set(seen.samples.get() + 1);
}

unsafe extern "C" fn on_query(query: *const z_loaned_query_t, context: *mut c_void) {
    let seen = &*(context as *const Seen);
    assert!(
        !z_query_keyexpr(query).is_null(),
        "a query handed on has no key"
    );
    let mut id = z_id_t { id: [0xEE; 16] };
    from_far_end(
        "query_link_peer",
        zext_query_get_link_peer(query, &mut id),
        &id,
    );
    seen.queries.set(seen.queries.get() + 1);
}

/// What one watch was told, and whether its context was let go.
struct Watch {
    entity: u8,
    events: Cell<usize>,
    drops: Cell<usize>,
}

unsafe extern "C" fn on_declared(event: *const Lent, context: *mut c_void) {
    let watch = &*(context as *const Watch);
    assert_eq!(
        watch.drops.get(),
        0,
        "a watch was told an event after its drop"
    );
    assert!(!event.is_null(), "a watch was told a null event");
    let event = &*event.cast::<zext_declaration_event_t>();
    assert_eq!(
        event.struct_size,
        core::mem::size_of::<zext_declaration_event_t>(),
        "a watch's event states a size other than its struct's"
    );
    assert!(
        event.kind <= ZEXT_DECLARATION_LOST,
        "a watch's event of kind {}",
        event.kind
    );
    assert_eq!(
        event.entity, watch.entity,
        "a watch of kind {} told of kind {}",
        watch.entity, event.entity
    );
    assert!(
        usize::from(event.zid_len) <= event.zid.len(),
        "a node of {} bytes",
        event.zid_len
    );
    assert!(
        event.phase <= ZEXT_DECLARATION_PHASE_LIVE,
        "a watch's event in phase {}",
        event.phase
    );
    if event.keyexpr.is_null() {
        assert_eq!(
            event.keyexpr_len, 0,
            "a watch's event with no key states a length"
        );
    } else {
        let key = core::slice::from_raw_parts(event.keyexpr.cast::<u8>(), event.keyexpr_len);
        assert!(
            core::str::from_utf8(key).is_ok(),
            "a watch's event names a key that is not UTF-8"
        );
    }
    watch.events.set(watch.events.get() + 1);
}

unsafe extern "C" fn on_watch_drop(context: *mut c_void) {
    let watch = &*(context as *const Watch);
    watch.drops.set(watch.drops.get() + 1);
}

/// What the snapshot source answers.
#[derive(Default)]
struct Source {
    reading: Cell<[u8; 32]>,
    says: Cell<bool>,
    /// How many times it was set, and let go of.
    sets: Cell<u32>,
    drops: Cell<u32>,
}

unsafe extern "C" fn read_source(out: *mut zext_resource_reading_t, context: *mut c_void) -> i8 {
    let source = &*(context as *const Source);
    if !source.says.get() {
        return 1;
    }
    let out = &mut *out;
    let bytes = source.reading.get();
    out.available = u16::from_le_bytes([bytes[0], bytes[13]]);
    out.cpu_permille = u16::from_le_bytes([bytes[1], bytes[2]]);
    out.tasks = u16::from_le_bytes([bytes[3], bytes[4]]);
    out.heap_in_use = u64::from_le_bytes(bytes[5..13].try_into().expect("eight bytes"));
    out.reserved = u16::from(bytes[14]);
    0
}

unsafe extern "C" fn drop_source(context: *mut c_void) {
    let source = &*(context as *const Source);
    source.drops.set(source.drops.get() + 1);
}

/// A view of a key the program holds for the call.
fn view(key: &CStr) -> z_view_keyexpr_t {
    let mut view: z_view_keyexpr_t = unsafe { core::mem::zeroed() };
    // SAFETY: `key` is NUL-terminated and outlives the view's use.
    assert_eq!(
        unsafe { z_view_keyexpr_from_str(&mut view, key.as_ptr()) },
        Z_OK
    );
    view
}

/// The entities the session is opened with, and the closures their declarations move in, at
/// places that stay while it stands: `zext_open` reads each moved closure through the
/// declaration's pointer, after `declarations` has returned.
struct Entities {
    seen: Box<Seen>,
    samples: Box<z_owned_closure_sample_t>,
    queries: Box<z_owned_closure_query_t>,
    subscriber: Box<z_owned_subscriber_t>,
    queryable: Box<z_owned_queryable_t>,
    publisher: Box<z_owned_publisher_t>,
    token: Box<z_owned_liveliness_token_t>,
    keys: Box<[z_view_keyexpr_t; 3]>,
}

impl Entities {
    fn new() -> Self {
        // SAFETY: zeroed handles are the gravestones the declarations write over.
        unsafe {
            Self {
                seen: Box::default(),
                samples: Box::new(core::mem::zeroed()),
                queries: Box::new(core::mem::zeroed()),
                subscriber: Box::new(core::mem::zeroed()),
                queryable: Box::new(core::mem::zeroed()),
                publisher: Box::new(core::mem::zeroed()),
                token: Box::new(core::mem::zeroed()),
                keys: Box::new([view(EVERY), view(PUBLISHED), view(TOKEN)]),
            }
        }
    }

    /// The declarations of a subscriber and a queryable on every key, a publisher and a token.
    fn declarations(&mut self) -> [zext_declaration_t; 4] {
        let context = &*self.seen as *const Seen as *mut c_void;
        let size = core::mem::size_of::<zext_declaration_t>();
        // SAFETY: every closure is written before it is moved; each closure, handle and key is a
        // place of `self`, which outlives the session.
        unsafe {
            assert_eq!(
                z_closure_sample(&mut *self.samples, Some(on_sample), None, context),
                Z_OK
            );
            assert_eq!(
                z_closure_query(&mut *self.queries, Some(on_query), None, context),
                Z_OK
            );
            let every = z_view_keyexpr_loan(&self.keys[0]);
            let one = |kind, keyexpr, data| zext_declaration_t {
                struct_size: size,
                reserved_size: [0; 8 - core::mem::size_of::<usize>()],
                kind,
                reserved_kind: [0; 7],
                keyexpr,
                data,
            };
            [
                one(
                    ZEXT_DECLARE_SUBSCRIBER,
                    every,
                    zext_declaration_data_t {
                        subscriber: zext_declaration_subscriber_t {
                            callback: z_closure_sample_move(&mut *self.samples),
                            options: core::ptr::null(),
                            entity: &mut *self.subscriber,
                        },
                    },
                ),
                one(
                    ZEXT_DECLARE_QUERYABLE,
                    every,
                    zext_declaration_data_t {
                        queryable: zext_declaration_queryable_t {
                            callback: z_closure_query_move(&mut *self.queries),
                            options: core::ptr::null(),
                            entity: &mut *self.queryable,
                        },
                    },
                ),
                one(
                    ZEXT_DECLARE_PUBLISHER,
                    z_view_keyexpr_loan(&self.keys[1]),
                    zext_declaration_data_t {
                        publisher: zext_declaration_publisher_t {
                            options: core::ptr::null(),
                            entity: &mut *self.publisher,
                        },
                    },
                ),
                one(
                    ZEXT_DECLARE_TOKEN,
                    z_view_keyexpr_loan(&self.keys[2]),
                    zext_declaration_data_t {
                        token: zext_declaration_token_t {
                            options: core::ptr::null(),
                            entity: &mut *self.token,
                        },
                    },
                ),
            ]
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let mut entities = Entities::new();
    let mut declarations = entities.declarations();
    // SAFETY: the declarations are as `zext_open` reads them, their places in `entities`.
    let mut far = unsafe { FarEnd::open(&mut declarations, &[(c"targeted-publication", c"on")]) };

    let mut watches: Vec<(Box<Watch>, zext_owned_declaration_listener_t)> = Vec::new();
    let mut ended: Vec<Box<Watch>> = Vec::new();
    let source = Box::new(Source::default());
    let mut snapshots = false;

    for unit in units(data) {
        let Some((&op, rest)) = unit.split_first() else {
            continue;
        };
        let mut a = Reader::new(rest);
        match op % 13 {
            0 => far.message(rest, (op / 13) % 2 == 0),
            1 => far.raw(rest),
            2 => step_report(&mut far, a.u8() % 3),
            3 => far.advance(u64::from(a.u16())),
            4 => redeclare(&far, &entities, a.u8() % 4),
            5 => token_state(&far, &entities),
            6 => links_and_memory(&far),
            7 => watch(&far, &mut watches, &mut ended, &mut a),
            8 => write(&far, &mut a),
            9 => publisher(&far, &entities, &mut a),
            10 => snapshot(&far, &source, &mut snapshots, &mut a),
            11 => tasks(&far),
            _ => declare_to(&far, &mut a),
        }
    }

    for (watch, mut owned) in watches.drain(..) {
        // SAFETY: a watch this input declared, dropped once.
        unsafe { zext_undeclare_declaration_listener(zext_declaration_listener_move(&mut owned)) };
        assert_eq!(
            watch.drops.get(),
            1,
            "a watch's drop(context) did not run once by its drop"
        );
        ended.push(watch);
    }
    // SAFETY: the declarations the session was opened with.
    unsafe { far.close(&mut declarations) };
    for watch in &ended {
        assert_eq!(
            watch.drops.get(),
            1,
            "a watch's drop(context) ran {} times",
            watch.drops.get()
        );
    }
    // SAFETY: a null source; the snapshot reads none after this.
    assert_eq!(
        unsafe { zext_snapshot_set_source(None, None, core::ptr::null_mut()) },
        Z_OK
    );
    assert_eq!(source.drops.get(), source.sets.get());
    drop(source);
    drop(entities);
});

fn step_report(far: &mut FarEnd, cut: u8) {
    let mut report = zext_session_step_report_t {
        struct_size: core::mem::size_of::<zext_session_step_report_t>() - usize::from(cut),
        next_due_ms: u32::MAX,
        sends_not_made: u32::MAX,
        writes_not_sent: u32::MAX,
        faces_up: u16::MAX,
        reserved: u16::MAX,
    };
    // SAFETY: the session is live; `report` is writable for its size.
    let rc = unsafe { zext_session_step(far.session(), 0, &mut report) };
    stated(
        "session_step with a report",
        rc,
        &[Z_OK, Z_EINVAL, Z_ERR_SESSION_CLOSED],
    );
    if cut > 0 {
        assert_eq!(
            rc, Z_EINVAL,
            "session_step with a report short of its own struct"
        );
        assert_eq!(report.faces_up, u16::MAX, "a refused report was written");
        return;
    }
    if rc == Z_OK {
        assert!(
            report.faces_up <= 1,
            "a session of one link reports {} faces up",
            report.faces_up
        );
    } else {
        assert_eq!(report.faces_up, u16::MAX, "a report was written with {rc}");
        far.step();
    }
}

/// The codes `zext_session_redeclare` answers: a count of links told, or why none were.
fn told(door: &str, rc: ZResult, closed: bool) {
    if rc >= 0 {
        assert!(rc <= 1, "{door}: {rc} links told on a session of one");
        return;
    }
    // An entity reads as undeclared only once its session's close took it.
    stated(
        door,
        rc,
        &[Z_ERR_SESSION_CLOSED, ZEXT_ERR_UNSUPPORTED, Z_EINVAL],
    );
    if rc != ZEXT_ERR_UNSUPPORTED {
        assert!(
            closed,
            "{door}: answered {rc} and no step said the session closed"
        );
    }
}

fn redeclare(far: &FarEnd, entities: &Entities, which: u8) {
    // SAFETY: the session and its entities are live.
    let (door, rc) = unsafe {
        match which {
            0 => ("redeclare", zext_session_redeclare(far.session())),
            1 => (
                "subscriber_redeclare",
                zext_subscriber_redeclare(z_subscriber_loan(&*entities.subscriber)),
            ),
            2 => (
                "queryable_redeclare",
                zext_queryable_redeclare(z_queryable_loan(&*entities.queryable)),
            ),
            _ => (
                "liveliness_token_redeclare",
                zext_liveliness_token_redeclare(z_liveliness_token_loan(&*entities.token)),
            ),
        }
    };
    told(door, rc, far.closed());
}

fn token_state(far: &FarEnd, entities: &Entities) {
    let mut out: zext_liveliness_token_state_t = unsafe { core::mem::zeroed() };
    out.struct_size = core::mem::size_of::<zext_liveliness_token_state_t>();
    // SAFETY: a live token; `out` is writable.
    let rc = unsafe {
        zext_liveliness_token_get_state(z_liveliness_token_loan(&*entities.token), &mut out)
    };
    stated("liveliness_token_state", rc, &[Z_OK, ZEXT_ERR_UNSUPPORTED]);
    if rc != Z_OK {
        return;
    }
    assert!(
        out.phase <= ZEXT_TOKEN_CLOSED,
        "liveliness_token_state: phase {}",
        out.phase
    );
    if !far.closed() {
        assert_ne!(
            out.phase, ZEXT_TOKEN_CLOSED,
            "the token of a session that is open is closed"
        );
    }
}

fn links_and_memory(far: &FarEnd) {
    let mut links: zext_session_links_t = unsafe { core::mem::zeroed() };
    links.struct_size = core::mem::size_of::<zext_session_links_t>();
    // SAFETY: a live session; `links` is writable.
    let rc = unsafe { zext_session_get_links(far.session(), &mut links) };
    stated("session_links", rc, &[Z_OK, Z_ERR_SESSION_CLOSED]);
    if rc == Z_OK {
        let links = links.counts;
        assert_eq!(
            links.accepted, 0,
            "a session that only dials counts a link it accepted"
        );
        assert_eq!(
            links.accepted_synced, 0,
            "a session that only dials counts a link it accepted"
        );
        assert!(
            links.dialled <= 1,
            "a session of one link counts {} it dialled",
            links.dialled
        );
        assert!(
            links.dialled_synced <= links.dialled,
            "more synced links than links"
        );
    }
    let mut memory: zext_session_memory_t = unsafe { core::mem::zeroed() };
    memory.struct_size = core::mem::size_of::<zext_session_memory_t>();
    // SAFETY: a live session; `memory` is writable.
    let rc = unsafe { zext_session_get_memory(far.session(), &mut memory) };
    assert_eq!(rc, Z_OK, "session_memory");
    for index in 0..=memory.rows {
        let mut row: zext_session_memory_row_t = unsafe { core::mem::zeroed() };
        row.struct_size = core::mem::size_of::<zext_session_memory_row_t>();
        // SAFETY: a live session; `row` is writable.
        let rc = unsafe { zext_session_get_memory_row(far.session(), index, &mut row) };
        if index == memory.rows {
            assert_eq!(
                rc, Z_EINVAL,
                "session_memory_row past the last of {}",
                memory.rows
            );
            continue;
        }
        assert_eq!(rc, Z_OK, "session_memory_row {index} of {}", memory.rows);
        for text in [row.part, row.basis] {
            if !text.is_null() {
                // SAFETY: the door hands out NUL-terminated static text.
                let text = unsafe { CStr::from_ptr(text) };
                assert!(
                    text.to_str().is_ok(),
                    "session_memory_row {index}: a name that is not UTF-8"
                );
            }
        }
    }
}

// The ended contexts stay boxed so each keeps its address past its drop: a call the library made
// after the drop would land in the assertion that names it, not in freed memory.
#[allow(clippy::vec_box)]
fn watch(
    far: &FarEnd,
    watches: &mut Vec<(Box<Watch>, zext_owned_declaration_listener_t)>,
    ended: &mut Vec<Box<Watch>>,
    a: &mut Reader,
) {
    let entity = a.u8() % 6;
    let how = a.u8();
    if how & 1 == 1 {
        if !watches.is_empty() {
            let (watch, mut owned) = watches.remove(0);
            // SAFETY: a watch this input declared, dropped once.
            unsafe {
                zext_undeclare_declaration_listener(zext_declaration_listener_move(&mut owned))
            };
            assert_eq!(
                watch.drops.get(),
                1,
                "a watch's drop(context) did not run once by its drop"
            );
            ended.push(watch);
        }
        return;
    }
    if watches.len() == WATCHES {
        return;
    }
    let key = a.rest();
    let watch = Box::new(Watch {
        entity,
        events: Cell::new(0),
        drops: Cell::new(0),
    });
    let context = &*watch as *const Watch as *mut c_void;
    let mut owned: zext_owned_declaration_listener_t = unsafe { core::mem::zeroed() };
    let keyed = how & 4 != 0;
    let mut view: z_view_keyexpr_t = unsafe { core::mem::zeroed() };
    // SAFETY: `key` is readable for its length; `view` is writable.
    let key_ok = keyed
        && unsafe {
            z_view_keyexpr_from_substr(&mut view, key.as_ptr().cast::<c_char>(), key.len())
        } == Z_OK;
    let mut closure = zext_owned_closure_declaration_event_t {
        context: core::ptr::null_mut(),
        call: None,
        drop: None,
    };
    // SAFETY: a live session; the context outlives the watch, whose drop runs before it is freed;
    // the closure is moved in once.
    let rc = unsafe {
        assert_eq!(
            zext_closure_declaration_event(
                &mut closure,
                Some(on_declared),
                Some(on_watch_drop),
                context,
            ),
            Z_OK,
            "closure_declaration_event"
        );
        let mut options: zext_declaration_listener_options_t = core::mem::zeroed();
        options.struct_size = core::mem::size_of::<zext_declaration_listener_options_t>();
        zext_declaration_listener_options_default(&mut options);
        if key_ok {
            options.keyexpr = z_view_keyexpr_loan(&view);
        }
        zext_declare_declaration_listener(
            far.session(),
            &mut owned,
            entity,
            zext_closure_declaration_event_move(&mut closure),
            &options,
        )
    };
    stated(
        "declare_declaration_listener",
        rc,
        &[
            Z_OK,
            Z_EINVAL,
            Z_ERR_SESSION_CLOSED,
            ZEXT_ERR_UNSUPPORTED,
            Z_ERR_SYSTEM_OUT_OF_MEMORY,
        ],
    );
    if ![
        ZEXT_ENTITY_SUBSCRIBER,
        ZEXT_ENTITY_QUERYABLE,
        ZEXT_ENTITY_LIVELINESS_TOKEN,
    ]
    .contains(&entity)
    {
        assert_eq!(
            rc, Z_EINVAL,
            "declare_declaration_listener of kind {entity}"
        );
    }
    if rc == Z_OK {
        watches.push((watch, owned));
    } else {
        assert_eq!(
            watch.drops.get(),
            1,
            "a refused watch did not run its drop(context) once"
        );
        assert!(owned._handle.is_null(), "a refused watch was written");
        ended.push(watch);
    }
}

/// What a write states beside it, from the fuzzer's bytes, with a report, a destination and an
/// attachment as they say; one write's options are made of it.
struct Statement {
    qos: zext_qos_t,
    report: Box<zext_send_report_t>,
    destination: Box<z_id_t>,
    attachment: Box<z_owned_bytes_t>,
    to_node: bool,
    reported: bool,
    attached: bool,
}

/// Fill the members every write's options share from `statement`: the attachment is moved in, so
/// one statement's options are handed to one write.
macro_rules! stated_options {
    ($statement:expr, $options:expr) => {{
        let statement: &mut Statement = $statement;
        let options = $options;
        options.qos = statement.qos;
        if statement.to_node {
            options.destination = &*statement.destination;
        }
        if statement.reported {
            options.report = &mut *statement.report;
        }
        if statement.attached {
            // SAFETY: the slot holds the bytes `read` copied, moved into these options once.
            options.attachment = unsafe { z_bytes_move(&mut *statement.attachment) };
        }
    }};
}

impl Statement {
    fn read(a: &mut Reader) -> Self {
        let qos = zext_qos_t {
            stated: u32::from(a.u8()),
            congestion_control: a.u8() % 4,
            priority: a.u8() % 9,
            reliability: a.u8() % 3,
            is_express: a.u8() % 3,
        };
        let how = a.u8();
        let mut destination = Box::new(far_zid());
        if how & 2 != 0 {
            for byte in destination.id.iter_mut() {
                *byte = a.u8();
            }
        }
        let mut statement = Self {
            qos,
            report: Box::new(zext_send_report_t {
                struct_size: core::mem::size_of::<zext_send_report_t>(),
                outcome: u8::MAX,
                reserved: [0; 7],
            }),
            destination,
            attachment: Box::new(unsafe { core::mem::zeroed() }),
            to_node: how & 1 != 0,
            reported: how & 4 != 0,
            attached: false,
        };
        if how & 8 != 0 {
            let bytes = a.sized();
            // SAFETY: `bytes` is readable for its length; the slot is writable.
            let rc = unsafe {
                z_bytes_copy_from_buf(&mut *statement.attachment, bytes.as_ptr(), bytes.len())
            };
            statement.attached = rc == Z_OK;
        }
        statement
    }

    fn put(&mut self) -> zext_put_options_t {
        let mut options: zext_put_options_t = unsafe { core::mem::zeroed() };
        options.struct_size = core::mem::size_of::<zext_put_options_t>();
        // SAFETY: `options` is writable for its size.
        unsafe { zext_put_options_default(&mut options) };
        stated_options!(self, &mut options);
        options
    }

    fn delete(&mut self) -> zext_delete_options_t {
        let mut options: zext_delete_options_t = unsafe { core::mem::zeroed() };
        options.struct_size = core::mem::size_of::<zext_delete_options_t>();
        // SAFETY: `options` is writable for its size.
        unsafe { zext_delete_options_default(&mut options) };
        stated_options!(self, &mut options);
        options
    }

    fn publisher_put(&mut self) -> zext_publisher_put_options_t {
        let mut options: zext_publisher_put_options_t = unsafe { core::mem::zeroed() };
        options.struct_size = core::mem::size_of::<zext_publisher_put_options_t>();
        // SAFETY: `options` is writable for its size.
        unsafe { zext_publisher_put_options_default(&mut options) };
        stated_options!(self, &mut options);
        options
    }

    fn publisher_delete(&mut self) -> zext_publisher_delete_options_t {
        let mut options: zext_publisher_delete_options_t = unsafe { core::mem::zeroed() };
        options.struct_size = core::mem::size_of::<zext_publisher_delete_options_t>();
        // SAFETY: `options` is writable for its size.
        unsafe { zext_publisher_delete_options_default(&mut options) };
        stated_options!(self, &mut options);
        options
    }

    /// Hold the report of a write that answered `rc`.
    fn written(&self, door: &str, rc: ZResult) {
        if rc == Z_OK && self.reported {
            assert!(
                self.report.outcome <= ZEXT_SEND_REFUSED,
                "{door}: a report of outcome {}",
                self.report.outcome
            );
        }
    }
}

/// A payload of the rest.
fn payload(a: &mut Reader) -> z_owned_bytes_t {
    let bytes = a.rest();
    let mut owned: z_owned_bytes_t = unsafe { core::mem::zeroed() };
    // SAFETY: `bytes` is readable for its length; the slot is writable.
    let rc = unsafe { z_bytes_copy_from_buf(&mut owned, bytes.as_ptr(), bytes.len()) };
    stated(
        "z_bytes_copy_from_buf",
        rc,
        &[Z_OK, Z_ERR_SYSTEM_OUT_OF_MEMORY],
    );
    owned
}

fn write(far: &FarEnd, a: &mut Reader) {
    let delete = a.u8() & 1 == 1;
    let mut statement = Statement::read(a);
    let key = view(PUBLISHED);
    // SAFETY: a live session; the statement's pointers are live for the call.
    let rc = unsafe {
        if delete {
            let options = statement.delete();
            zext_delete(
                far.session(),
                z_view_keyexpr_loan(&key),
                core::ptr::null(),
                &options,
            )
        } else {
            let options = statement.put();
            let mut body = payload(a);
            zext_put(
                far.session(),
                z_view_keyexpr_loan(&key),
                z_bytes_move(&mut body),
                core::ptr::null(),
                &options,
            )
        }
    };
    statement.written(if delete { "zext_delete" } else { "zext_put" }, rc);
}

fn publisher(far: &FarEnd, entities: &Entities, a: &mut Reader) {
    // SAFETY: the publisher is live while the session is.
    let publisher = unsafe { z_publisher_loan(&*entities.publisher) };
    let mut before: zext_publisher_settings_t = unsafe { core::mem::zeroed() };
    before.struct_size = core::mem::size_of::<zext_publisher_settings_t>();
    // SAFETY: a live publisher; `before` is writable.
    assert_eq!(
        unsafe { zext_publisher_get_settings(publisher, &mut before) },
        Z_OK,
        "publisher_settings"
    );
    let mut settings = before;
    settings.stated = u32::from(a.u8());
    settings.congestion_control = a.u8() % 4;
    settings.priority = a.u8() % 9;
    settings.reliability = a.u8() % 3;
    settings.is_express = a.u8() % 3;
    settings.allowed_destination = a.u8() % 4;
    let last = a.u8();
    let cut = last % 2 == 1;
    settings.is_matching = last >> 1 & 1;
    if cut {
        // A byte short of the whole is a program built before `retry`, which is taken: the first
        // version ends where `is_timestamped` begins.
        settings.struct_size = core::mem::offset_of!(zext_publisher_settings_t, is_timestamped) - 1;
    }
    // SAFETY: a live publisher; `settings` is readable for its size.
    let rc = unsafe { zext_publisher_set_settings(publisher, &settings) };
    stated(
        "publisher_set_settings",
        rc,
        &[Z_OK, Z_EINVAL, ZEXT_ERR_UNSUPPORTED, Z_ERR_GENERIC],
    );
    // A publisher of a closed session is refused as a filter's row on one is.
    if rc == Z_ERR_GENERIC {
        assert!(
            far.closed(),
            "publisher_set_settings answered {rc} and no step said the session closed"
        );
    }
    if cut {
        assert_eq!(
            rc, Z_EINVAL,
            "publisher_set_settings of a struct short of its first version"
        );
    }
    let mut after: zext_publisher_settings_t = unsafe { core::mem::zeroed() };
    after.struct_size = core::mem::size_of::<zext_publisher_settings_t>();
    assert_eq!(
        unsafe { zext_publisher_get_settings(publisher, &mut after) },
        Z_OK,
        "publisher_settings"
    );
    let pairs = [
        (
            ZEXT_QOS_CONGESTION_CONTROL,
            before.congestion_control,
            settings.congestion_control,
            after.congestion_control,
        ),
        (
            ZEXT_QOS_PRIORITY,
            before.priority,
            settings.priority,
            after.priority,
        ),
        (
            ZEXT_QOS_EXPRESS,
            before.is_express,
            u8::from(settings.is_express != 0),
            after.is_express,
        ),
        (
            ZEXT_QOS_RELIABILITY,
            before.reliability,
            settings.reliability,
            after.reliability,
        ),
        (
            ZEXT_QOS_MATCHING,
            before.is_matching,
            settings.is_matching,
            after.is_matching,
        ),
    ];
    for (bit, was, set, now) in pairs {
        let wanted = if rc == Z_OK && settings.stated & bit != 0 {
            set
        } else {
            was
        };
        assert_eq!(
            now, wanted,
            "publisher_set_settings answered {rc} and member {bit:#x} reads {now}, not {wanted}"
        );
    }
    let mut parts: zext_encoding_parts_t = unsafe { core::mem::zeroed() };
    parts.struct_size = core::mem::size_of::<zext_encoding_parts_t>();
    // SAFETY: a live publisher; `parts` is writable.
    let rc = unsafe { zext_publisher_get_encoding(publisher, &mut parts) };
    // The publisher was declared with no options, so with no encoding: the door says so by its
    // own code, not as a refused argument.
    stated("publisher_encoding", rc, &[Z_OK, ZEXT_ERR_NOT_FOUND]);

    let delete = a.u8() & 1 == 1;
    let mut statement = Statement::read(a);
    // SAFETY: a live publisher; the statement's pointers are live for the call.
    let rc = unsafe {
        if delete {
            let options = statement.publisher_delete();
            zext_publisher_delete(publisher, core::ptr::null(), &options)
        } else {
            let options = statement.publisher_put();
            let mut body = payload(a);
            zext_publisher_put(
                publisher,
                z_bytes_move(&mut body),
                core::ptr::null(),
                &options,
            )
        }
    };
    statement.written(
        if delete {
            "zext_publisher_delete"
        } else {
            "zext_publisher_put"
        },
        rc,
    );
}

fn snapshot(far: &FarEnd, source: &Source, taken: &mut bool, a: &mut Reader) {
    match a.u8() % 3 {
        0 => {
            let mut reading = [0u8; 32];
            for byte in reading.iter_mut() {
                *byte = a.u8();
            }
            source.reading.set(reading);
            source.says.set(reading[31] & 1 == 0);
            // SAFETY: `source` outlives the setting, which the input clears at its end.
            let rc = unsafe {
                zext_snapshot_set_source(
                    Some(read_source),
                    Some(drop_source),
                    source as *const Source as *mut c_void,
                )
            };
            assert_eq!(rc, Z_OK, "snapshot_set_source");
            assert_eq!(
                source.drops.get(),
                source.sets.get(),
                "the source set before is let go of, and the one set now is not"
            );
            source.sets.set(source.sets.get() + 1);
        }
        1 => {
            // SAFETY: a live session.
            let rc = unsafe { zext_snapshot_poll(far.session()) };
            stated("snapshot_poll", rc, &[0, 1]);
            if rc == 1 {
                *taken = true;
            }
        }
        _ => {
            let size = zext_snapshot_get_size();
            let capacity = usize::from(a.u16()) % (size + 2);
            let mut out = vec![0u8; capacity];
            let mut length = usize::MAX;
            // SAFETY: `out` is writable for its capacity; `length` is writable.
            let rc = unsafe { zext_snapshot_read(out.as_mut_ptr(), capacity, &mut length) };
            stated("snapshot_read", rc, &[Z_OK, Z_ERR_GENERIC, Z_ERR_OVERFLOW]);
            if *taken {
                if capacity < size {
                    assert_eq!(
                        rc, Z_ERR_OVERFLOW,
                        "snapshot_read into {capacity} bytes of {size}"
                    );
                } else {
                    assert_eq!(rc, Z_OK, "snapshot_read once a snapshot was taken");
                    assert_eq!(
                        length, size,
                        "snapshot_read wrote {length} bytes, not its {size}"
                    );
                }
            }
        }
    }
}

fn tasks(far: &FarEnd) {
    let session = far.session();
    let mut count = usize::MAX;
    // SAFETY: a live session; every out-parameter is writable.
    unsafe {
        assert_eq!(
            zext_session_get_task_count(session, &mut count),
            Z_OK,
            "session_task_count"
        );
        assert_eq!(count, 0, "a session the program drives runs {count} tasks");
        let mut name: *const c_char = core::ptr::null();
        assert_eq!(
            zext_session_get_task_name(session, 0, &mut name),
            Z_EINVAL,
            "session_task_name"
        );
        assert_eq!(
            zext_session_task_arm(session, 0),
            ZEXT_ERR_APP_DRIVEN,
            "session_task_arm of a session the program drives"
        );
        assert_eq!(
            zext_session_task_run(session, 0),
            Z_EINVAL,
            "session_task_run"
        );
        assert_eq!(
            zext_session_task_cancel(session, 0),
            Z_EINVAL,
            "session_task_cancel"
        );
    }
}

fn declare_to(far: &FarEnd, a: &mut Reader) {
    let mut destination = far_zid();
    match a.u8() % 3 {
        0 => {}
        1 => {
            for byte in destination.id.iter_mut() {
                *byte = a.u8();
            }
        }
        _ => destination.id = [0; 16],
    }
    let declaration = zext_publisher_options_t {
        destination: &destination,
        ..Default::default()
    };
    let key = view(PUBLISHED);
    let mut publisher: z_owned_publisher_t = unsafe { core::mem::zeroed() };
    // SAFETY: a live session; the declaration and the key are live for the call.
    let rc = unsafe {
        zext_declare_publisher(
            far.session(),
            &mut publisher,
            z_view_keyexpr_loan(&key),
            core::ptr::null(),
            &declaration,
        )
    };
    stated(
        "zext_declare_publisher",
        rc,
        &[
            Z_OK,
            Z_EINVAL,
            ZEXT_ERR_POLICY_OFF,
            ZEXT_ERR_UNSUPPORTED,
            Z_ERR_SESSION_CLOSED,
            Z_ERR_SYSTEM_OUT_OF_MEMORY,
            Z_ERR_NULL,
        ],
    );
    if rc == Z_OK {
        // SAFETY: the publisher this call declared, undeclared once.
        assert_eq!(
            unsafe { z_undeclare_publisher(z_publisher_move(&mut publisher)) },
            Z_OK
        );
    }
}
