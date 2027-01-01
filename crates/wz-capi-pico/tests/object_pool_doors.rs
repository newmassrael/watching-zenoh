// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The object pools driven through their doors (`zext_object_pool_*`).
//!
//! One test, in a process of its own, because the pools are the process's: the arms run in order
//! against them, and an object another test made while they are reserved would be taken from them.
//! The first object of the process reserves the build's pools, so the arms give those up before a
//! program's own are reserved. A program that reserves its own states the configs it opens from,
//! and each open's config states the values it holds apart from any session as the reservation
//! holds them: an open that states more of one than the pools hold is refused as out of memory.
//! The counts state every entity, so the arms hold in a build whose limits bound none of them.
//! The configs state the held values through the limits key, so the file needs `config-limits`;
//! `object_pool_unread_limits` holds the open of a build without it.
//!
//! The sessions are of a simulated world (`world`) over streams of the program's transport
//! (`streams`), made for the arms that open one and let go of before the pools are given up: the
//! pools are the subject, and no socket of the host is opened.

#![cfg(all(
    feature = "object-pool",
    feature = "peer",
    feature = "config-limits",
    feature = "app-transport",
    feature = "link-tcp",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use wz_test_panics as _;

#[cfg(feature = "call-cause")]
use wz_capi_pico::{call_cause, link_cause};

#[cfg(feature = "object-pool-region")]
#[path = "support/short_storage.rs"]
mod short_storage;
#[path = "support/program_streams.rs"]
mod streams;
#[path = "support/program_world.rs"]
mod world;

use std::ffi::{CStr, CString};
use std::sync::Arc;

use wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY;
use wz_capi_pico::object_pool::{
    zext_object_pool_class_t, zext_object_pool_counts_t, zext_object_pool_get_class,
    zext_object_pool_get_kind, zext_object_pool_kind_t, zext_object_pool_release,
    zext_object_pool_reserve, zext_object_pool_storage_size, ZEXT_OBJECT_POOL_CLASSES,
    ZEXT_OBJECT_POOL_KINDS, ZEXT_OBJECT_POOL_KIND_CONFIG, ZEXT_OBJECT_POOL_KIND_KEYEXPR,
    ZEXT_OBJECT_POOL_KIND_PAYLOAD, ZEXT_OBJECT_POOL_KIND_SAMPLE, ZEXT_OBJECT_POOL_KIND_SESSION,
};
use wz_capi_pico::result::{
    ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_SYSTEM_OUT_OF_MEMORY,
};
use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_copy_from_str, z_bytes_drop, z_bytes_move, z_config_default,
    z_config_loan_mut, z_declare_publisher, z_internal_bytes_check, z_internal_publisher_check,
    z_owned_bytes_t, z_owned_config_t, z_owned_publisher_t, z_owned_session_t, z_publisher_drop,
    z_publisher_move, z_session_loan, z_view_keyexpr_from_str, z_view_keyexpr_loan,
    z_view_keyexpr_t, zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_ERR_NULL,
    Z_OK,
};
use wz_heap::tlsf::LEAST_BLOCK;

use streams::Streams;
use world::World;

/// Every pool as `zext_object_pool_get_class` reports it.
fn classes() -> Vec<zext_object_pool_class_t> {
    (0..ZEXT_OBJECT_POOL_CLASSES)
        .map(|class| {
            let mut out = zext_object_pool_class_t::default();
            // SAFETY: `out` is a live struct.
            assert_eq!(unsafe { zext_object_pool_get_class(class, &mut out) }, Z_OK);
            out
        })
        .collect()
}

fn slots() -> usize {
    classes().iter().map(|class| class.slots).sum()
}

fn in_use() -> usize {
    classes().iter().map(|class| class.in_use).sum()
}

fn refused() -> usize {
    classes().iter().map(|class| class.refused).sum()
}

