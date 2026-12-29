// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! §5.27 `api-compat-pico` — the encoding a querier is DECLARED with is the
//! default encoding of the value of every get through it, measured between two
//! sessions and read off the query a peer's queryable receives.
//!
//! ## What this exists to catch
//!
//! pico keeps the encoding in the querier (`vendor/zenoh-pico/src/net/primitives.c` @
//! `querier->_encoding = encoding == NULL ? _z_encoding_null() : _z_encoding_steal(encoding);`)
//! and a `z_querier_get` that names none of its own sends the query with it
//! (`vendor/zenoh-pico/src/api/api.c` @ `&querier->_encoding);  // it is safe to use alias`).
//! `z_querier_get_options_t` has an encoding of its own, which wins; the declared
//! one is what a program that always sends the same kind of value sets once.
//! `z_declare_querier` here never read `z_querier_options_t::encoding`, so a
//! program that declared it sent every value with none, and neither a link nor
//! a delivery shows that.
//!
//! ## The arms
//!
//! ARM 1 declares a querier with an encoding and gets without one of the get's
//! own: the queryable reads the declared encoding. ARM 2 gets with an encoding of
//! its own on the same querier: the queryable reads THAT one, so the declared
//! encoding is a default and not an override. ARM 3 is the negative arm, a
//! querier declared with NULL options: the queryable reads no encoding, which is
//! what stops ARM 1 passing for a build that stamped one on every query.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// These ask with a get or a querier and answer with a queryable, so they need both ends; the
// sessions are driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY;
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_query, z_closure_reply, z_config_default,
    z_config_loan_mut, z_declare_querier, z_declare_queryable, z_encoding_equals,
    z_encoding_from_str, z_encoding_loan, z_encoding_move, z_encoding_text_plain,
    z_encoding_to_string, z_loaned_query_t, z_loaned_reply_t, z_owned_config_t, z_owned_encoding_t,
    z_owned_querier_t, z_owned_queryable_t, z_owned_session_t, z_querier_get,
    z_querier_get_options_default, z_querier_get_options_t, z_querier_loan, z_querier_move,
    z_querier_options_default, z_querier_options_t, z_query_reply, z_session_loan,
    z_undeclare_querier, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    zp_config_insert, Z_OK,
};

use crate::streams::Streams;
use crate::world::World;

/// How many gets may end unanswered before one reaches the queryable.
const ASKS: usize = 100;

/// The encoding each query carried, rendered as the string a C program reads
/// with `z_encoding_to_string`, or `None` for a NULL encoding, which the accessor never
/// answers.
type Seen = Option<String>;

struct QueryCtx {
    seen: Arc<Mutex<Vec<Seen>>>,
}

unsafe extern "C" fn on_query(query: *const z_loaned_query_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const QueryCtx);
    let enc = wz_capi_pico::z_query_encoding(query);
    let rendered = if enc.is_null() {
        None
    } else {
        let mut out: wz_capi_pico::z_owned_string_t = std::mem::zeroed();
        assert_eq!(z_encoding_to_string(enc, &mut out), Z_OK);
        let loaned = wz_capi_pico::z_string_loan(&out);
        let text = std::str::from_utf8(std::slice::from_raw_parts(
            wz_capi_pico::z_string_data(loaned).cast::<u8>(),
            wz_capi_pico::z_string_len(loaned),
        ))
        .unwrap_or("")
        .to_owned();
        wz_capi_pico::z_string_drop(wz_capi_pico::z_string_move(&mut out));
        Some(text)
    };
    ctx.seen.lock().unwrap().push(rendered);

    // Answer, so the getter's registry closes out rather than waiting on a
    // timeout: the query's own encoding is what this fixture measures.
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, c"demo/qe".as_ptr()), Z_OK);
    let mut payload = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, c"ack".as_ptr()), Z_OK);
    z_query_reply(
        query,
        z_view_keyexpr_loan(&ke),
        z_bytes_move(&mut payload),
        std::ptr::null(),
    );
}

unsafe extern "C" fn on_reply(_reply: *mut z_loaned_reply_t, _ctx: *mut c_void) {}

/// The reply closure's drop: pico's signal that the get has ended (its final
/// arrived, or nothing matched, or it timed out) and its pending-query place is
/// free again. Raises the flag the get waits on and frees it.
unsafe extern "C" fn on_reply_drop(ctx: *mut c_void) {
    let ended = Arc::from_raw(ctx as *const AtomicBool);
    ended.store(true, Ordering::SeqCst);
}

/// A config at its defaults but for two queriers: the getter holds two at once, past what a
/// session opens with.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    // A build that does not read the key gives every session the build's bound.
    if cfg!(feature = "config-limits") {
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                ZEXT_CONFIG_LIMITS_KEY,
                c"MAX_QUERIERS=2".as_ptr()
            ),
            Z_OK
        );
    }
    cfg
}

unsafe fn declare_querier(
    session: &z_owned_session_t,
    options: *mut z_querier_options_t,
) -> z_owned_querier_t {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, c"demo/qe".as_ptr()), Z_OK);
    let mut querier: z_owned_querier_t = std::mem::zeroed();
    assert_eq!(
        z_declare_querier(
            z_session_loan(session),
            &mut querier,
            z_view_keyexpr_loan(&ke),
            options,
        ),
        Z_OK
    );
    querier
}

