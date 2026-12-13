// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The doors that name a session's links, and the doors that lend the library the program's own
//! memory, on a session the program drives and times, fed what its one peer sends
//! (`wz_fuzz_pico_ext::far_end`): entities, keys, puts and gets limited to a set of the links
//! (`zext_link_set_from_slots`, the `links` of each door's options), each set read back
//! (`zext_*_get_link_set`) and
//! each write filter read link by link (`zext_*_get_matching_links`); writes retried for links with
//! no room (the `retry` of each write's options); a config's table of the links an entity is declared on
//! (`zext_config_set_entity_links`); a link the program says failed, and why
//! (`zext_transport_failed`), told to a link events listener that reads the cause
//! (`zext_declare_link_events_listener`, `zext_link_event_get_cause`, `zext_link_event_with_cause_*`);
//! channels laid out in the program's memory (`zext_channel_*`); and the history doors: an advanced
//! publisher's cache and an advanced subscriber's hold-back in bytes the program lends
//! (`zext_declare_advanced_publisher`, `zext_declare_advanced_subscriber`,
//! `zext_history_storage_size`, `zext_advanced_subscriber_storage_size`,
//! `zext_advanced_subscriber_get_losses`), the clock the history stamps are read from
//! (`zext_session_set_history_clock`) and the share of the rows kept for history caches
//! (`zext_session_set_history_queryables`).
//!
//! Input: the operations, each a unit behind its two-byte little-endian length whose first byte
//! chooses it and whose rest are its arguments:
//!
//! | op % 12 | operation |
//! |---------|-----------|
//! | 0       | the rest, as the network messages of a Frame the far end sends (reliable when `op / 12` is even) |
//! | 1       | the rest, as a transport message the far end sends |
//! | 2       | the program's time moves on by `arg` milliseconds (two bytes) |
//! | 3       | an entity or a key declared on a set the next bytes state (`arg` modulo 7 chooses which) |
//! | 4       | a put, or a get into a closure or a placed channel, on a set the next bytes state |
//! | 5       | every entity's set read back, and every publisher's and querier's matching links |
//! | 6       | a put or a delete, of the session or of a publisher, with a retry the next bytes state |
//! | 7       | a table of rows the next bytes state handed to a config of its own |
//! | 8       | the link fails, for a cause the next bytes state |
//! | 9       | a link events listener declared, or the one held undeclared |
//! | 10      | a placed channel of samples or queries made and declared, drained, or closed |
//! | 11      | an advanced publisher or subscriber in lent bytes, a put through the publisher, the history clock and the share of rows |
//!
//! Held beside not crashing and the harness's own promises: a set made of slots is the slots named,
//! and one that names none or one past 63 is refused with `out` untouched; a set that names no
//! slot states none; an entity declared on a set reads that set back, and one declared on none
//! reads none; every answer is one the door's header states for that call and what has become of
//! the session, judged in one table (`wz_fuzz_pico_ext::contract`); a struct short of
//! its first version is refused with nothing written; a write filter's links are the one link the
//! session dials; a table with a row of no key or no slot is refused; a link event's
//! cause is a kind the header names, unstated for a link that came, and a copy of the
//! event reads the same cause; a listener's `drop(context)` runs once; a get's closure is dropped
//! once, before the door returns on a refusal; a channel holds no more than its capacity, answers
//! a code its documentation states, and gives its storage back once its callback and its handle
//! are dropped; lent bytes are released once, before the door returns on a refusal and at the
//! undeclaration otherwise, and not at all for a struct the size rule refuses.

#![no_main]

use std::cell::Cell;
use std::ffi::{c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use libfuzzer_sys::fuzz_target;
use wz_capi_pico::abi::z_owned_keyexpr_t;
use wz_capi_pico::advanced::{
    ze_advanced_publisher_loan, ze_advanced_publisher_move, ze_advanced_publisher_options_default,
    ze_advanced_publisher_options_t, ze_advanced_publisher_put, ze_advanced_subscriber_loan,
    ze_advanced_subscriber_move, ze_advanced_subscriber_options_default,
    ze_advanced_subscriber_options_t, ze_internal_advanced_publisher_check,
    ze_internal_advanced_subscriber_check, ze_owned_advanced_publisher_t,
    ze_owned_advanced_subscriber_t, ze_undeclare_advanced_publisher,
    ze_undeclare_advanced_subscriber, zext_advanced_subscriber_get_losses,
    zext_advanced_subscriber_losses_t,
};
use wz_capi_pico::closures::{
    zext_closure_link_event_with_cause, zext_closure_link_event_with_cause_move,
    zext_loaned_link_event_with_cause_t, zext_owned_closure_link_event_with_cause_t,
};
use wz_capi_pico::connectivity::{
    z_link_event_kind, z_link_events_listener_drop, z_link_events_listener_move,
    z_link_events_listener_options_default, z_link_events_listener_options_t,
    z_owned_link_events_listener_t, zext_declare_link_events_listener,
};
use wz_capi_pico::get_end::{zext_get, zext_get_options_default, zext_get_options_t};
use wz_capi_pico::history_queryables::zext_session_set_history_queryables;
use wz_capi_pico::history_storage::*;
use wz_capi_pico::link_cause::*;
use wz_capi_pico::link_reads::*;
use wz_capi_pico::link_sets::*;
use wz_capi_pico::link_table::{zext_config_set_entity_links, zext_entity_links_row_t};
use wz_capi_pico::liveliness::{
    z_liveliness_token_drop, z_liveliness_token_loan, z_liveliness_token_move,
    z_owned_liveliness_token_t,
};
use wz_capi_pico::placed_channel::*;
use wz_capi_pico::platform::z_clock_now;
use wz_capi_pico::publication::{
    zext_declare_publisher, zext_delete, zext_delete_options_default, zext_delete_options_t,
    zext_publisher_delete, zext_publisher_delete_options_default, zext_publisher_delete_options_t,
    zext_publisher_options_default, zext_publisher_options_t, zext_publisher_put,
    zext_publisher_put_options_default, zext_publisher_put_options_t, zext_put,
    zext_put_options_default, zext_put_options_t, zext_retry_t,
};
use wz_capi_pico::result::{
    ZResult, Z_EINVAL, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK, Z_RES_CHANNEL_CLOSED,
    Z_RES_CHANNEL_NODATA,
};
use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_move, z_closure_query, z_closure_query_move, z_closure_reply,
    z_closure_reply_move, z_closure_sample, z_closure_sample_move, z_config_default, z_config_drop,
    z_config_loan_mut, z_config_move, z_get_options_default, z_get_options_t, z_keyexpr_loan,
    z_keyexpr_move, z_loaned_query_t, z_loaned_reply_t, z_loaned_sample_t, z_owned_bytes_t,
    z_owned_closure_query_t, z_owned_closure_reply_t, z_owned_closure_sample_t, z_owned_config_t,
    z_owned_publisher_t, z_owned_querier_t, z_owned_query_t, z_owned_queryable_t, z_owned_reply_t,
    z_owned_sample_t, z_owned_subscriber_t, z_publisher_drop, z_publisher_loan, z_publisher_move,
    z_querier_drop, z_querier_loan, z_querier_move, z_query_drop, z_query_keyexpr, z_query_move,
    z_queryable_drop, z_queryable_loan, z_queryable_move, z_reply_drop, z_reply_move,
    z_sample_drop, z_sample_move, z_sample_payload, z_subscriber_drop, z_subscriber_loan,
    z_subscriber_move, z_undeclare_keyexpr, z_view_keyexpr_from_str, z_view_keyexpr_loan,
    z_view_keyexpr_t, Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT,
};
use wz_fuzz_ingress_common::units;
use wz_fuzz_pico_ext::contract::{self, chained, invalid, retry_refusal, Moment};
use wz_fuzz_pico_ext::far_end::FarEnd;
use wz_fuzz_pico_ext::Reader;

/// The keys an entity, a put or a get names.
const KEYS: [&CStr; 3] = [c"demo/links/**", c"demo/links/one", c"**"];

/// The most entities, channels and gets one input keeps at once.
const ENTITIES: usize = 8;
const CHANNELS: usize = 2;
const GETS: usize = 16;

/// The largest channel one input places: enough places to fill and to wrap.
const CAPACITY: u8 = 17;

/// What the entities' callbacks were handed.
#[derive(Default)]
struct Seen {
    samples: Cell<usize>,
    queries: Cell<usize>,
}

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let seen = &*(context as *const Seen);
    assert!(
        !z_sample_payload(sample).is_null(),
        "a sample handed on has no payload"
    );
    seen.samples.set(seen.samples.get() + 1);
}

