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

#![cfg(all(feature = "object-pool", feature = "peer"))]

use std::ffi::{CStr, CString};

use wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY;
use wz_capi_pico::object_pool::{
    zext_object_pool_class_t, zext_object_pool_counts_t, zext_object_pool_get_class,
    zext_object_pool_get_kind, zext_object_pool_kind_t, zext_object_pool_release,
    zext_object_pool_reserve, zext_object_pool_storage_size, ZEXT_OBJECT_POOL_CLASSES,
    ZEXT_OBJECT_POOL_KINDS, ZEXT_OBJECT_POOL_KIND_KEYEXPR,
    ZEXT_OBJECT_POOL_KIND_LARGE_PAYLOAD_BLOCK, ZEXT_OBJECT_POOL_KIND_MEDIUM_PAYLOAD_BLOCK,
    ZEXT_OBJECT_POOL_KIND_SAMPLE, ZEXT_OBJECT_POOL_KIND_SESSION,
    ZEXT_OBJECT_POOL_KIND_SMALL_PAYLOAD_BLOCK,
};
use wz_capi_pico::result::{
    ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_SYSTEM_OUT_OF_MEMORY,
};
use wz_capi_pico::{
    z_bytes_copy_from_buf, z_bytes_copy_from_str, z_bytes_drop, z_bytes_move, z_config_default,
    z_config_loan_mut, z_config_move, z_declare_publisher, z_internal_bytes_check,
    z_internal_publisher_check, z_internal_session_check, z_open, z_owned_bytes_t,
    z_owned_config_t, z_owned_publisher_t, z_owned_session_t, z_publisher_drop, z_publisher_move,
    z_session_drop, z_session_loan, z_session_move, z_view_keyexpr_from_str, z_view_keyexpr_loan,
    z_view_keyexpr_t, zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_ERR_NULL,
    Z_OK,
};
use wz_runtime_tokio_test_support::free_port;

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