/// One get through `querier`, with `own_encoding` as the get's own when given,
/// returning once the get has ENDED.
///
/// Each get holds one of the session's pending-query places until it ends, and
/// a get sent while every place is held is refused with
/// `Z_ERR_SYSTEM_OUT_OF_MEMORY`: waiting for each get's end keeps at most one in flight.
unsafe fn get(
    world: &World,
    querier: &z_owned_querier_t,
    own_encoding: Option<&mut z_owned_encoding_t>,
) {
    let ended = Arc::new(AtomicBool::new(false));
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_reply(
            &mut closure,
            Some(on_reply),
            Some(on_reply_drop),
            Arc::into_raw(ended.clone()).cast_mut().cast::<c_void>(),
        ),
        Z_OK
    );
    let mut options: z_querier_get_options_t = std::mem::zeroed();
    z_querier_get_options_default(&mut options);
    if let Some(own) = own_encoding {
        options.encoding = z_encoding_move(own).cast();
    }
    assert_eq!(
        z_querier_get(
            z_querier_loan(querier),
            std::ptr::null(),
            wz_capi_pico::z_closure_reply_move(&mut closure),
            &mut options,
        ),
        Z_OK
    );
    // The get's own timeout (pico's default, 10 s of the program's time) ends every get.
    world.until("the get ends", || ended.load(Ordering::SeqCst));
}

/// What the queryable read, once it has read `n` queries.
fn wait_for(world: &World, seen: &Arc<Mutex<Vec<Seen>>>, n: usize) -> Vec<Seen> {
    world.until("the queries reach the queryable", || {
        seen.lock().unwrap().len() >= n
    });
    let got = seen.lock().unwrap().clone();
    assert_eq!(got.len(), n, "expected {n} queries, got {got:?}");
    got
}

#[test]
fn a_querier_declared_with_an_encoding_sends_it_as_the_default_of_every_get() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();

    unsafe {
        let responder = streams.open_listening(&world, &mut config());

        let seen: Arc<Mutex<Vec<Seen>>> = Arc::new(Mutex::new(Vec::new()));
        let qctx = Box::into_raw(Box::new(QueryCtx { seen: seen.clone() })).cast::<c_void>();
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        let mut qclosure = std::mem::zeroed();
        assert_eq!(
            z_closure_query(&mut qclosure, Some(on_query), None, qctx),
            Z_OK
        );
        let mut qke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut qke, c"demo/qe".as_ptr()), Z_OK);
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

        let getter = streams.open_dialling(&world, &mut config());
        // A get from a session with no link up is refused.
        world.until("the getter's link to come up", || {
            world.faces_up(&getter) > 0
        });

        // A querier declared with an encoding, moved in as a C program does.
        let mut declared_encoding: z_owned_encoding_t = std::mem::zeroed();
        assert_eq!(
            z_encoding_from_str(&mut declared_encoding, c"text/plain".as_ptr()),
            Z_OK
        );
        let mut options: z_querier_options_t = std::mem::zeroed();
        z_querier_options_default(&mut options);
        options.encoding = z_encoding_move(&mut declared_encoding).cast();
        let mut declared = declare_querier(&getter, &mut options);
        assert!(
            z_encoding_equals(z_encoding_loan(&declared_encoding), z_encoding_text_plain()),
            "the declare leaves the moved encoding its id, as zenoh-pico's does"
        );

        // Ask again every 20 ms of the program's time until the queryable's declaration has
        // reached the getter, then forget what crossed: each get has ended, so nothing of the
        // calibration is still on its way.
        let mut asks = 0;
        while seen.lock().unwrap().is_empty() {
            assert!(
                asks < ASKS,
                "CALIBRATION FAILED: no query reached the queryable at all, so nothing \
                 below measures the declared encoding"
            );
            asks += 1;
            get(&world, &declared, None);
            world.for_ms(20);
        }
        seen.lock().unwrap().clear();

        // ARM 1 - a get with no encoding of its own.
        get(&world, &declared, None);
        // ARM 2 - a get with one, on the same querier.
        let mut own: z_owned_encoding_t = std::mem::zeroed();
        assert_eq!(
            z_encoding_from_str(&mut own, c"application/json".as_ptr()),
            Z_OK
        );
        let after_first = wait_for(&world, &seen, 1);
        get(&world, &declared, Some(&mut own));
        let got = wait_for(&world, &seen, 2);
        assert_eq!(after_first[0], Some(String::from("text/plain")));
        assert_eq!(
            got[0],
            Some(String::from("text/plain")),
            "a get with no encoding of its own is sent with the querier's declared one"
        );
        assert_eq!(
            got[1],
            Some(String::from("application/json")),
            "a get's own encoding wins: the declared one is a default and not an override"
        );

        // ARM 3 - the negative arm: a querier declared with nothing.
        seen.lock().unwrap().clear();
        let mut plain = declare_querier(&getter, std::ptr::null_mut());
        get(&world, &plain, None);
        let got = wait_for(&world, &seen, 1);
        assert_eq!(
            got[0],
            Some(String::from("zenoh/bytes")),
            "a querier declared with NULL options sends no encoding, read as the default: \
             ARM 1 measured the option and not something the runtime stamps on every query"
        );

        z_undeclare_querier(z_querier_move(&mut plain));
        z_undeclare_querier(z_querier_move(&mut declared));
        wz_capi_pico::z_undeclare_queryable(wz_capi_pico::z_queryable_move(&mut queryable));
        world.close(getter);
        world.close(responder);
    }
}