unsafe extern "C" fn on_query(query: *const z_loaned_query_t, context: *mut c_void) {
    let seen = &*(context as *const Seen);
    assert!(
        !z_query_keyexpr(query).is_null(),
        "a query handed on has no key"
    );
    seen.queries.set(seen.queries.get() + 1);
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

/// What the answer of a call just made turns on, a link the call itself ended among it: the call
/// states a set of links or a retry where `stated`, and its message is whole in one batch.
fn at(far: &FarEnd, stated: bool) -> Moment {
    Moment {
        link_ended: far.link_ended(),
        link_up: far.link_up(),
        stated,
        chained: false,
    }
}

/// A payload of the rest.
fn payload(a: &mut Reader) -> z_owned_bytes_t {
    let bytes = a.rest();
    let mut owned: z_owned_bytes_t = unsafe { core::mem::zeroed() };
    // SAFETY: `bytes` is readable for its length; the slot is writable.
    let rc = unsafe { z_bytes_copy_from_buf(&mut owned, bytes.as_ptr(), bytes.len()) };
    contract::BYTES.hold("z_bytes_copy_from_buf", None, Moment::default(), rc);
    owned
}

/// The set the next bytes state: no options at all, a set made of the slots they name, or their
/// raw value. A set made of slots that is refused is stated as the value that names no slot,
/// which states none, as zeroed options do.
fn links(a: &mut Reader) -> Option<zext_link_set_t> {
    match a.u8() % 3 {
        0 => None,
        1 => {
            let count = usize::from(a.u8() % 5);
            let named: Vec<u8> = (0..count).map(|_| a.u8() % 72).collect();
            let mut out = zext_link_set_t { slots: 0xA5A5 };
            // SAFETY: `named` is readable for its length; `out` is writable.
            let rc = unsafe { zext_link_set_from_slots(&mut out, named.as_ptr(), named.len()) };
            let refused = count == 0 || named.iter().any(|&slot| slot > 63);
            contract::OK.hold(
                "link_set_from_slots",
                invalid(refused),
                Moment::default(),
                rc,
            );
            if refused {
                assert_eq!(out.slots, 0xA5A5, "a refused set was written");
                return Some(zext_link_set_t { slots: 0 });
            }
            let mask = named.iter().fold(0u64, |mask, &slot| mask | 1 << slot);
            assert_eq!(out.slots, mask, "link_set_from_slots of {named:?}");
            Some(out)
        }
        _ => Some(zext_link_set_t { slots: a.u64() }),
    }
}

/// The set an entity declared with `set` is restricted to: none for no options or a set of no
/// slot.
fn restriction(set: &Option<zext_link_set_t>) -> Option<zext_link_set_t> {
    set.filter(|set| set.slots != 0)
}

/// Options of a door made by its default door in `$slot`, stating `set`; null for no options.
/// Expanded in the unsafe block of the call it is an argument of, which the default door needs.
macro_rules! declared_on {
    ($set:expr, $ty:ty, $default:path, $slot:expr) => {{
        match $set {
            None => core::ptr::null(),
            Some(set) => {
                let slot: &mut $ty = $slot;
                slot.struct_size = core::mem::size_of::<$ty>();
                $default(slot);
                slot.links = set;
                slot as *const $ty
            }
        }
    }};
}

/// Options of a write made by its default door in `$slot`, stating a retry, cut short of their
/// first version when the input says so, which ends where `targets` begins (a program built before
/// it hands a shorter struct, which is taken); null for no options. Expanded as [`declared_on`] is.
macro_rules! with_retry {
    ($retry:expr, $ty:ty, $default:path, $slot:expr) => {{
        match $retry {
            None => core::ptr::null(),
            Some((retry, cut)) => {
                let slot: &mut $ty = $slot;
                slot.struct_size = core::mem::size_of::<$ty>();
                $default(slot);
                slot.retry = retry;
                if cut {
                    slot.struct_size = core::mem::offset_of!($ty, targets) - 1;
                }
                slot as *const $ty
            }
        }
    }};
}

/// An entity this input declared, and the set it was declared on.
enum Held {
    Subscriber(Box<z_owned_subscriber_t>),
    Queryable(Box<z_owned_queryable_t>),
    Token(Box<z_owned_liveliness_token_t>),
    Watcher(Box<z_owned_subscriber_t>),
    Publisher(Box<z_owned_publisher_t>),
    Querier(Box<z_owned_querier_t>),
    Key(Box<z_owned_keyexpr_t>),
}

struct Entity {
    held: Held,
    set: Option<zext_link_set_t>,
}

fn declare(far: &FarEnd, seen: &Seen, held: &mut Vec<Entity>, a: &mut Reader) {
    let kind = a.u8() % 7;
    let key = view(KEYS[usize::from(a.u8()) % KEYS.len()]);
    let set = links(a);
    let context = seen as *const Seen as *mut c_void;
    // SAFETY: a live session; every handle, closure and key is live for the call, and a closure
    // is written before it is moved.
    let (rc, entity) = unsafe {
        let ke = z_view_keyexpr_loan(&key);
        let mut samples: z_owned_closure_sample_t = core::mem::zeroed();
        let mut queries: z_owned_closure_query_t = core::mem::zeroed();
        match kind {
            0 => {
                assert_eq!(
                    z_closure_sample(&mut samples, Some(on_sample), None, context),
                    Z_OK
                );
                let mut out: Box<z_owned_subscriber_t> = Box::new(core::mem::zeroed());
                let mut ext: zext_subscriber_options_t = core::mem::zeroed();
                let rc = zext_declare_subscriber(
                    far.session(),
                    &mut *out,
                    ke,
                    z_closure_sample_move(&mut samples),
                    core::ptr::null(),
                    declared_on!(
                        set,
                        zext_subscriber_options_t,
                        zext_subscriber_options_default,
                        &mut ext
                    ),
                );
                (rc, Held::Subscriber(out))
            }
            1 => {
                assert_eq!(
                    z_closure_query(&mut queries, Some(on_query), None, context),
                    Z_OK
                );
                let mut out: Box<z_owned_queryable_t> = Box::new(core::mem::zeroed());
                let mut ext: zext_queryable_options_t = core::mem::zeroed();
                let rc = zext_declare_queryable(
                    far.session(),
                    &mut *out,
                    ke,
                    z_closure_query_move(&mut queries),
                    core::ptr::null(),
                    declared_on!(
                        set,
                        zext_queryable_options_t,
                        zext_queryable_options_default,
                        &mut ext
                    ),
                );
                (rc, Held::Queryable(out))
            }
            2 => {
                let mut out: Box<z_owned_liveliness_token_t> = Box::new(core::mem::zeroed());
                let mut ext: zext_liveliness_token_options_t = core::mem::zeroed();
                let rc = zext_liveliness_declare_token(
                    far.session(),
                    &mut *out,
                    ke,
                    core::ptr::null(),
                    declared_on!(
                        set,
                        zext_liveliness_token_options_t,
                        zext_liveliness_token_options_default,
                        &mut ext
                    ),
                );
                (rc, Held::Token(out))
            }
            3 => {
                assert_eq!(
                    z_closure_sample(&mut samples, Some(on_sample), None, context),
                    Z_OK
                );
                let mut out: Box<z_owned_subscriber_t> = Box::new(core::mem::zeroed());
                let mut ext: zext_liveliness_subscriber_options_t = core::mem::zeroed();
                let rc = zext_liveliness_declare_subscriber(
                    far.session(),
                    &mut *out,
                    ke,
                    z_closure_sample_move(&mut samples),
                    core::ptr::null_mut(),
                    declared_on!(
                        set,
                        zext_liveliness_subscriber_options_t,
                        zext_liveliness_subscriber_options_default,
                        &mut ext
                    ),
                );
                (rc, Held::Watcher(out))
            }
            4 => {
                let mut out: Box<z_owned_publisher_t> = Box::new(core::mem::zeroed());
                let mut ext: zext_publisher_options_t = core::mem::zeroed();
                let rc = zext_declare_publisher(
                    far.session(),
                    &mut *out,
                    ke,
                    core::ptr::null(),
                    declared_on!(
                        set,
                        zext_publisher_options_t,
                        zext_publisher_options_default,
                        &mut ext
                    ),
                );
                (rc, Held::Publisher(out))
            }
            5 => {
                let mut out: Box<z_owned_querier_t> = Box::new(core::mem::zeroed());
                let mut ext: zext_querier_options_t = core::mem::zeroed();
                let rc = zext_declare_querier(
                    far.session(),
                    &mut *out,
                    ke,
                    core::ptr::null_mut(),
                    declared_on!(
                        set,
                        zext_querier_options_t,
                        zext_querier_options_default,
                        &mut ext
                    ),
                );
                (rc, Held::Querier(out))
            }
            _ => {
                let mut out: Box<z_owned_keyexpr_t> = Box::new(core::mem::zeroed());
                let mut ext: zext_keyexpr_options_t = core::mem::zeroed();
                let rc = zext_declare_keyexpr(
                    far.session(),
                    &mut *out,
                    ke,
                    declared_on!(
                        set,
                        zext_keyexpr_options_t,
                        zext_keyexpr_options_default,
                        &mut ext
                    ),
                );
                (rc, Held::Key(out))
            }
        }
    };
    contract::DECLARE.hold(
        "declare on links",
        None,
        at(far, restriction(&set).is_some()),
        rc,
    );
    if rc != Z_OK {
        return;
    }
    let entity = Entity {
        held: entity,
        set: restriction(&set),
    };
    read_set(far, &entity, 0);
    held.push(entity);
    if held.len() > ENTITIES {
        // SAFETY: an entity this input declared on the live session, let go of once.
        unsafe { undeclare(far, held.remove(0)) };
    }
}

/// Read `entity`'s set into a struct cut short by `cut` bytes and hold it to the set it was
/// declared on.
fn read_set(far: &FarEnd, entity: &Entity, cut: usize) {
    let size = core::mem::size_of::<zext_entity_links_t>();
    let mut out = zext_entity_links_t {
        struct_size: size - cut,
        reserved_size: [0; 8 - core::mem::size_of::<usize>()],
        restricted: true,
        reserved: [0; 7],
        links: zext_link_set_t { slots: u64::MAX },
    };
    // SAFETY: each handle is live; `out` is writable for its size.
    let rc = unsafe {
        match &entity.held {
            Held::Subscriber(s) | Held::Watcher(s) => {
                zext_subscriber_get_link_set(z_subscriber_loan(&**s), &mut out)
            }
            Held::Queryable(q) => zext_queryable_get_link_set(z_queryable_loan(&**q), &mut out),
            Held::Token(t) => {
                zext_liveliness_token_get_link_set(z_liveliness_token_loan(&**t), &mut out)
            }
            Held::Publisher(p) => zext_publisher_get_link_set(z_publisher_loan(&**p), &mut out),
            Held::Querier(q) => zext_querier_get_link_set(z_querier_loan(&**q), &mut out),
            Held::Key(k) => zext_keyexpr_get_link_set(z_keyexpr_loan(&**k), &mut out),
        }
    };
    let read = match &entity.held {
        Held::Key(_) => contract::KEY_READ,
        _ => contract::ENTITY_READ,
    };
    read.hold("link_set", invalid(cut > 0), at(far, false), rc);
    if rc != Z_OK {
        assert_eq!(
            (out.struct_size, out.restricted, out.links.slots),
            (size - cut, true, u64::MAX),
            "link_set wrote into the struct it refused"
        );
        return;
    }
    assert_eq!(out.struct_size, size, "link_set states another size");
    assert_eq!(
        (out.restricted, out.links.slots),
        (entity.set.is_some(), entity.set.map_or(0, |set| set.slots)),
        "an entity reads back a set other than the one it was declared on"
    );
}

/// Read the write filter of a publisher or a querier into a struct cut short by `cut` bytes.
fn read_matching(far: &FarEnd, entity: &Entity, cut: usize) {
    let size = core::mem::size_of::<zext_matching_links_t>();
    let mut out = zext_matching_links_t {
        struct_size: size - cut,
        reserved_size: [0; 8 - core::mem::size_of::<usize>()],
        matching: zext_link_set_t { slots: u64::MAX },
        routed: zext_link_set_t { slots: u64::MAX },
        matching_unnamed: true,
        routed_unnamed: true,
        reserved_tail: [0; 6],
    };
    // SAFETY: each handle is live; `out` is writable for its size.
    let rc = unsafe {
        match &entity.held {
            Held::Publisher(p) => {
                zext_publisher_get_matching_links(z_publisher_loan(&**p), &mut out)
            }
            Held::Querier(q) => zext_querier_get_matching_links(z_querier_loan(&**q), &mut out),
            _ => return,
        }
    };
    contract::ENTITY_READ.hold("get_matching_links", invalid(cut > 0), at(far, false), rc);
    if rc != Z_OK {
        assert_eq!(
            (out.struct_size, out.matching.slots, out.routed.slots),
            (size - cut, u64::MAX, u64::MAX),
            "get_matching_links wrote into the struct it refused"
        );
        return;
    }
    assert_eq!(
        out.struct_size, size,
        "get_matching_links states another size"
    );
    // The session has one link, the one it dials: slot 0.
    assert_eq!(
        out.matching.slots & !1,
        0,
        "a match on a link the session does not have"
    );
    assert_eq!(
        out.routed.slots & !1,
        0,
        "a write routed to a link the session does not have"
    );
    if let Some(set) = entity.set {
        assert_eq!(
            out.routed.slots & !set.slots,
            0,
            "a write routed to a link outside the entity's set"
        );
    }
}

/// Let go of an entity this input declared.
///
/// # Safety
/// `entity` was declared on the session of `far`, which still stands.
unsafe fn undeclare(far: &FarEnd, entity: Entity) {
    match entity.held {
        Held::Subscriber(mut s) | Held::Watcher(mut s) => {
            z_subscriber_drop(z_subscriber_move(&mut *s))
        }
        Held::Queryable(mut q) => z_queryable_drop(z_queryable_move(&mut *q)),
        Held::Token(mut t) => z_liveliness_token_drop(z_liveliness_token_move(&mut *t)),
        Held::Publisher(mut p) => z_publisher_drop(z_publisher_move(&mut *p)),
        Held::Querier(mut q) => z_querier_drop(z_querier_move(&mut *q)),
        Held::Key(mut k) => {
            let rc = z_undeclare_keyexpr(far.session(), z_keyexpr_move(&mut *k));
            contract::KEY_UNDECLARE.hold("z_undeclare_keyexpr", None, at(far, false), rc);
        }
    }
}

/// What became of one get, kept until the input ends so a late call lands in it.
#[derive(Default)]
struct Asked {
    replies: Cell<usize>,
    drops: Cell<usize>,
}

unsafe extern "C" fn on_reply(_reply: *mut z_loaned_reply_t, context: *mut c_void) {
    let asked = &*(context as *const Asked);
    assert_eq!(
        asked.drops.get(),
        0,
        "a get's closure was called after its drop"
    );
    asked.replies.set(asked.replies.get() + 1);
}

unsafe extern "C" fn on_get_drop(context: *mut c_void) {
    let asked = &*(context as *const Asked);
    asked.drops.set(asked.drops.get() + 1);
}

/// Storage a program hands a channel, aligned as the doors ask.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct Chunk([u8; 16]);

/// One kind of placed channel's doors.
trait Kind {
    type Owned;
    type Loaned;
    type Element;
    type Closure;
    const NAME: &'static str;
    unsafe fn bytes(options: *const zext_channel_options_t, out: *mut usize) -> ZResult;
    unsafe fn place(
        storage: *mut c_void,
        len: usize,
        options: *const zext_channel_options_t,
        callback: *mut Self::Closure,
        channel: *mut Self::Owned,
    ) -> ZResult;
    unsafe fn loan(channel: *const Self::Owned) -> *const Self::Loaned;
    unsafe fn try_recv(channel: *const Self::Loaned, out: *mut Self::Element) -> ZResult;
    unsafe fn recv_now(channel: *const Self::Loaned, out: *mut Self::Element) -> ZResult;
    unsafe fn counts(channel: *const Self::Loaned, out: *mut zext_channel_counts_t) -> ZResult;
    unsafe fn drop_handle(channel: *mut Self::Owned);
    unsafe fn drop_element(element: *mut Self::Element);
}

struct Samples;
struct Queries;
struct Replies;

macro_rules! kind {
    ($kind:ty, $name:literal, $owned:ty, $loaned:ty, $element:ty, $closure:ty,
     $bytes:ident, $place:ident, $loan:ident, $try_recv:ident, $recv:ident, $counts:ident,
     $mv:ident, $drop:ident, $element_move:ident, $element_drop:ident) => {
        impl Kind for $kind {
            type Owned = $owned;
            type Loaned = $loaned;
            type Element = $element;
            type Closure = $closure;
            const NAME: &'static str = $name;
            unsafe fn bytes(options: *const zext_channel_options_t, out: *mut usize) -> ZResult {
                $bytes(options, out)
            }
            unsafe fn place(
                storage: *mut c_void,
                len: usize,
                options: *const zext_channel_options_t,
                callback: *mut Self::Closure,
                channel: *mut Self::Owned,
            ) -> ZResult {
                $place(callback, channel, storage, len, options)
            }
            unsafe fn loan(channel: *const Self::Owned) -> *const Self::Loaned {
                $loan(channel)
            }
            unsafe fn try_recv(channel: *const Self::Loaned, out: *mut Self::Element) -> ZResult {
                $try_recv(channel, out)
            }
            unsafe fn recv_now(channel: *const Self::Loaned, out: *mut Self::Element) -> ZResult {
                // A deadline already passed: the receive answers at once.
                let deadline = z_clock_now();
                $recv(channel, out, &deadline)
            }
            unsafe fn counts(
                channel: *const Self::Loaned,
                out: *mut zext_channel_counts_t,
            ) -> ZResult {
                $counts(channel, out)
            }
            unsafe fn drop_handle(channel: *mut Self::Owned) {
                $drop($mv(channel))
            }
            unsafe fn drop_element(element: *mut Self::Element) {
                $element_drop($element_move(element))
            }
        }
    };
}

kind!(
    Samples,
    "sample channel",
    zext_owned_channel_sample_t,
    zext_loaned_channel_sample_t,
    z_owned_sample_t,
    z_owned_closure_sample_t,
    zext_channel_sample_storage_size,
    zext_channel_sample_new_in,
    zext_channel_sample_loan,
    zext_channel_sample_try_recv,
    zext_channel_sample_recv,
    zext_channel_sample_get_counts,
    zext_channel_sample_move,
    zext_channel_sample_drop,
    z_sample_move,
    z_sample_drop
);

kind!(
    Queries,
    "query channel",
    zext_owned_channel_query_t,
    zext_loaned_channel_query_t,
    z_owned_query_t,
    z_owned_closure_query_t,
    zext_channel_query_storage_size,
    zext_channel_query_new_in,
    zext_channel_query_loan,
    zext_channel_query_try_recv,
    zext_channel_query_recv,
    zext_channel_query_get_counts,
    zext_channel_query_move,
    zext_channel_query_drop,
    z_query_move,
    z_query_drop
);

kind!(
    Replies,
    "reply channel",
    zext_owned_channel_reply_t,
    zext_loaned_channel_reply_t,
    z_owned_reply_t,
    z_owned_closure_reply_t,
    zext_channel_reply_storage_size,
    zext_channel_reply_new_in,
    zext_channel_reply_loan,
    zext_channel_reply_try_recv,
    zext_channel_reply_recv,
    zext_channel_reply_get_counts,
    zext_channel_reply_move,
    zext_channel_reply_drop,
    z_reply_move,
    z_reply_drop
);

/// A channel placed in the program's storage, the storage kept past the handle's drop so its
/// release can be read.
struct Channel<K: Kind> {
    storage: Vec<Chunk>,
    handle: Box<K::Owned>,
    capacity: usize,
    max_bytes: usize,
    dropped: bool,
}

impl<K: Kind> Channel<K> {
    /// A channel of the options the next bytes state, and the callback that puts into it, or
    /// nothing where the doors refuse them.
    fn place(a: &mut Reader) -> Option<(Self, Box<K::Closure>)> {
        let size = core::mem::size_of::<zext_channel_options_t>();
        let mut options: zext_channel_options_t = unsafe { core::mem::zeroed() };
        options.struct_size = size;
        // SAFETY: a whole options struct.
        unsafe { zext_channel_options_default(&mut options) };
        assert_eq!(
            (
                options.struct_size,
                options.capacity,
                options.full,
                options.max_bytes
            ),
            (size, 256, ZEXT_CHANNEL_FULL_REFUSE, 0),
            "the channel options' defaults"
        );
        let shape = a.u8();
        options.capacity = usize::from(a.u8() % CAPACITY);
        options.full = shape % 3;
        if shape & 0x40 != 0 {
            options.max_bytes = usize::from(a.u8());
        }
        let cut = shape & 0x10 != 0;
        if cut {
            options.struct_size = core::mem::offset_of!(zext_channel_options_t, max_bytes) - 1;
        }
        let refused = cut || options.capacity == 0 || options.full > ZEXT_CHANNEL_FULL_DROP_OLDEST;
        let mut bytes = usize::MAX;
        // SAFETY: the options are readable for their size; `bytes` is writable.
        let rc = unsafe { K::bytes(&options, &mut bytes) };
        contract::OK.hold(K::NAME, invalid(refused), Moment::default(), rc);
        if refused {
            assert_eq!(bytes, 0, "{}: bytes of refused options", K::NAME);
            bytes = 256;
        } else {
            assert!(bytes > 0, "{}: a channel of no bytes", K::NAME);
        }
        let short = shape & 0x20 != 0;
        let len = if short { bytes - 1 } else { bytes };
        let mut storage = vec![Chunk([0xA5; 16]); bytes.div_ceil(16)];
        let mut callback: Box<K::Closure> = Box::new(unsafe { core::mem::zeroed() });
        let mut handle: Box<K::Owned> = Box::new(unsafe { core::mem::zeroed() });
        // SAFETY: `storage` is writable for `len` bytes, aligned as the doors ask, and outlives
        // the channel; the callback and the handle are writable.
        let rc = unsafe {
            K::place(
                storage.as_mut_ptr().cast(),
                len,
                &options,
                &mut *callback,
                &mut *handle,
            )
        };
        let required = invalid(refused).or(short.then_some(Z_ERR_SYSTEM_OUT_OF_MEMORY));
        contract::OK.hold(K::NAME, required, Moment::default(), rc);
        // Whether the storage is held is asked of storage a channel was placed in alone: a refused
        // place writes nothing there, so its first byte is still this harness's fill, which reads
        // as no answer of the library's (`docs/design/zext-channels-in-program-memory.md`).
        if rc != Z_OK {
            assert!(
                storage.iter().all(|chunk| chunk.0 == [0xA5; 16]),
                "{}: a refused place wrote at the storage",
                K::NAME
            );
            return None;
        }
        // SAFETY: `storage` is the storage a channel was just placed in.
        let held = unsafe { zext_channel_storage_held(storage.as_ptr().cast()) };
        assert!(held, "{}: storage held", K::NAME);
        Some((
            Self {
                storage,
                handle,
                capacity: options.capacity,
                max_bytes: options.max_bytes,
                dropped: false,
            },
            callback,
        ))
    }

    /// Take up to `budget` elements, each let go of, and hold the counts to the capacity; the
    /// last answer.
    fn drain(&self, budget: usize, waiting: bool) -> ZResult {
        // SAFETY: a live handle.
        let loaned = unsafe { K::loan(&*self.handle) };
        let mut last = Z_RES_CHANNEL_NODATA;
        for _ in 0..budget {
            let mut element: K::Element = unsafe { core::mem::zeroed() };
            // SAFETY: a live channel; `element` is writable.
            last = unsafe {
                if waiting {
                    K::recv_now(loaned, &mut element)
                } else {
                    K::try_recv(loaned, &mut element)
                }
            };
            contract::RECEIVE.hold(K::NAME, None, Moment::default(), last);
            if last != Z_OK {
                break;
            }
            // SAFETY: the element the receive moved out, let go of once.
            unsafe { K::drop_element(&mut element) };
        }
        let mut counts: zext_channel_counts_t = unsafe { core::mem::zeroed() };
        counts.struct_size = core::mem::size_of::<zext_channel_counts_t>();
        // SAFETY: a live channel; `counts` is writable for its size.
        assert_eq!(
            unsafe { K::counts(loaned, &mut counts) },
            Z_OK,
            "{}: counts",
            K::NAME
        );
        assert_eq!(counts.capacity, self.capacity, "{}: capacity", K::NAME);
        assert!(
            counts.held <= counts.most_held && counts.most_held <= counts.capacity,
            "{}: holds {} of {} places, at most {}",
            K::NAME,
            counts.held,
            counts.capacity,
            counts.most_held
        );
        assert!(
            counts.held_bytes <= counts.most_held_bytes
                && (self.max_bytes == 0 || counts.most_held_bytes <= self.max_bytes)
                && (counts.held != 0 || counts.held_bytes == 0),
            "{}: holds {} payload bytes, at most {}, of a bound of {}",
            K::NAME,
            counts.held_bytes,
            counts.most_held_bytes,
            self.max_bytes
        );
        if last == Z_RES_CHANNEL_CLOSED {
            assert!(
                counts.closed,
                "{}: answered closed and counts it open",
                K::NAME
            );
            assert_eq!(counts.held, 0, "{}: closed with elements held", K::NAME);
        }
        last
    }

    /// Drain a channel whose callback is gone until it answers closed, drop its handle and hold
    /// its storage given back.
    fn close(mut self) {
        assert_eq!(
            self.drain(self.capacity + 1, false),
            Z_RES_CHANNEL_CLOSED,
            "{}: a channel whose callback is gone is not closed",
            K::NAME
        );
        // SAFETY: the handle this channel placed, dropped once.
        unsafe { K::drop_handle(&mut *self.handle) };
        self.dropped = true;
        // SAFETY: the storage the channel was placed in.
        assert!(
            !unsafe { zext_channel_storage_held(self.storage.as_ptr().cast()) },
            "{}: the storage is held past its callback and its handle",
            K::NAME
        );
    }
}

impl<K: Kind> Drop for Channel<K> {
    fn drop(&mut self) {
        assert!(
            self.dropped || std::thread::panicking(),
            "{}: a channel left undropped",
            K::NAME
        );
    }
}

/// A subscriber whose callback is a sample channel, or a queryable whose callback is a query
/// channel.
enum Fed {
    Samples(Channel<Samples>, Option<Box<z_owned_subscriber_t>>),
    Queries(Channel<Queries>, Option<Box<z_owned_queryable_t>>),
}

impl Fed {
    fn drain(&self, budget: usize, waiting: bool) {
        match self {
            Self::Samples(channel, _) => channel.drain(budget, waiting),
            Self::Queries(channel, _) => channel.drain(budget, waiting),
        };
    }

    /// Undeclare what feeds the channel, and close it.
    ///
    /// # Safety
    /// The entity was declared on a session that still stands, or none.
    unsafe fn close(self) {
        match self {
            Self::Samples(channel, subscriber) => {
                if let Some(mut subscriber) = subscriber {
                    z_subscriber_drop(z_subscriber_move(&mut *subscriber));
                }
                channel.close();
            }
            Self::Queries(channel, queryable) => {
                if let Some(mut queryable) = queryable {
                    z_queryable_drop(z_queryable_move(&mut *queryable));
                }
                channel.close();
            }
        }
    }
}

fn channels(far: &FarEnd, fed: &mut Vec<Fed>, a: &mut Reader) {
    match a.u8() % 4 {
        0 | 1 if fed.len() < CHANNELS => {
            let samples = a.u8() & 1 == 0;
            let key = view(KEYS[usize::from(a.u8()) % KEYS.len()]);
            let set = links(a);
            if samples {
                let Some((channel, mut callback)) = Channel::<Samples>::place(a) else {
                    return;
                };
                let mut subscriber: Box<z_owned_subscriber_t> =
                    Box::new(unsafe { core::mem::zeroed() });
                // SAFETY: a live session; the callback the channel wrote, moved once.
                let mut ext: zext_subscriber_options_t = unsafe { core::mem::zeroed() };
                let rc = unsafe {
                    zext_declare_subscriber(
                        far.session(),
                        &mut *subscriber,
                        z_view_keyexpr_loan(&key),
                        z_closure_sample_move(&mut *callback),
                        core::ptr::null(),
                        declared_on!(
                            set,
                            zext_subscriber_options_t,
                            zext_subscriber_options_default,
                            &mut ext
                        ),
                    )
                };
                contract::DECLARE.hold(
                    "declare a channel's subscriber",
                    None,
                    at(far, restriction(&set).is_some()),
                    rc,
                );
                fed.push(Fed::Samples(channel, (rc == Z_OK).then_some(subscriber)));
            } else {
                let Some((channel, mut callback)) = Channel::<Queries>::place(a) else {
                    return;
                };
                let mut queryable: Box<z_owned_queryable_t> =
                    Box::new(unsafe { core::mem::zeroed() });
                // SAFETY: as above.
                let mut ext: zext_queryable_options_t = unsafe { core::mem::zeroed() };
                let rc = unsafe {
                    zext_declare_queryable(
                        far.session(),
                        &mut *queryable,
                        z_view_keyexpr_loan(&key),
                        z_closure_query_move(&mut *callback),
                        core::ptr::null(),
                        declared_on!(
                            set,
                            zext_queryable_options_t,
                            zext_queryable_options_default,
                            &mut ext
                        ),
                    )
                };
                contract::DECLARE.hold(
                    "declare a channel's queryable",
                    None,
                    at(far, restriction(&set).is_some()),
                    rc,
                );
                fed.push(Fed::Queries(channel, (rc == Z_OK).then_some(queryable)));
            }
        }
        2 => {
            let waiting = a.u8() & 1 == 1;
            let budget = usize::from(a.u8() % 8);
            for one in fed.iter() {
                one.drain(budget, waiting);
            }
        }
        _ => {
            if !fed.is_empty() {
                let one = fed.remove(usize::from(a.u8()) % fed.len());
                // SAFETY: the session stands.
                unsafe { one.close() };
            }
        }
    }
}

/// A get this input asked, and the channel its replies go to, if any.
struct Get {
    asked: Box<Asked>,
    channel: Option<Channel<Replies>>,
}

fn write_or_get(far: &FarEnd, gets: &mut Vec<Get>, a: &mut Reader) {
    let how = a.u8();
    let key = view(KEYS[usize::from(a.u8()) % KEYS.len()]);
    let set = links(a);
    let stated = restriction(&set).is_some();
    if how & 1 == 0 {
        let chained = chained(a.len());
        let mut body = payload(a);
        let mut ext: zext_put_options_t = unsafe { core::mem::zeroed() };
        // SAFETY: a live session; the payload is moved once; `ext` is writable for its size.
        let rc = unsafe {
            zext_put(
                far.session(),
                z_view_keyexpr_loan(&key),
                z_bytes_move(&mut body),
                core::ptr::null(),
                declared_on!(set, zext_put_options_t, zext_put_options_default, &mut ext),
            )
        };
        contract::WRITE.hold(
            "zext_put on links",
            None,
            Moment {
                chained,
                ..at(far, stated)
            },
            rc,
        );
        return;
    }
    if gets.len() >= GETS {
        return;
    }
    let mut options: z_get_options_t = unsafe { core::mem::zeroed() };
    // SAFETY: a writable options struct.
    unsafe { z_get_options_default(&mut options) };
    options.timeout_ms = 1 + u64::from(a.u16());
    let asked = Box::<Asked>::default();
    let mut channel = None;
    let mut closure: Box<z_owned_closure_reply_t> = if how & 2 == 0 {
        let mut closure: Box<z_owned_closure_reply_t> = Box::new(unsafe { core::mem::zeroed() });
        // SAFETY: a writable closure; `asked` outlives every call of it.
        assert_eq!(
            unsafe {
                z_closure_reply(
                    &mut *closure,
                    Some(on_reply),
                    Some(on_get_drop),
                    &*asked as *const Asked as *mut c_void,
                )
            },
            Z_OK
        );
        closure
    } else {
        let Some((placed, callback)) = Channel::<Replies>::place(a) else {
            return;
        };
        channel = Some(placed);
        callback
    };
    let mut ext: zext_get_options_t = unsafe { core::mem::zeroed() };
    // SAFETY: a live session; the closure and the options are moved once.
    let rc = unsafe {
        zext_get(
            far.session(),
            z_view_keyexpr_loan(&key),
            c"".as_ptr(),
            z_closure_reply_move(&mut *closure),
            &mut options,
            declared_on!(set, zext_get_options_t, zext_get_options_default, &mut ext),
        )
    };
    contract::GET.hold("zext_get on links", None, at(far, stated), rc);
    if rc != Z_OK {
        match &channel {
            None => assert_eq!(
                asked.drops.get(),
                1,
                "a refused get's closure was not dropped before the door returned"
            ),
            Some(channel) => assert_eq!(
                channel.drain(1, false),
                Z_RES_CHANNEL_CLOSED,
                "a refused get's channel is not closed"
            ),
        }
    }
    gets.push(Get { asked, channel });
}

/// The retry the next bytes state, and whether the options it is stated in are cut short of their
/// first version; none for no options at all.
fn retry(a: &mut Reader) -> Option<(zext_retry_t, bool)> {
    let shape = a.u8();
    if shape.is_multiple_of(3) {
        return None;
    }
    let cut = shape & 0x10 != 0;
    let raw_attempts = a.u32();
    let raw_delay = a.u32();
    // A retry in range is cut to one or two passes a millisecond or two apart: a send that may
    // wait is bounded so an input cannot stall the target.
    let attempts = if (1..=255).contains(&raw_attempts) {
        1 + raw_attempts % 2
    } else {
        raw_attempts
    };
    let delay_ms = if (1..=65_535).contains(&raw_delay) {
        1 + raw_delay % 2
    } else {
        raw_delay
    };
    Some((zext_retry_t { attempts, delay_ms }, cut))
}

fn write_with_retry(far: &FarEnd, held: &[Entity], a: &mut Reader) {
    let door = a.u8() % 4;
    let stated_retry = retry(a);
    let key = view(KEYS[usize::from(a.u8()) % KEYS.len()]);
    // A delete carries no payload to fragment.
    let chained = door.is_multiple_of(2) && chained(a.len());
    let publisher = held.iter().find_map(|entity| match &entity.held {
        Held::Publisher(p) => Some(&**p),
        _ => None,
    });
    // SAFETY: a live session and publisher; each payload is moved once.
    let rc = unsafe {
        match (door, publisher) {
            (0, _) => {
                let mut body = payload(a);
                let mut ext: zext_put_options_t = core::mem::zeroed();
                zext_put(
                    far.session(),
                    z_view_keyexpr_loan(&key),
                    z_bytes_move(&mut body),
                    core::ptr::null(),
                    with_retry!(
                        stated_retry,
                        zext_put_options_t,
                        zext_put_options_default,
                        &mut ext
                    ),
                )
            }
            (1, _) => {
                let mut ext: zext_delete_options_t = core::mem::zeroed();
                zext_delete(
                    far.session(),
                    z_view_keyexpr_loan(&key),
                    core::ptr::null(),
                    with_retry!(
                        stated_retry,
                        zext_delete_options_t,
                        zext_delete_options_default,
                        &mut ext
                    ),
                )
            }
            (2, Some(publisher)) => {
                let mut body = payload(a);
                let mut ext: zext_publisher_put_options_t = core::mem::zeroed();
                zext_publisher_put(
                    z_publisher_loan(publisher),
                    z_bytes_move(&mut body),
                    core::ptr::null(),
                    with_retry!(
                        stated_retry,
                        zext_publisher_put_options_t,
                        zext_publisher_put_options_default,
                        &mut ext
                    ),
                )
            }
            (_, Some(publisher)) => {
                let mut ext: zext_publisher_delete_options_t = core::mem::zeroed();
                zext_publisher_delete(
                    z_publisher_loan(publisher),
                    core::ptr::null(),
                    with_retry!(
                        stated_retry,
                        zext_publisher_delete_options_t,
                        zext_publisher_delete_options_default,
                        &mut ext
                    ),
                )
            }
            (_, None) => return,
        }
    };
    let write = if door < 2 {
        contract::WRITE
    } else {
        contract::PUBLISHER_WRITE
    };
    let refused = stated_retry.and_then(|(retry, cut)| retry_refusal(!cut, retry));
    let stated = stated_retry.is_some_and(|(retry, _)| retry != zext_retry_t::default());
    let moment = Moment {
        chained,
        ..at(far, stated)
    };
    write.hold("a write with a retry", refused, moment, rc);
}

fn table(a: &mut Reader) {
    let count = usize::from(a.u8() % 5);
    let mut keys: Vec<Option<CString>> = Vec::with_capacity(count);
    let mut slots = Vec::with_capacity(count);
    for _ in 0..count {
        slots.push(if a.u8().is_multiple_of(8) {
            0
        } else {
            a.u64() | 1
        });
        keys.push((!a.u8().is_multiple_of(8)).then(|| a.c_field()));
    }
    let rows: Vec<zext_entity_links_row_t> = keys
        .iter()
        .zip(&slots)
        .map(|(key, &slots)| zext_entity_links_row_t {
            keyexpr: key.as_ref().map_or(core::ptr::null(), |key| key.as_ptr()),
            reserved_keyexpr: Default::default(),
            links: zext_link_set_t { slots },
        })
        .collect();
    let mut config: z_owned_config_t = unsafe { core::mem::zeroed() };
    // SAFETY: a writable config, and the rows and their keys outlive it.
    unsafe {
        assert_eq!(z_config_default(&mut config), Z_OK);
        let loaned = z_config_loan_mut(&mut config);
        if count > 0 {
            assert_eq!(
                zext_config_set_entity_links(loaned, core::ptr::null(), count),
                Z_ERR_NULL,
                "config_entity_links of rows at null"
            );
        }
        let rc = zext_config_set_entity_links(loaned, rows.as_ptr(), count);
        contract::TABLE.hold("config_entity_links", None, Moment::default(), rc);
        if keys.iter().any(Option::is_none) || slots.contains(&0) {
            assert_ne!(
                rc, Z_OK,
                "config_entity_links of a row with no key or no slot"
            );
        }
        if count == 0 {
            assert_eq!(rc, Z_OK, "config_entity_links of no row");
        }
        assert_eq!(
            zext_config_set_entity_links(loaned, core::ptr::null(), 0),
            Z_OK,
            "config_entity_links taking the table back"
        );
        z_config_drop(z_config_move(&mut config));
    }
}

/// What a link events listener was told, and whether its context was let go.
#[derive(Default)]
struct Listen {
    events: Cell<usize>,
    drops: Cell<usize>,
}

/// The cause of `event` read into a whole struct; a short one is refused with nothing written.
///
/// # Safety
/// `event` is a live event of its `struct_size`.
unsafe fn cause_of(event: *const zext_loaned_link_event_with_cause_t) -> zext_link_cause_t {
    let size = core::mem::size_of::<zext_link_cause_t>();
    let untouched = zext_link_cause_t {
        struct_size: size - 1,
        kind: 0xEE,
        reserved: [0xEE; 3],
        native: -7,
    };
    let mut short = untouched;
    assert_eq!(
        zext_link_event_get_cause(event, &mut short),
        Z_EINVAL,
        "link_event_cause into a struct short of its own"
    );
    assert_eq!(
        short, untouched,
        "link_event_cause wrote into a short struct"
    );
    let mut cause = zext_link_cause_t {
        struct_size: size,
        ..untouched
    };
    assert_eq!(
        zext_link_event_get_cause(event, &mut cause),
        Z_OK,
        "link_event_cause"
    );
    assert!(
        matches!(
            cause.kind,
            ZEXT_LINK_CAUSE_UNSTATED
                | ZEXT_LINK_CAUSE_REFUSED
                | ZEXT_LINK_CAUSE_RESET
                | ZEXT_LINK_CAUSE_TIMEOUT
                | ZEXT_LINK_CAUSE_UNREACHABLE
                | ZEXT_LINK_CAUSE_CLOSED_BY_PEER
                | ZEXT_LINK_CAUSE_RESYNC
                | ZEXT_LINK_CAUSE_OTHER
        ),
        "a link event's cause of kind {}",
        cause.kind
    );
    cause
}

unsafe extern "C" fn on_link_event(
    event: *const zext_loaned_link_event_with_cause_t,
    context: *mut c_void,
) {
    let listen = &*(context as *const Listen);
    assert_eq!(
        listen.drops.get(),
        0,
        "a listener was told an event after its drop"
    );
    assert!(!event.is_null(), "a listener was told a null event");
    let kind = z_link_event_kind(zext_link_event_get_event(event));
    assert!(
        kind == Z_SAMPLE_KIND_PUT || kind == Z_SAMPLE_KIND_DELETE,
        "a link event of kind {kind}"
    );
    let cause = cause_of(event);
    if kind == Z_SAMPLE_KIND_PUT {
        assert_eq!(
            cause.kind, ZEXT_LINK_CAUSE_UNSTATED,
            "a link that came states why it left"
        );
    }
    let mut copy: zext_owned_link_event_with_cause_t = core::mem::zeroed();
    assert_eq!(
        zext_link_event_with_cause_clone(&mut copy, event),
        Z_OK,
        "link_event_with_cause_clone"
    );
    let copied = cause_of(zext_link_event_with_cause_loan(&copy));
    assert_eq!(
        (copied.kind, copied.native),
        (cause.kind, cause.native),
        "a copy of a link event reads another cause"
    );
    zext_link_event_with_cause_drop(zext_link_event_with_cause_move(&mut copy));
    listen.events.set(listen.events.get() + 1);
}

unsafe extern "C" fn on_listen_drop(context: *mut c_void) {
    let listen = &*(context as *const Listen);
    listen.drops.set(listen.drops.get() + 1);
}

type Listener = (Box<Listen>, Box<z_owned_link_events_listener_t>);

// The ended contexts stay boxed so each keeps its address past its drop: a call the library made
// after the drop would land in the assertion that names it, not in freed memory.
#[allow(clippy::vec_box)]
fn listener(
    far: &FarEnd,
    held: &mut Option<Listener>,
    ended: &mut Vec<Box<Listen>>,
    a: &mut Reader,
) {
    if let Some((listen, mut owned)) = held.take() {
        // SAFETY: the listener this input declared, dropped once.
        unsafe { z_link_events_listener_drop(z_link_events_listener_move(&mut *owned)) };
        assert_eq!(
            listen.drops.get(),
            1,
            "a listener's drop(context) did not run at its drop"
        );
        ended.push(listen);
        return;
    }
    let shape = a.u8();
    let listen = Box::<Listen>::default();
    let mut callback = zext_owned_closure_link_event_with_cause_t {
        context: core::ptr::null_mut(),
        call: None,
        drop: None,
    };
    // SAFETY: a local closure the constructor fills, over `listen`, which outlives the listener.
    let made = unsafe {
        zext_closure_link_event_with_cause(
            &mut callback,
            Some(on_link_event),
            Some(on_listen_drop),
            &*listen as *const Listen as *mut c_void,
        )
    };
    assert_eq!(made, Z_OK, "closure_link_event_with_cause");
    let mut options: z_link_events_listener_options_t = unsafe { core::mem::zeroed() };
    // SAFETY: writable options.
    unsafe { z_link_events_listener_options_default(&mut options) };
    options.history = shape & 2 != 0;
    let mut owned: Box<z_owned_link_events_listener_t> = Box::new(unsafe { core::mem::zeroed() });
    // SAFETY: a live session; the closure is moved in once; the options are live for the call.
    let rc = unsafe {
        zext_declare_link_events_listener(
            far.session(),
            &mut *owned,
            zext_closure_link_event_with_cause_move(&mut callback),
            &mut options,
        )
    };
    contract::LISTENER.hold("declare_link_events_listener", None, at(far, false), rc);
    if rc == Z_OK {
        *held = Some((listen, owned));
    } else {
        // The closure is the library's once moved in: a refusal runs its drop before returning.
        assert_eq!(
            listen.drops.get(),
            1,
            "a refused listener's closure was not dropped once"
        );
        ended.push(listen);
    }
}

fn fail(far: &mut FarEnd, a: &mut Reader) {
    let shape = a.u8();
    let size = core::mem::size_of::<zext_link_cause_t>();
    let cause = zext_link_cause_t {
        struct_size: if shape & 1 != 0 { size - 1 } else { size },
        kind: a.u8(),
        reserved: [0; 3],
        native: a.u32() as i32,
    };
    let known = matches!(cause.kind, 0..=5 | 255);
    let rc = far.fail(&cause);
    if shape & 1 != 0 || !known {
        assert_eq!(rc, Z_EINVAL, "transport_failed of a cause it cannot read");
    }
}

/// Bytes a program lends a history, and how many times they came back.
struct Lent {
    words: Vec<u64>,
    released: Box<AtomicUsize>,
}

unsafe extern "C" fn count_release(_bytes: *mut c_void, context: *mut c_void) {
    (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

/// The bytes `size_of` says a history of `samples` samples of `sample_bytes` takes.
fn sized(
    size_of: unsafe extern "C" fn(usize, usize, *mut usize) -> ZResult,
    samples: usize,
    sample_bytes: usize,
) -> usize {
    let mut bytes = usize::MAX;
    // SAFETY: `bytes` is writable.
    let rc = unsafe { size_of(samples, sample_bytes, &mut bytes) };
    assert_eq!(
        rc, Z_OK,
        "a history's size of {samples} samples of {sample_bytes} bytes"
    );
    bytes
}

/// Storage for a history of the shape the next bytes state, sized by `size_of`: the bytes, the
/// storage, the samples it was sized for, whether a door must refuse it with `Z_EINVAL`, and
/// whether the options it is lent in are cut short of their first version, so the size rule
/// refuses them unread and the bytes are not released.
fn lend(
    a: &mut Reader,
    size_of: unsafe extern "C" fn(usize, usize, *mut usize) -> ZResult,
) -> (Lent, zext_history_storage_t, usize, bool, bool) {
    let samples = usize::from(a.u8() % 4) + 1;
    let sample_bytes = usize::from(a.u8()) * 4;
    let need = sized(size_of, samples, sample_bytes);
    let least = sized(size_of, 1, 0);
    assert!(need >= least && least > 0, "a history's size");
    let shape = a.u8();
    let len = if shape & 1 != 0 {
        need
    } else {
        need.saturating_sub(usize::from(a.u8()))
    };
    let misaligned = shape & 2 != 0;
    let overflow = if shape & 4 != 0 { 2 } else { (shape >> 3) & 1 };
    let cut = shape & 0x10 != 0;
    let mut lent = Lent {
        words: vec![0u64; len.div_ceil(8) + 1],
        released: Box::new(AtomicUsize::new(0)),
    };
    let base = lent.words.as_mut_ptr().cast::<u8>();
    let storage = zext_history_storage_t {
        bytes: base.wrapping_add(if misaligned { 4 } else { 0 }).cast(),
        len,
        release: Some(count_release),
        release_context: &*lent.released as *const AtomicUsize as *mut c_void,
        overflow,
        reserved: [0; 7],
    };
    let refused = cut || misaligned || overflow > ZEXT_HISTORY_REFUSE_NEW || len < least;
    (lent, storage, samples, refused, cut)
}

/// Hold a door that took or refused lent bytes to their release: none while taken, once at a
/// refusal of a struct the size rule reads, none for one it refuses.
fn released(door: &str, lent: &Lent, rc: ZResult, read: bool) {
    let count = lent.released.load(Ordering::SeqCst);
    if rc == Z_OK {
        assert_eq!(count, 0, "{door}: bytes released while taken");
    } else {
        assert_eq!(
            count,
            usize::from(read),
            "{door}: a refusal released the bytes {count} times"
        );
    }
}

struct AdvPub {
    owned: Box<ze_owned_advanced_publisher_t>,
    lent: Lent,
}

struct AdvSub {
    owned: Box<ze_owned_advanced_subscriber_t>,
    lent: Lent,
    seen: Box<AdvSeen>,
}

/// What an advanced subscriber was handed, and whether its closure was let go.
#[derive(Default)]
struct AdvSeen {
    samples: Cell<usize>,
    drops: Cell<usize>,
}

unsafe extern "C" fn on_adv_sample(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let seen = &*(context as *const AdvSeen);
    assert_eq!(
        seen.drops.get(),
        0,
        "an advanced subscriber's closure was called after its drop"
    );
    assert!(
        !z_sample_payload(sample).is_null(),
        "a sample handed on has no payload"
    );
    seen.samples.set(seen.samples.get() + 1);
}

unsafe extern "C" fn on_adv_drop(context: *mut c_void) {
    let seen = &*(context as *const AdvSeen);
    seen.drops.set(seen.drops.get() + 1);
}

/// The time the history stamps are read from, and whether it can say it.
#[derive(Default)]
struct Clock {
    fails: AtomicBool,
    secs: AtomicU64,
    nanos: AtomicU32,
}

/// The shape of the clock `zext_session_set_history_clock` reads.
type ReadClock = unsafe extern "C" fn(*mut u64, *mut u32, *mut c_void) -> i8;

unsafe extern "C" fn read_clock(secs: *mut u64, nanos: *mut u32, context: *mut c_void) -> i8 {
    let clock = &*(context as *const Clock);
    if clock.fails.load(Ordering::SeqCst) {
        return 1;
    }
    *secs = clock.secs.load(Ordering::SeqCst);
    *nanos = clock.nanos.load(Ordering::SeqCst);
    0
}

#[derive(Default)]
struct History {
    publisher: Option<AdvPub>,
    subscriber: Option<AdvSub>,
    clock: Box<Clock>,
}

impl History {
    /// Undeclare the publisher, and hold its bytes released once.
    ///
    /// # Safety
    /// The publisher was declared on a session that still stands.
    unsafe fn drop_publisher(&mut self) {
        if let Some(mut publisher) = self.publisher.take() {
            assert_eq!(
                ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut *publisher.owned)),
                Z_OK
            );
            assert_eq!(
                publisher.lent.released.load(Ordering::SeqCst),
                1,
                "an advanced publisher's bytes were not released once at its undeclaration"
            );
        }
    }

    /// Undeclare the subscriber, and hold its bytes released and its closure dropped once.
    ///
    /// # Safety
    /// As [`History::drop_publisher`].
    unsafe fn drop_subscriber(&mut self) {
        if let Some(mut subscriber) = self.subscriber.take() {
            assert_eq!(
                ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(
                    &mut *subscriber.owned
                )),
                Z_OK
            );
            assert_eq!(
                subscriber.lent.released.load(Ordering::SeqCst),
                1,
                "an advanced subscriber's bytes were not released once at its undeclaration"
            );
            assert_eq!(
                subscriber.seen.drops.get(),
                1,
                "an advanced subscriber's closure was not dropped once at its undeclaration"
            );
        }
    }
}