/// The payload arena as `zext_object_pool_get_kind` reports it, in bytes.
fn arena() -> zext_object_pool_kind_t {
    kind(ZEXT_OBJECT_POOL_KIND_PAYLOAD)
}

/// The slots of the size classes in use and the bytes the payload arena's blocks hold.
fn held() -> (usize, usize) {
    (in_use(), arena().in_use)
}

/// The bytes the marks of `slots` slots take beside them: a bit for each, set while it is out, in
/// whole alignments of a slot.
fn marks_of(slots: usize) -> usize {
    slots.div_ceil(8).next_multiple_of(16)
}

/// The bytes a region holds after `pools` bytes of pools: the block of the process's instruments
/// (`event-ring`, `clock-source`), as many slots as the process's runtime limits lend them, placed
/// at the next multiple of its alignment; none in a build that has neither.
fn instruments_after(pools: usize) -> usize {
    #[cfg(any(feature = "event-ring", feature = "clock-source"))]
    {
        use wz_node_time::instruments::{block_layout, slots_held};
        let block = block_layout(slots_held()).expect("a block an address space holds");
        pools.next_multiple_of(block.align()) + block.size() - pools
    }
    #[cfg(not(any(feature = "event-ring", feature = "clock-source")))]
    {
        let _ = pools;
        0
    }
}

/// The pool of one kind as `zext_object_pool_get_kind` reports it.
fn kind(number: usize) -> zext_object_pool_kind_t {
    let mut out = zext_object_pool_kind_t::default();
    // SAFETY: `out` is a live struct.
    assert_eq!(unsafe { zext_object_pool_get_kind(number, &mut out) }, Z_OK);
    out
}

/// A payload made by the copying constructor, and the code it answered.
unsafe fn payload(text: &CStr) -> (z_owned_bytes_t, i8) {
    let mut bytes: z_owned_bytes_t = std::mem::zeroed();
    let code = z_bytes_copy_from_str(&mut bytes, text.as_ptr());
    (bytes, code)
}

/// A config that listens on `locator`, or dials it, as `key` says, over a transport of
/// `streams`, stating the values the program holds apart from any session as `held` reserved
/// them.
unsafe fn config(
    streams: &Arc<Streams>,
    key: u8,
    locator: &CStr,
    held: &zext_object_pool_counts_t,
) -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    streams.carry(&mut cfg);
    assert_eq!(
        zp_config_insert(z_config_loan_mut(&mut cfg), key, locator.as_ptr()),
        Z_OK
    );
    let stated = CString::new(format!(
        "HELD_SAMPLES={},HELD_REPLIES={},HELD_QUERIES={},HELD_ENCODINGS={},HELD_HELLOS={},\
         HELD_PAYLOAD_BYTES={}",
        held.samples, held.replies, held.queries, held.encodings, held.hellos, held.payload_bytes
    ))
    .expect("a statement");
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            ZEXT_CONFIG_LIMITS_KEY,
            stated.as_ptr()
        ),
        Z_OK
    );
    cfg
}

/// A publisher declared on `key`, and the code its declaration answered.
unsafe fn publisher(session: &z_owned_session_t, key: &CStr) -> (z_owned_publisher_t, i8) {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
    let mut publisher: z_owned_publisher_t = std::mem::zeroed();
    let code = z_declare_publisher(
        z_session_loan(session),
        &mut publisher,
        z_view_keyexpr_loan(&ke),
        std::ptr::null(),
    );
    (publisher, code)
}

/// A key expression `key` declared on `session`, and the code its declaration answered.
unsafe fn declared_keyexpr(
    session: &z_owned_session_t,
    key: &CStr,
) -> (wz_capi_pico::abi::z_owned_keyexpr_t, i8) {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
    let mut declared: wz_capi_pico::abi::z_owned_keyexpr_t = std::mem::zeroed();
    let code = wz_capi_pico::z_declare_keyexpr(
        z_session_loan(session),
        &mut declared,
        z_view_keyexpr_loan(&ke),
    );
    (declared, code)
}