/// A config that listens on a port of the loopback, or dials one, as `key` says, stating the
/// values the program holds apart from any session as `held` reserved them.
unsafe fn config(key: u8, held: &zext_object_pool_counts_t) -> z_owned_config_t {
    let endpoint = CString::new(format!("tcp/127.0.0.1:{}", free_port())).expect("a locator");
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(z_config_loan_mut(&mut cfg), key, endpoint.as_ptr()),
        Z_OK
    );
    let stated = CString::new(format!(
        "HELD_SAMPLES={},HELD_REPLIES={},HELD_QUERIES={},HELD_ENCODINGS={},HELD_HELLOS={},\
         HELD_SMALL_PAYLOAD_BLOCKS={},HELD_MEDIUM_PAYLOAD_BLOCKS={},HELD_LARGE_PAYLOAD_BLOCKS={}",
        held.samples,
        held.replies,
        held.queries,
        held.encodings,
        held.hellos,
        held.small_payload_blocks,
        held.medium_payload_blocks,
        held.large_payload_blocks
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

/// A querier declared on `key`, and the code its declaration answered.
#[cfg(feature = "query")]
unsafe fn declared_querier(
    session: &z_owned_session_t,
    key: &CStr,
) -> (wz_capi_pico::z_owned_querier_t, i8) {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
    let mut querier: wz_capi_pico::z_owned_querier_t = std::mem::zeroed();
    let code = wz_capi_pico::z_declare_querier(
        z_session_loan(session),
        &mut querier,
        z_view_keyexpr_loan(&ke),
        std::ptr::null_mut(),
    );
    (querier, code)
}

/// How many of an entity a session that states no limit holds: the build's own value of the limit,
/// the bound it opens at.
fn limited(value: wz_session_core::limit_binding::Quota) -> usize {
    value.most().expect("the build bounds the entity")
}

#[test]
fn reserved_pools_give_each_object_a_slot_refuse_the_one_more_and_are_given_up_when_empty() {
    // SAFETY: every owned value below is made and dropped through the library's own doors, once.
    unsafe {
        // ARM 1: nothing reserved, so the first payload reserves the build's pools and takes a
        // payload block of them for its bytes, the payload itself lying in its own value; dropped,
        // it gives the block back once, and a second drop of its moved-from value gives nothing.
        // Empty, the build's pools are given up.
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
        let mut untouched = zext_object_pool_kind_t {
            in_use: 9,
            ..Default::default()
        };
        for number in [1, ZEXT_OBJECT_POOL_KINDS] {
            assert_eq!(zext_object_pool_get_kind(number, &mut untouched), Z_EINVAL);
        }
        let session_kind = zext_object_pool_get_kind(ZEXT_OBJECT_POOL_KIND_SESSION, &mut untouched);
        if cfg!(feature = "engine-tokio") {
            assert_eq!(
                session_kind, Z_OK,
                "a session of the tokio engine takes a slot"
            );
        } else {
            assert_eq!(
                session_kind, ZEXT_ERR_UNSUPPORTED,
                "a session of the cooperative engine lies in its own arena"
            );
            assert_eq!(untouched.in_use, 9, "a refusal writes nothing");
        }
        let (mut early, code) = payload(c"made before any reservation");
        assert_eq!(code, Z_OK);
        assert!(slots() > 0, "the first object reserved the build's pools");
        assert_eq!(in_use(), 1, "its payload block lies in them, and no slot");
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
        assert_eq!(in_use(), 0, "a dropped payload gives its block back");
        z_bytes_drop(z_bytes_move(&mut early));
        assert_eq!(in_use(), 0, "and only once");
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
        let mut needed = 0usize;
        // The pools read a count left at zero against the limits every session of the ABI opens
        // under, the build's own values.
        let limits = wz_session_core::limits::SessionLimits::BUILD;
        if limits.max_declared_keyexprs().most().is_none() {
            // A limit with no bound leaves a key expression count left at zero with none.
            assert_eq!(
                zext_object_pool_storage_size(&unstated, &mut needed),
                Z_ERR_CONFIG_INVALID_VALUE
            );
            assert_eq!(needed, 0);
        } else {
            assert_eq!(zext_object_pool_storage_size(&unstated, &mut needed), Z_OK);
            assert!(needed > 0);
        }
        assert_eq!(slots(), 0, "a refused plan reserves nothing");

        // ARM 3: one of each entity for one session, a count of two payloads, which no pool reads,
        // as no pool reads those of subscribers, queryables, liveliness tokens and liveliness
        // subscribers (their handles are their rows), four small payload blocks, and the config each open of the arms
        // below is made from, one at a time.
        let counts = zext_object_pool_counts_t {
            sessions: 1,
            publishers: 1,
            subscribers: 1,
            queryables: 1,
            liveliness_tokens: 1,
            liveliness_subscribers: 1,
            bytes: 2,
            configs: 1,
            small_payload_blocks: 4,
            queriers: 1,
            keyexprs: 1,
            ..Default::default()
        };
        let mut bytes = 0usize;
        assert_eq!(zext_object_pool_storage_size(&counts, &mut bytes), Z_OK);
        // The payload blocks lie beside the kinds' slots, each a whole block of the small pool.
        let without_blocks = zext_object_pool_counts_t {
            small_payload_blocks: 0,
            ..counts
        };
        let mut slots_only = 0usize;
        assert_eq!(
            zext_object_pool_storage_size(&without_blocks, &mut slots_only),
            Z_OK
        );
        let blocks = bytes - slots_only;
        assert!(
            blocks >= 4 * 32 && blocks % 64 == 0,
            "four blocks of at least 32 bytes, each a multiple of 16: {blocks}"
        );
        // Bytes of payload are no count of blocks, and are refused rather than read as one.
        let stating_bytes = zext_object_pool_counts_t {
            payload_bytes: 128,
            ..counts
        };
        let mut refused_bytes = 7usize;
        assert_eq!(
            zext_object_pool_storage_size(&stating_bytes, &mut refused_bytes),
            Z_EINVAL
        );
        assert_eq!(refused_bytes, 0);
        // A config's slot is its own size where the build's config is larger than the largest
        // class, and no class reports it then.
        let without_configs = zext_object_pool_counts_t {
            configs: 0,
            ..counts
        };
        let mut bare = 0usize;
        assert_eq!(
            zext_object_pool_storage_size(&without_configs, &mut bare),
            Z_OK
        );
        let config_slot = bytes - bare;
        let largest = classes()[ZEXT_OBJECT_POOL_CLASSES - 1].slot_bytes;
        let configs_reported = usize::from(config_slot <= largest);
        assert_eq!(zext_object_pool_reserve(&counts), Z_OK);
        assert_eq!(zext_object_pool_reserve(&counts), Z_EINVAL, "reserved once");
        // An entity lies in a pool only on the tokio engine: on the cooperative engine it lies in
        // its session's own arena, as many as the session's limit admits, and no pool holds it.
        let pooled = usize::from(cfg!(feature = "engine-tokio"));
        let held_by_plane = pooled * usize::from(cfg!(feature = "query"));
        // The entities whose counts the program left at 0 take the bound of their limit, each in a
        // pool of its own where the engine pools them; on the cooperative engine none lies here.
        let preset = wz_session_core::limits::SessionLimits::BUILD;
        let bound = |has: bool, value| if has { limited(value) } else { 0 };
        let held_at_bounds = pooled
            * (bound(cfg!(feature = "query"), preset.max_pending_queries())
                + bound(
                    cfg!(feature = "liveliness-get"),
                    preset.max_pending_liveliness_gets(),
                )
                + bound(
                    cfg!(any(
                        feature = "remote-declaration-watch",
                        feature = "declarations-synced-event"
                    )),
                    preset.max_decl_watches(),
                )
                + bound(
                    cfg!(feature = "connectivity"),
                    preset.max_transport_events_listeners(),
                )
                + bound(
                    cfg!(feature = "connectivity"),
                    preset.max_link_events_listeners(),
                )
                + bound(cfg!(feature = "advanced"), preset.max_advanced_publishers())
                + bound(
                    cfg!(feature = "advanced"),
                    preset.max_advanced_subscribers(),
                ));
        // The session's handle's slot on the tokio engine (on the cooperative engine the session
        // lies in its arena and takes a row of its engine's table, no slot), the planes' (a
        // querier), the declared key expression, the config and the four payload blocks: no slot for
        // a payload, a publisher, a subscriber, a queryable, a liveliness token or a liveliness
        // subscriber.
        let reported = pooled + held_by_plane + held_at_bounds + 1 + configs_reported + 4;
        assert_eq!(slots(), reported);
        let laid: usize = classes().iter().map(|class| class.bytes).sum();
        assert_eq!(
            laid + (1 - configs_reported) * config_slot,
            bytes,
            "the reservation is the bytes the door answered"
        );

        // ARM 4: four payloads fit, each a block; the fifth is refused, counted, and left null.
        let (mut first, code) = payload(c"first");
        assert_eq!(code, Z_OK);
        let (mut second, code) = payload(c"second");
        assert_eq!(code, Z_OK);
        let (mut third, code) = payload(c"third");
        assert_eq!(code, Z_OK);
        let (mut fourth, code) = payload(c"fourth");
        assert_eq!(code, Z_OK);
        let (fifth, code) = payload(c"fifth");
        assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert!(!z_internal_bytes_check(&fifth));
        assert_eq!((in_use(), refused()), (4, 1));
        // The small blocks' pool alone counts them, and no kind of the same slot size does.
        let small = kind(ZEXT_OBJECT_POOL_KIND_SMALL_PAYLOAD_BLOCK);
        assert_eq!(
            (small.slots, small.in_use, small.high_water, small.refused),
            (4, 4, 4, 1)
        );
        assert_eq!(small.bytes, 4 * small.slot_bytes);
        assert_eq!(kind(ZEXT_OBJECT_POOL_KIND_KEYEXPR).in_use, 0);

        // ARM 4b: a payload no pool of payload blocks has a block for (the small blocks are too
        // small, and the counts state no larger ones) is refused before it takes a place, the
        // refusal counted, and left null; the program's buffer is its own still.
        let source = [0x5Au8; 200];
        let mut large: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(
            z_bytes_copy_from_buf(&mut large, source.as_ptr(), source.len()),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
        assert!(!z_internal_bytes_check(&large));
        assert_eq!((in_use(), refused()), (4, 2), "no place was taken for it");
        // Its refusal is counted against the smallest pool whose blocks would hold it, which
        // has none, and not against the small blocks'.
        assert_eq!(kind(ZEXT_OBJECT_POOL_KIND_SMALL_PAYLOAD_BLOCK).refused, 1);
        assert_eq!(
            kind(ZEXT_OBJECT_POOL_KIND_MEDIUM_PAYLOAD_BLOCK).refused
                + kind(ZEXT_OBJECT_POOL_KIND_LARGE_PAYLOAD_BLOCK).refused,
            1
        );
        assert!(source.iter().all(|&byte| byte == 0x5A));

        // ARM 5: the pools are kept while they hold an object.
        assert_eq!(zext_object_pool_release(), Z_EINVAL);
        assert_eq!(slots(), reported);

        // ARM 6: a pooled payload let go makes room for the next.
        z_bytes_drop(z_bytes_move(&mut second));
        assert_eq!(in_use(), 3);
        let (mut again, code) = payload(c"again");
        assert_eq!(code, Z_OK);
        assert_eq!(in_use(), 4);

        // ARM 6b: an open whose config states one more small payload block than the program's
        // pools hold is refused before it dials, as out of memory, and the refusal is counted in
        // the class of that pool; it consumes its config and takes nothing.
        #[cfg(feature = "config-limits")]
        if wz_session_core::caps::HELD_SMALL_PAYLOAD_BLOCKS > counts.small_payload_blocks {
            let past = zext_object_pool_counts_t {
                small_payload_blocks: counts.small_payload_blocks + 1,
                ..counts
            };
            let mut past_cfg = config(Z_CONFIG_LISTEN_KEY, &past);
            let mut past_session: z_owned_session_t = std::mem::zeroed();
            assert_eq!(
                z_open(
                    &mut past_session,
                    z_config_move(&mut past_cfg),
                    std::ptr::null()
                ),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
            assert!(!z_internal_session_check(&past_session));
            assert_eq!((in_use(), refused()), (4, 3), "counted, and nothing taken");
        }

        // ARM 7: the one session the counts state is open; a second open is refused before it
        // dials, and consumes its config: on the tokio engine for want of its handle's slot, on
        // the cooperative engine for want of a row of its engine's table, which the reservation
        // held to one. Each config states the held values the reservation holds, so the second is
        // refused for the session and not for a held value. Open, the pools hold the four
        // payloads' blocks and, on the tokio engine, the session's slot: the config's slot went
        // back as the open read it.
        let open_in_use = 4 + pooled;
        let mut cfg = config(Z_CONFIG_LISTEN_KEY, &counts);
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
            Z_OK
        );
        assert_eq!(in_use(), open_in_use);
        let mut refused_cfg = config(Z_CONFIG_CONNECT_KEY, &counts);
        let mut second_session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(
                &mut second_session,
                z_config_move(&mut refused_cfg),
                std::ptr::null()
            ),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
        assert!(!z_internal_session_check(&second_session));
        assert_eq!(in_use(), open_in_use);

        // ARM 8: a publisher takes no place of the pools in either engine: its handle is its
        // engine and its write filter, whose row in the session's table keeps the rest of it.
        let (first_publisher, code) = publisher(&session, c"wz/pool/a");
        assert_eq!(code, Z_OK);
        assert!(z_internal_publisher_check(&first_publisher));
        let mut declared: Vec<z_owned_publisher_t> = vec![first_publisher];
        assert_eq!(in_use(), open_in_use, "no slot for a publisher");

        // ARM 8b: the one declared key expression's place is taken; a second declaration is
        // refused, left null, and the place of an undeclared one goes back.
        let (mut key, code) = declared_keyexpr(&session, c"wz/pool/key/a");
        assert_eq!(code, Z_OK);
        assert_eq!(in_use(), open_in_use + 1);
        let (refused_key, code) = declared_keyexpr(&session, c"wz/pool/key/b");
        assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert!(!wz_capi_pico::z_internal_keyexpr_check(&refused_key));
        let keys = kind(ZEXT_OBJECT_POOL_KIND_KEYEXPR);
        assert_eq!((keys.slots, keys.in_use, keys.refused), (1, 1, 1));
        assert_eq!(
            wz_capi_pico::z_undeclare_keyexpr(
                z_session_loan(&session),
                wz_capi_pico::z_keyexpr_move(&mut key)
            ),
            Z_OK
        );
        assert_eq!(
            in_use(),
            open_in_use,
            "an undeclared key gives its place back"
        );
        let keys = kind(ZEXT_OBJECT_POOL_KIND_KEYEXPR);
        assert_eq!((keys.in_use, keys.high_water, keys.refused), (0, 1, 1));

        // ARM 8c: the queriers' places likewise.
        #[cfg(feature = "query")]
        {
            let queriers = if pooled == 1 {
                1
            } else {
                limited(wz_session_core::limits::SessionLimits::BUILD.max_queriers())
            };
            let mut held: Vec<wz_capi_pico::z_owned_querier_t> = (0..queriers)
                .map(|_| {
                    let (querier, code) = declared_querier(&session, c"wz/pool/ask/a");
                    assert_eq!(code, Z_OK);
                    querier
                })
                .collect();
            assert_eq!(in_use(), open_in_use + pooled);
            let (refused_querier, code) = declared_querier(&session, c"wz/pool/ask/b");
            assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY);
            assert!(!wz_capi_pico::z_internal_querier_check(&refused_querier));
            for querier in &mut held {
                assert_eq!(
                    wz_capi_pico::z_undeclare_querier(wz_capi_pico::z_querier_move(querier)),
                    Z_OK
                );
            }
            assert_eq!(
                in_use(),
                open_in_use,
                "an undeclared querier gives its place back"
            );
        }

        // ARM 9: with every object let go but the session, the pools are kept while it is open:
        // on the tokio engine it holds its handle's slot, on the cooperative engine a row of its
        // engine's table and no slot. Everything let go, the pools are given up, and the next
        // object reserves the build's pools again: five payloads fit where the program's held four.
        for publisher in &mut declared {
            z_publisher_drop(z_publisher_move(publisher));
        }
        z_bytes_drop(z_bytes_move(&mut first));
        z_bytes_drop(z_bytes_move(&mut third));
        z_bytes_drop(z_bytes_move(&mut fourth));
        z_bytes_drop(z_bytes_move(&mut again));
        assert_eq!(
            in_use(),
            pooled,
            "the session's slot alone, where it has one"
        );
        assert_eq!(
            zext_object_pool_release(),
            Z_EINVAL,
            "kept while a session is open"
        );
        assert_eq!(slots(), reported);
        z_session_drop(z_session_move(&mut session));
        assert_eq!(in_use(), 0);
        assert_eq!(zext_object_pool_release(), Z_OK);
        assert_eq!(slots(), 0);
        assert_eq!(zext_object_pool_release(), Z_OK, "nothing to give up");
        let mut after: Vec<z_owned_bytes_t> = (0..5)
            .map(|_| {
                let (bytes, code) = payload(c"after");
                assert_eq!(
                    code, Z_OK,
                    "the build's pools, past the four the program's held"
                );
                bytes
            })
            .collect();
        assert!(slots() > 0, "the build's pools are reserved again");
        assert_eq!(in_use(), 5, "five blocks and no slot");
        for bytes in &mut after {
            z_bytes_drop(z_bytes_move(bytes));
        }
        assert_eq!(in_use(), 0);
        assert_eq!(zext_object_pool_release(), Z_OK);
        assert_eq!(slots(), 0);

        // ARM 10: given up, the pools let go of the one session they were reserved for: two
        // sessions open at once over the build's pools, each listening on a port of its own.
        let mut open: Vec<z_owned_session_t> = (0..2)
            .map(|_| {
                let mut cfg = config(Z_CONFIG_LISTEN_KEY, &counts);
                let mut session: z_owned_session_t = std::mem::zeroed();
                assert_eq!(
                    z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
                    Z_OK,
                    "the count of sessions went with the pools"
                );
                session
            })
            .collect();
        for session in &mut open {
            z_session_drop(z_session_move(session));
        }
        assert_eq!(in_use(), 0);
        assert_eq!(zext_object_pool_release(), Z_OK);
        assert_eq!(slots(), 0);

        #[cfg(feature = "object-pool-region")]
        region_arms();
    }
}

/// The pools laid over memory the program hands over.
#[cfg(feature = "object-pool-region")]
unsafe fn region_arms() {
    use wz_capi_pico::object_pool::zext_object_pool_place;

    #[repr(C, align(16))]
    struct Region([u8; 4096]);

    let mut region = Region([0; 4096]);
    let base = region.0.as_mut_ptr();
    let counts = zext_object_pool_counts_t {
        small_payload_blocks: 2,
        ..Default::default()
    };
    let mut needed = 0usize;
    assert_eq!(zext_object_pool_storage_size(&counts, &mut needed), Z_OK);
    assert!((1..=region.0.len() - 16).contains(&needed), "{needed}");

    // ARM R1: a refused placement takes nothing.
    assert_eq!(
        zext_object_pool_place(std::ptr::null_mut(), needed, &counts),
        Z_ERR_NULL
    );
    assert_eq!(
        zext_object_pool_place(base.add(1).cast(), needed, &counts),
        Z_EINVAL,
        "not aligned to a slot"
    );
    assert_eq!(
        zext_object_pool_place(base.cast(), needed - 1, &counts),
        Z_ERR_SYSTEM_OUT_OF_MEMORY
    );
    assert_eq!(slots(), 0);

    // ARM R2: placed, the payloads' bytes lie in the program's memory, and the third is refused.
    assert_eq!(zext_object_pool_place(base.cast(), needed, &counts), Z_OK);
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
    assert_eq!(slots(), 0);
}