fn history(far: &FarEnd, history: &mut History, a: &mut Reader) {
    match a.u8() % 5 {
        0 if history.publisher.is_none() => {
            let (lent, storage, samples, refused, cut) = lend(a, zext_history_storage_size);
            // The default's size is this build's struct, whatever members its features add.
            let mut ext = zext_advanced_publisher_options_t {
                storage,
                ..zext_advanced_publisher_options_t::DEFAULT
            };
            if cut {
                // The first version ends where the member a program built before it lacks begins.
                ext.struct_size =
                    core::mem::offset_of!(zext_advanced_publisher_options_t, link_history_ms) - 1;
            }
            let mut options: ze_advanced_publisher_options_t = unsafe { core::mem::zeroed() };
            // SAFETY: writable options.
            unsafe { ze_advanced_publisher_options_default(&mut options) };
            let cache = !a.u8().is_multiple_of(4);
            options.cache.is_enabled = cache;
            options.cache.max_samples = samples;
            options.sample_miss_detection.is_enabled = a.u8() & 1 == 1;
            let key = view(KEYS[usize::from(a.u8()) % KEYS.len()]);
            let mut owned: Box<ze_owned_advanced_publisher_t> =
                Box::new(unsafe { core::mem::zeroed() });
            // SAFETY: a live session; the storage's bytes are writable and outlive the publisher.
            let rc = unsafe {
                zext_declare_advanced_publisher(
                    far.session(),
                    &mut *owned,
                    z_view_keyexpr_loan(&key),
                    &options,
                    &ext,
                )
            };
            contract::ADVANCED_DECLARE.hold(
                "declare_advanced_publisher",
                invalid(refused || !cache),
                at(far, false),
                rc,
            );
            released("declare_advanced_publisher", &lent, rc, !cut);
            // SAFETY: the handle the door wrote.
            let live = unsafe { ze_internal_advanced_publisher_check(&*owned) };
            assert_eq!(
                live,
                rc == Z_OK,
                "an advanced publisher's handle against its answer"
            );
            if rc == Z_OK {
                history.publisher = Some(AdvPub { owned, lent });
            }
        }
        1 => {
            if let Some(publisher) = &history.publisher {
                let chained = chained(a.len());
                let mut body = payload(a);
                // SAFETY: a live publisher; the payload is moved once.
                let rc = unsafe {
                    ze_advanced_publisher_put(
                        ze_advanced_publisher_loan(&*publisher.owned),
                        z_bytes_move(&mut body),
                        core::ptr::null_mut(),
                    )
                };
                contract::ADVANCED_WRITE.hold(
                    "advanced_publisher_put",
                    None,
                    Moment {
                        chained,
                        ..at(far, false)
                    },
                    rc,
                );
            }
        }
        2 if history.subscriber.is_none() => {
            let (lent, storage, samples, refused, cut) =
                lend(a, zext_advanced_subscriber_storage_size);
            // The default's size is this build's struct.
            let mut ext = zext_advanced_subscriber_options_t {
                storage,
                ..zext_advanced_subscriber_options_t::DEFAULT
            };
            if cut {
                // As the publisher's options.
                ext.struct_size =
                    core::mem::offset_of!(zext_advanced_subscriber_options_t, link_history) - 1;
            }
            let mut options: ze_advanced_subscriber_options_t = unsafe { core::mem::zeroed() };
            // SAFETY: writable options.
            unsafe { ze_advanced_subscriber_options_default(&mut options) };
            let flags = a.u8();
            options.history.is_enabled = flags & 1 != 0;
            options.history.detect_late_publishers = flags & 2 != 0;
            options.history.max_samples = samples;
            options.recovery.is_enabled = flags & 4 != 0;
            let key = view(KEYS[usize::from(a.u8()) % KEYS.len()]);
            let seen = Box::<AdvSeen>::default();
            let mut closure: z_owned_closure_sample_t = unsafe { core::mem::zeroed() };
            // SAFETY: a writable closure; `seen` outlives every call of it.
            assert_eq!(
                unsafe {
                    z_closure_sample(
                        &mut closure,
                        Some(on_adv_sample),
                        Some(on_adv_drop),
                        &*seen as *const AdvSeen as *mut c_void,
                    )
                },
                Z_OK
            );
            let mut owned: Box<ze_owned_advanced_subscriber_t> =
                Box::new(unsafe { core::mem::zeroed() });
            // SAFETY: as the publisher's; the closure is moved once.
            let rc = unsafe {
                zext_declare_advanced_subscriber(
                    far.session(),
                    &mut *owned,
                    z_view_keyexpr_loan(&key),
                    z_closure_sample_move(&mut closure),
                    &mut options,
                    &ext,
                )
            };
            contract::ADVANCED_DECLARE.hold(
                "declare_advanced_subscriber",
                invalid(refused),
                at(far, false),
                rc,
            );
            released("declare_advanced_subscriber", &lent, rc, !cut);
            // SAFETY: the handle the door wrote.
            let live = unsafe { ze_internal_advanced_subscriber_check(&*owned) };
            assert_eq!(
                live,
                rc == Z_OK,
                "an advanced subscriber's handle against its answer"
            );
            if rc == Z_OK {
                history.subscriber = Some(AdvSub { owned, lent, seen });
            } else {
                assert_eq!(
                    seen.drops.get(),
                    1,
                    "a refused advanced subscriber's closure was not dropped"
                );
            }
        }
        3 => {
            if let Some(subscriber) = &history.subscriber {
                let size = core::mem::size_of::<zext_advanced_subscriber_losses_t>();
                let cut = usize::from(a.u8() & 1);
                let mut losses = zext_advanced_subscriber_losses_t {
                    struct_size: size - cut,
                    reserved_size: [0; 8 - core::mem::size_of::<usize>()],
                    unattributed: u64::MAX,
                };
                // SAFETY: a live subscriber; `losses` is writable for its size.
                let rc = unsafe {
                    zext_advanced_subscriber_get_losses(
                        ze_advanced_subscriber_loan(&*subscriber.owned),
                        &mut losses,
                    )
                };
                contract::OK.hold(
                    "advanced_subscriber_losses",
                    invalid(cut > 0),
                    at(far, false),
                    rc,
                );
                if cut > 0 {
                    assert_eq!(losses.unattributed, u64::MAX, "a refused read wrote");
                } else {
                    assert_eq!(losses.struct_size, size);
                }
            }
            // SAFETY: the session stands.
            unsafe {
                if a.u8() & 1 == 0 {
                    history.drop_publisher();
                } else {
                    history.drop_subscriber();
                }
            }
        }
        _ => {
            let clock = &*history.clock;
            clock.fails.store(a.u8() & 1 == 1, Ordering::SeqCst);
            clock.secs.store(a.u64(), Ordering::SeqCst);
            clock.nanos.store(a.u32(), Ordering::SeqCst);
            let read: Option<ReadClock> = if a.u8() & 1 == 0 {
                Some(read_clock)
            } else {
                None
            };
            // SAFETY: a live session; the clock outlives its setting, taken back before it drops.
            let rc = unsafe {
                zext_session_set_history_clock(
                    far.session(),
                    read,
                    clock as *const Clock as *mut c_void,
                )
            };
            contract::OK.hold("session_history_clock", None, at(far, false), rc);
            let share = usize::from(a.u8() % 8);
            // SAFETY: a live session.
            let rc = unsafe { zext_session_set_history_queryables(far.session(), share) };
            contract::HISTORY_SHARE.hold(
                "session_history_queryables",
                None,
                at(far, share > 0),
                rc,
            );
        }
    }
}