#[test]
fn reserved_pools_give_each_object_a_slot_refuse_the_one_more_and_are_given_up_when_empty() {
    // SAFETY: every owned value below is made and dropped through the library's own doors, once.
    unsafe {
        // ARM 1: nothing reserved, so the first payload reserves the build's pools and takes a
        // block of their payload arena for its bytes, the payload itself lying in its own value;
        // dropped, it gives the block back once, and a second drop of its moved-from value gives
        // nothing. Empty, the build's pools are given up.
        assert_eq!(
            slots(),
            0,
            "CONTROL: nothing is reserved before the first object"
        );
        assert_eq!(classes()[0].slot_bytes, 16);
        assert_eq!(classes()[1].slot_bytes, 32);
        // With none reserved a kind's pool reports the bytes of its slot alone.
        let sample = kind(ZEXT_OBJECT_POOL_KIND_SAMPLE);
        assert!(sample.slot_bytes > 0);
        assert_eq!((sample.slots, sample.in_use, sample.bytes), (0, 0, 0));
        // The arena is reported in bytes, of one byte a slot.
        let unreserved = arena();
        assert_eq!((unreserved.slot_bytes, unreserved.slots), (1, 0));
        let mut untouched = zext_object_pool_kind_t {
            in_use: 9,
            ..Default::default()
        };
        for number in [1, ZEXT_OBJECT_POOL_KINDS] {
            assert_eq!(zext_object_pool_get_kind(number, &mut untouched), Z_EINVAL);
        }
        let session_kind = zext_object_pool_get_kind(ZEXT_OBJECT_POOL_KIND_SESSION, &mut untouched);
        assert_eq!(
            session_kind, ZEXT_ERR_UNSUPPORTED,
            "a session lies in its own arena"
        );
        assert_eq!(untouched.in_use, 9, "a refusal writes nothing");
        let (mut early, code) = payload(c"made before any reservation");
        assert_eq!(code, Z_OK);
        assert!(slots() > 0, "the first object reserved the build's pools");
        assert_eq!(in_use(), 0, "no slot holds it");
        let first = arena();
        assert!(first.slots > 0, "the build's arena is reserved");
        assert!(first.in_use > 0, "its block lies in the arena");
        let control = wz_heap::tlsf::Tlsf::<2, 1>::control_bytes(first.slots);
        assert_eq!(
            first.largest_free_bytes,
            first.slots - control - first.in_use,
            "the arena's area less the block, its control no free byte"
        );
        let unused = zext_object_pool_counts_t {
            configs: 1,
            ..Default::default()
        };
        assert_eq!(
            zext_object_pool_reserve(&unused),
            Z_EINVAL,
            "the build's pools are reserved already"
        );
        z_bytes_drop(z_bytes_move(&mut early));
        assert_eq!(held(), (0, 0), "a dropped payload gives its block back");
        z_bytes_drop(z_bytes_move(&mut early));
        assert_eq!(held(), (0, 0), "and only once");
        assert_eq!(zext_object_pool_release(), Z_OK);
        assert_eq!(slots(), 0);

        // ARM 2: counts that make no pool are refused, and reserve nothing.
        assert_eq!(zext_object_pool_reserve(std::ptr::null()), Z_ERR_NULL);
        let nothing = zext_object_pool_counts_t::default();
        assert_eq!(
            zext_object_pool_reserve(&nothing),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        let unstated = zext_object_pool_counts_t {
            sessions: 1,
            ..Default::default()
        };
        // Sessions alone make no slot: a session and its entities lie in its own arena, and a
        // declared key in the program's own struct, so the counts hold no pool at all, or leave
        // a count at zero whose limit holds no bound.
        let mut needed = 0usize;
        assert_eq!(
            zext_object_pool_storage_size(&unstated, &mut needed),
            Z_ERR_CONFIG_INVALID_VALUE
        );
        assert_eq!(needed, 0);
        assert_eq!(slots(), 0, "a refused plan reserves nothing");

        // ARM 3: one of each entity for one session, a count of two payloads, which no pool reads,
        // as no pool reads those of subscribers, queryables, queriers, liveliness tokens and
        // liveliness subscribers (their handles are their rows) and of declared key expressions
        // (each is the program's own struct), a payload arena of 256 bytes, and the config each
        // open of the arms below is made from, one at a time.
        let counts = zext_object_pool_counts_t {
            sessions: 1,
            publishers: 1,
            subscribers: 1,
            queryables: 1,
            liveliness_tokens: 1,
            liveliness_subscribers: 1,
            bytes: 2,
            configs: 1,
            payload_bytes: 256,
            queriers: 1,
            keyexprs: 1,
            ..Default::default()
        };
        let mut bytes = 0usize;
        assert_eq!(zext_object_pool_storage_size(&counts, &mut bytes), Z_OK);
        // The payload arena lies beside the kinds' slots, of the bytes stated, its allocator's
        // control among them.
        let without_arena = zext_object_pool_counts_t {
            payload_bytes: 0,
            ..counts
        };
        let mut slots_only = 0usize;
        assert_eq!(
            zext_object_pool_storage_size(&without_arena, &mut slots_only),
            Z_OK
        );
        assert_eq!(bytes - slots_only, counts.payload_bytes);
        // A config's slot is its own size where the build's config is larger than the largest
        // class, and no class reports it then.
        let config_slot = kind(ZEXT_OBJECT_POOL_KIND_CONFIG).slot_bytes;
        let largest = classes()[ZEXT_OBJECT_POOL_CLASSES - 1].slot_bytes;
        let configs_reported = usize::from(config_slot <= largest);
        assert_eq!(zext_object_pool_reserve(&counts), Z_OK);
        assert_eq!(zext_object_pool_reserve(&counts), Z_EINVAL, "reserved once");
        // The config alone, and the arena in no class: a session lies in its own arena, and an
        // entity in its session's, as many as the session's limit admits, so no slot holds a
        // session, a publisher, a querier, a subscriber, a queryable, a liveliness token, a
        // liveliness subscriber, a matching listener, a declaration watch or a declared key
        // expression.
        let reported = configs_reported;
        assert_eq!(slots(), reported);
        let laid: usize = classes().iter().map(|class| class.bytes).sum();
        let pools = laid
            + (1 - configs_reported) * config_slot
            + counts.payload_bytes
            + marks_of(counts.configs);
        // The reservation is the bytes the door answered, less what a slot's alignment may skip of a
        // program's memory: the library's context at its head, then the pools and the tail after them.
        let head = bytes
            .checked_sub(SKIPPED + pools + instruments_after(pools))
            .expect("the door answers the pools' bytes at least");
        assert!(head > 0 && head.is_multiple_of(16), "{head}");

        // ARM 4: the arena is its bytes, less the control it carves from them (its shape,
        // `Tlsf<2, 1>`, is docs/size/steps/payload-arena.md 5.1): payloads of a least block each
        // fit until its area is spent, and the next is refused, counted, and left null.
        let reserved = arena();
        assert_eq!(
            (
                reserved.slot_bytes,
                reserved.slots,
                reserved.bytes,
                reserved.in_use
            ),
            (1, counts.payload_bytes, counts.payload_bytes, 0)
        );
        let arena_bytes = counts.payload_bytes;
        let fit =
            (arena_bytes - wz_heap::tlsf::Tlsf::<2, 1>::control_bytes(arena_bytes)) / LEAST_BLOCK;
        assert!(
            fit > 0,
            "{arena_bytes} bytes hold a least block past the control"
        );
        let mut kept: Vec<z_owned_bytes_t> = (0..fit)
            .map(|at| {
                let text = CString::new(format!("held {at}")).expect("no nul");
                let (bytes, code) = payload(&text);
                assert_eq!(code, Z_OK, "payload {at} of {fit}");
                bytes
            })
            .collect();
        let (refused_one, code) = payload(c"one more");
        assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert!(!z_internal_bytes_check(&refused_one));
        // The arena's kind alone counts them, in bytes, and no size class does.
        assert_eq!((in_use(), refused()), (0, 0));
        let full = arena();
        assert_eq!(
            (full.in_use, full.high_water, full.refused),
            (fit * LEAST_BLOCK, fit * LEAST_BLOCK, 1)
        );
        assert!(
            full.largest_free_bytes < LEAST_BLOCK,
            "no least block is free"
        );

        // ARM 4b: a payload no free block of the arena holds is refused before it takes a place,
        // the refusal counted, and left null; the program's buffer is its own still.
        let source = [0x5Au8; 200];
        let mut large: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(
            z_bytes_copy_from_buf(&mut large, source.as_ptr(), source.len()),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
        assert!(!z_internal_bytes_check(&large));
        let after_large = arena();
        assert_eq!(
            (after_large.in_use, after_large.refused),
            (fit * LEAST_BLOCK, 2),
            "no place was taken for it"
        );
        assert_eq!(refused(), 0, "counted in the arena's kind alone");
        assert!(source.iter().all(|&byte| byte == 0x5A));

        // ARM 5: the pools are kept while they hold an object.
        assert_eq!(zext_object_pool_release(), Z_EINVAL);
        assert_eq!(slots(), reported);

        // ARM 6: a pooled payload let go makes room for the next.
        z_bytes_drop(z_bytes_move(&mut kept[0]));
        assert_eq!(arena().in_use, (fit - 1) * LEAST_BLOCK);
        let (mut again, code) = payload(c"again");
        assert_eq!(code, Z_OK);
        assert_eq!(arena().in_use, fit * LEAST_BLOCK);

        // ARM 6b: an open whose config states one more payload byte than the program's arena
        // holds is refused before it dials, as out of memory, and the refusal is counted in the
        // arena's kind; it consumes its config and takes nothing. The world and its streams take
        // no place of the pools.
        let world = World::new();
        let streams = Streams::new();
        let open_in_use = (0, fit * LEAST_BLOCK);
        assert_eq!(held(), open_in_use, "CONTROL: the world takes no place");
        if wz_session_core::caps::HELD_PAYLOAD_BYTES > counts.payload_bytes {
            let past = zext_object_pool_counts_t {
                payload_bytes: counts.payload_bytes + 1,
                ..counts
            };
            let mut past_cfg = config(&streams, Z_CONFIG_LISTEN_KEY, Streams::LOCATOR, &past);
            assert_eq!(
                world.open(&mut past_cfg).err(),
                Some(Z_ERR_SYSTEM_OUT_OF_MEMORY)
            );
            assert_eq!(held(), open_in_use, "nothing taken");
            assert_eq!((refused(), arena().refused), (0, 3), "counted");
        }

        // ARM 7: the one session the counts state is open; a second open is refused before it
        // dials, and consumes its config, for want of a row of its engine's table, which the
        // reservation held to one. Each config states the held values the reservation holds, so the
        // second is refused for the session and not for a held value. Open, the pools hold the
        // payloads' blocks: the config's slot went back as the open read it.
        let mut cfg = config(&streams, Z_CONFIG_LISTEN_KEY, Streams::LOCATOR, &counts);
        let session = world
            .open(&mut cfg)
            .expect("the one session the counts state");
        assert_eq!(held(), open_in_use);
        let mut refused_cfg = config(&streams, Z_CONFIG_CONNECT_KEY, Streams::LOCATOR, &counts);
        assert_eq!(
            world.open(&mut refused_cfg).err(),
            Some(Z_ERR_SYSTEM_OUT_OF_MEMORY)
        );
        assert_eq!(held(), open_in_use);

        // ARM 8: a publisher takes no place of the pools in either engine: its handle is its
        // engine and its write filter, whose row in the session's table keeps the rest of it.
        let (first_publisher, code) = publisher(&session, c"wz/pool/a");
        assert_eq!(code, Z_OK);
        assert!(z_internal_publisher_check(&first_publisher));
        let mut declared: Vec<z_owned_publisher_t> = vec![first_publisher];
        assert_eq!(held(), open_in_use, "no slot for a publisher");

        // ARM 8b: a declared key expression takes no place of the pools either, the count the
        // program stated for them notwithstanding: it is the program's own struct, its text in
        // the session's key arena and its declaration a row of the session's table. No pool
        // reports the kind.
        let (mut key, code) = declared_keyexpr(&session, c"wz/pool/key/a");
        assert_eq!(code, Z_OK);
        let (mut second_key, code) = declared_keyexpr(&session, c"wz/pool/key/b");
        assert_eq!(code, Z_OK, "the count of one is of no effect");
        assert_eq!(held(), open_in_use, "no slot for a declared key");
        let mut keys = zext_object_pool_kind_t::default();
        assert_eq!(
            zext_object_pool_get_kind(ZEXT_OBJECT_POOL_KIND_KEYEXPR, &mut keys),
            ZEXT_ERR_UNSUPPORTED
        );
        for key in [&mut key, &mut second_key] {
            assert_eq!(
                wz_capi_pico::z_undeclare_keyexpr(
                    z_session_loan(&*session),
                    wz_capi_pico::z_keyexpr_move(key)
                ),
                Z_OK
            );
            assert!(!wz_capi_pico::z_internal_keyexpr_check(key));
        }
        assert_eq!(held(), open_in_use);

        // ARM 9: with every object let go but the session, the pools are kept while it is open: it
        // holds a row of its engine's table and no slot. Everything let go, the pools are given up, and the next
        // object reserves the build's pools again: five payloads fit in the build's arena.
        for publisher in &mut declared {
            z_publisher_drop(z_publisher_move(publisher));
        }
        for bytes in &mut kept {
            z_bytes_drop(z_bytes_move(bytes));
        }
        z_bytes_drop(z_bytes_move(&mut again));
        assert_eq!(held(), (0, 0), "a session takes no slot");
        assert_eq!(
            zext_object_pool_release(),
            Z_EINVAL,
            "kept while a session is open"
        );
        assert_eq!(slots(), reported);
        world.close(session);
        drop(streams);
        drop(world);
        assert_eq!(in_use(), 0);
        assert_eq!(zext_object_pool_release(), Z_OK);
        assert_eq!(slots(), 0);
        assert_eq!(zext_object_pool_release(), Z_OK, "nothing to give up");
        let mut after: Vec<z_owned_bytes_t> = (0..5)
            .map(|_| {
                let (bytes, code) = payload(c"after");
                assert_eq!(code, Z_OK, "the build's pools");
                bytes
            })
            .collect();
        assert!(slots() > 0, "the build's pools are reserved again");
        assert_eq!(held(), (0, 5 * LEAST_BLOCK), "five blocks and no slot");
        for bytes in &mut after {
            z_bytes_drop(z_bytes_move(bytes));
        }
        assert_eq!(in_use(), 0);
        assert_eq!(zext_object_pool_release(), Z_OK);
        assert_eq!(slots(), 0);

        // ARM 10: given up, the pools let go of the one session they were reserved for: two
        // sessions open at once over the build's pools, each listening on a locator of its own.
        let world = World::new();
        let streams = Streams::new();
        let open: Vec<_> = [7447, 7448]
            .map(|port| {
                let mut cfg = config(&streams, Z_CONFIG_LISTEN_KEY, &Streams::at(port), &counts);
                world
                    .open(&mut cfg)
                    .expect("the count of sessions went with the pools")
            })
            .into_iter()
            .collect();
        for session in open {
            world.close(session);
        }
        drop(streams);
        drop(world);
        assert_eq!(in_use(), 0);
        assert_eq!(zext_object_pool_release(), Z_OK);
        assert_eq!(slots(), 0);

        #[cfg(feature = "object-pool-region")]
        region_arms(head);
        #[cfg(not(feature = "object-pool-region"))]
        let _ = head;
    }
}

/// The bytes a slot's alignment may skip of memory that starts anywhere, which the storage's size
/// counts.
const SKIPPED: usize = 15;

/// The counts of the pools [`region_arms`] lays.
#[cfg(feature = "object-pool-region")]
fn region_counts() -> zext_object_pool_counts_t {
    zext_object_pool_counts_t {
        payload_bytes: 128,
        ..Default::default()
    }
}

/// The bytes the pools of [`region_counts`] take.
#[cfg(feature = "object-pool-region")]
unsafe extern "C" fn region_size(out: *mut usize) -> i8 {
    zext_object_pool_storage_size(&region_counts(), out)
}

/// The pools laid over memory the program hands over, after the library's context of `head`
/// bytes.
#[cfg(feature = "object-pool-region")]
unsafe fn region_arms(head: usize) {
    use crate::short_storage::lies_in_what_it_was_told;
    use wz_capi_pico::object_pool::zext_object_pool_place;
    use wz_host_test_support::program_storage::ProgramStorage;

    let counts = region_counts();
    let region = ProgramStorage::closed_when_taken_back(region_size);
    let (base, needed) = (region.at(), region.bytes());

    // ARM R1: a refused placement takes nothing, and the bytes the library answered hold the pools
    // from every address, reached no more once they are given up.
    assert_eq!(
        zext_object_pool_place(std::ptr::null_mut(), needed, &counts),
        Z_ERR_NULL
    );
    lies_in_what_it_was_told(region_size, |base, len| {
        let placed = zext_object_pool_place(base, len, &counts);
        if placed == Z_OK {
            let (mut held, code) = payload(c"held");
            assert_eq!(code, Z_OK);
            z_bytes_drop(z_bytes_move(&mut held));
            assert_eq!(zext_object_pool_release(), Z_OK);
        }
        assert_eq!((slots(), arena().slots), (0, 0));
        placed
    });

    // ARM R2: placed, the payloads' bytes lie in the program's memory, and the third is refused.
    assert_eq!(zext_object_pool_place(base, needed, &counts), Z_OK);
    let laid: usize = classes().iter().map(|class| class.bytes).sum::<usize>()
        + arena().bytes
        + marks_of(slots());
    assert_eq!(arena().bytes, counts.payload_bytes);
    assert_eq!(
        needed,
        SKIPPED + head + laid + instruments_after(laid),
        "the context's head is the same whatever the counts"
    );
    assert_eq!(
        zext_object_pool_reserve(&counts),
        Z_EINVAL,
        "placed already"
    );
    let (mut first, code) = payload(c"first");
    assert_eq!(code, Z_OK);
    let (mut second, code) = payload(c"second");
    assert_eq!(code, Z_OK);
    for bytes in [&first, &second] {
        // The owned value's first word is where the payload's bytes start, in their block.
        let start = *(bytes as *const z_owned_bytes_t as *const *const u8);
        let at = start as usize - base as usize;
        assert!(at < needed, "inside the program's memory");
    }
    let (third, code) = payload(c"third");
    assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY);
    assert!(!z_internal_bytes_check(&third));

    // ARM R3: given up once empty, and the memory is the program's again.
    z_bytes_drop(z_bytes_move(&mut first));
    z_bytes_drop(z_bytes_move(&mut second));
    assert_eq!(zext_object_pool_release(), Z_OK);
    assert_eq!((slots(), arena().slots), (0, 0));
    region.take_back();
}
