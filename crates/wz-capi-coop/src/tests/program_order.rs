// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one program thread does reaches the wire in the order it did it, while another thread
//! sends beside it: a key expression the thread declares is told to the link before a put the
//! thread makes next names it by its id. No order is kept between two threads' calls, as in
//! zenoh-pico, whose calls each take the session's lock to copy what they send, let it go and
//! then send (`vendor/zenoh-pico/src/session/interest.c` @
//! `_z_resource_slist_t *res_list = _z_resource_slist_clone(zn->_local_resources);`), so two
//! threads' sends meet only at the transmit lock.
//!
//! The session dials the router stand-in and is stepped by its read task.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use wz_capi_port::{PeerLists, SessionApi, SessionDrive, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::wire_id::ExprId;

use super::{config, open_with, CatchAll, Router};

/// The key expressions the ordered thread declares, each followed by a put on its id.
const KEYS: usize = 8;
/// The puts the other thread makes on a key of its own meanwhile.
const BESIDE: usize = 256;
/// How long the router may take to see every put before the test calls the run stalled.
const STALL: Duration = Duration::from_secs(20);

/// A blocking put that reaches the session's peers alone.
fn blocking() -> PublishOptions<'static> {
    PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(CongestionControl::Block)
}

/// A thread that declares each of [`KEYS`] key expressions and puts on its id next, beside a
/// thread that puts on a key of its own, reaches the router in its own order: each put arrives
/// after the declaration it names, and the puts in the order they were made. CONTROL: every put
/// of both threads arrived. Turned red by a declaration whose write a later send of its thread
/// can overtake (one left to another thread or to the read to write).
#[test]
fn one_threads_declaration_reaches_the_wire_before_its_next_put_beside_another_thread() {
    let router = Router::start(CatchAll::None);
    let engine = open_with(config(&router));
    SessionDrive::start_read_task(&*engine).expect("the read task starts");
    let up = Instant::now() + STALL;
    while engine.peer_identities().is_empty() {
        assert!(
            Instant::now() < up,
            "STALL: the session to come up with the router"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let beside = AtomicUsize::new(0);
    let keys: Vec<String> = (0..KEYS).map(|n| format!("order/key/{n}")).collect();
    let (holds, ids): (Vec<_>, Vec<ExprId>) = std::thread::scope(|scope| {
        scope.spawn(|| {
            for n in 0..BESIDE {
                engine
                    .publish_on_wire_all(
                        "order/beside",
                        &WireKey::literal(),
                        &n.to_le_bytes(),
                        &blocking(),
                    )
                    .expect("a blocking put the link carries");
                beside.fetch_add(1, Ordering::SeqCst);
            }
        });
        keys.iter()
            .map(|key| {
                let hold = engine
                    .acquire_keyexpr(key)
                    .expect("room for a key expression declaration");
                let id = hold.mapping_id();
                engine
                    .publish_on_wire_all(key, &WireKey::aliased(id, None), b"after", &blocking())
                    .expect("a blocking put the link carries");
                (hold, id)
            })
            .unzip()
    });
    let named = |seen: &super::Seen| -> Vec<ExprId> {
        seen.push_keys
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| ids.contains(id))
            .collect()
    };
    let stalled = Instant::now() + STALL;
    while router.seen(|seen| named(seen).len() < KEYS || seen.pushes < KEYS + BESIDE) {
        assert!(
            Instant::now() < stalled,
            "STALL: the router saw {} of the {KEYS} puts on declared ids and {} pushes in all",
            router.seen(|seen| named(seen).len()),
            router.seen(|seen| seen.pushes)
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        beside.load(Ordering::SeqCst),
        BESIDE,
        "CONTROL: the other thread made every put"
    );
    assert_eq!(
        router.seen(|seen| seen.undeclared_pushes.clone()),
        Vec::<ExprId>::new(),
        "a put reached the router before the declaration its thread made first"
    );
    assert_eq!(
        router.seen(named),
        ids,
        "the puts on declared ids reached the router out of their thread's order"
    );
    for hold in holds {
        hold.release(&*engine);
    }
    SessionDrive::close(&*engine);
}