fuzz_target!(|data: &[u8]| {
    // SAFETY: no declaration is handed in.
    let mut far = unsafe {
        FarEnd::open(
            &mut [],
            &[
                (c"entity-link-restriction", c"on"),
                (c"publisher-admission-retry", c"on"),
                (c"write-filter-scope", c"link"),
            ],
        )
    };
    let seen = Box::<Seen>::default();
    let mut held: Vec<Entity> = Vec::new();
    let mut gets: Vec<Get> = Vec::new();
    let mut fed: Vec<Fed> = Vec::new();
    let mut listening: Option<Listener> = None;
    let mut ended: Vec<Box<Listen>> = Vec::new();
    let mut kept = History::default();

    for unit in units(data) {
        let Some((&op, rest)) = unit.split_first() else {
            continue;
        };
        let mut a = Reader::new(rest);
        match op % 12 {
            0 => far.message(rest, (op / 12) % 2 == 0),
            1 => far.raw(rest),
            2 => far.advance(u64::from(a.u16())),
            3 => declare(&far, &seen, &mut held, &mut a),
            4 => write_or_get(&far, &mut gets, &mut a),
            5 => {
                let cut = usize::from(a.u8() & 1);
                for entity in &held {
                    read_set(&far, entity, cut);
                    read_matching(&far, entity, cut);
                }
            }
            6 => write_with_retry(&far, &held, &mut a),
            7 => table(&mut a),
            8 => fail(&mut far, &mut a),
            9 => listener(&far, &mut listening, &mut ended, &mut a),
            10 => channels(&far, &mut fed, &mut a),
            _ => history(&far, &mut kept, &mut a),
        }
    }

    // SAFETY: each was declared on the session, which still stands, and is let go of once.
    unsafe {
        for entity in held.drain(..) {
            undeclare(&far, entity);
        }
        for one in fed.drain(..) {
            one.close();
        }
        if let Some((listen, mut owned)) = listening.take() {
            z_link_events_listener_drop(z_link_events_listener_move(&mut *owned));
            ended.push(listen);
        }
        kept.drop_publisher();
        kept.drop_subscriber();
        contract::OK.hold(
            "session_history_clock taken back",
            None,
            at(&far, false),
            zext_session_set_history_clock(far.session(), None, core::ptr::null_mut()),
        );
        far.close(&mut []);
    }
    for listen in &ended {
        assert_eq!(
            listen.drops.get(),
            1,
            "a listener's drop(context) ran {} times",
            listen.drops.get()
        );
    }
    for get in gets {
        match get.channel {
            None => assert_eq!(
                get.asked.drops.get(),
                1,
                "a get's closure was dropped {} times",
                get.asked.drops.get()
            ),
            Some(channel) => channel.close(),
        }
    }
    drop(kept);
    drop(seen);
});
