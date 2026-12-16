// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! A client of the simulated world (`crate::sim_world`) whose one link fails the send a write
//! makes, or was told closed before it: a put, a delete, a publisher's put, a get and the flush of
//! a batch each answer the failed send, `_Z_ERR_TRANSPORT_TX_FAILED`, as zenoh-pico's client
//! answers a write its transport did not write
//! (`vendor/zenoh-pico/src/net/primitives.c` @ `ret = _Z_ERR_TRANSPORT_TX_FAILED;`), and nothing
//! of it is answered as sent. One table holds every way the program's stack fails a send against
//! every write, and one run reads all of it.

use core::ffi::c_void;
use core::sync::atomic::{AtomicUsize, Ordering};

use crate::abi::{z_loaned_keyexpr_t, z_owned_bytes_t};
use crate::app_transport::{
    zext_link_result_t, ZEXT_LINK_CLOSED, ZEXT_LINK_FAILED, ZEXT_LINK_OK, ZEXT_LINK_WOULD_BLOCK,
};
use crate::pubsub::{
    z_declare_publisher, z_delete, z_owned_publisher_t, z_publisher_loan, z_publisher_move,
    z_publisher_put,
};
use crate::result::{ZResult, Z_ERR_TRANSPORT_TX_FAILED, Z_OK};
use crate::sim_world::{Fault, Taken, World};
use crate::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_reply, z_closure_reply_move, z_closure_sample,
    z_closure_sample_move, z_declare_subscriber, z_get, z_get_options_default, z_get_options_t,
    z_loaned_reply_t, z_loaned_sample_t, z_loaned_session_t, z_owned_closure_reply_t,
    z_owned_closure_sample_t, z_owned_subscriber_t, z_publisher_drop, z_put, z_session_loan,
    z_subscriber_drop, z_subscriber_move, zp_batch_flush, zp_batch_start, zp_batch_stop,
};

/// How the program's stack answers the send a write makes, or what it told the link before it.
#[derive(Clone, Copy, Debug)]
enum Failure {
    /// `ZEXT_LINK_OK`, saying it took one byte more than it was handed.
    TookMore,
    /// `ZEXT_LINK_CLOSED`, every byte taken.
    Closed,
    /// `ZEXT_LINK_FAILED`, every byte taken.
    Failed,
    /// A value no `ZEXT_LINK_*` constant names, every byte taken.
    Unnamed,
    /// The link was told closed (`ZEXT_LINK_EVENT_CLOSED`) before the write, and no step of the
    /// session ran between.
    ToldClosed,
}

/// Every way the program's stack fails a write's send.
const FAILURES: [Failure; 5] = [
    Failure::TookMore,
    Failure::Closed,
    Failure::Failed,
    Failure::Unnamed,
    Failure::ToldClosed,
];

/// A send's answer that no `ZEXT_LINK_*` constant names.
const UNNAMED: zext_link_result_t = 9;

const _: () = assert!(
    UNNAMED != ZEXT_LINK_OK
        && UNNAMED != ZEXT_LINK_WOULD_BLOCK
        && UNNAMED != ZEXT_LINK_CLOSED
        && UNNAMED != ZEXT_LINK_FAILED
);

/// A write the program makes on the client's session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Write {
    Put,
    Delete,
    PublisherPut,
    Get,
    /// The flush of a batch window holding a put.
    BatchFlush,
}

/// Every write of the table.
const WRITES: [Write; 5] = [
    Write::Put,
    Write::Delete,
    Write::PublisherPut,
    Write::Get,
    Write::BatchFlush,
];

/// The key every write names, which the listening session's subscriber holds.
const KEY: &str = "demo/sent";

fn key() -> z_loaned_keyexpr_t {
    z_loaned_keyexpr_t::borrowed(KEY.as_ptr(), KEY.len())
}

/// A payload of one byte, moved into the call that takes it.
unsafe fn payload() -> z_owned_bytes_t {
    let mut payload: z_owned_bytes_t = core::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
    payload
}

/// The listening session's subscriber's callback: each sample counted.
unsafe extern "C" fn count_sample(_sample: *const z_loaned_sample_t, context: *mut c_void) {
    (*context.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst);
}

/// A get's callback, which no reply reaches: nothing answers the key.
unsafe extern "C" fn no_reply(_reply: *mut z_loaned_reply_t, _context: *mut c_void) {}

/// A put of a byte on `zs`, with the default options.
unsafe fn put(zs: *const z_loaned_session_t) -> ZResult {
    let mut bytes = payload();
    z_put(zs, &key(), z_bytes_move(&mut bytes), core::ptr::null())
}

/// Make `write` on `zs`, whose publisher is `publisher`.
unsafe fn make(
    write: Write,
    zs: *const z_loaned_session_t,
    publisher: &z_owned_publisher_t,
) -> ZResult {
    match write {
        Write::Put => put(zs),
        Write::Delete => z_delete(zs, &key(), core::ptr::null()),
        Write::PublisherPut => {
            let mut bytes = payload();
            z_publisher_put(
                z_publisher_loan(publisher),
                z_bytes_move(&mut bytes),
                core::ptr::null(),
            )
        }
        Write::Get => {
            let mut closure: z_owned_closure_reply_t = core::mem::zeroed();
            assert_eq!(
                z_closure_reply(&mut closure, Some(no_reply), None, core::ptr::null_mut()),
                Z_OK
            );
            let mut options: z_get_options_t = core::mem::zeroed();
            z_get_options_default(&mut options);
            z_get(
                zs,
                &key(),
                c"".as_ptr(),
                z_closure_reply_move(&mut closure),
                &mut options,
            )
        }
        Write::BatchFlush => zp_batch_flush(zs),
    }
}

/// What `write` answers on a client of a new world, whose link fails as `failure` says or takes
/// the write (`None`), and how many samples the listening session's subscriber heard once the
/// world rests after a write the link took. The client states `send-without-link = accept` where
/// `accept`, and opens at its ABI's own value otherwise.
fn answered(failure: Option<Failure>, write: Write, accept: bool) -> (ZResult, usize) {
    let world = World::new();
    let heard = AtomicUsize::new(0);
    // SAFETY: every pointer is to a live value of this frame or a session of the world's; each
    // owned value starts null and is let go before the world ends, and `heard` outlives both
    // sessions.
    unsafe {
        let listening = world.listening();
        let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut closure,
                Some(count_sample),
                None,
                core::ptr::from_ref(&heard).cast_mut().cast(),
            ),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(listening.place()),
                &mut subscriber,
                &key(),
                z_closure_sample_move(&mut closure),
                core::ptr::null(),
            ),
            Z_OK
        );
        #[cfg(feature = "config-policy")]
        if accept {
            world.configure_next_open(|config| {
                // SAFETY: the config the open is about to consume, loaned, and C strings.
                let told = unsafe {
                    crate::config_policy::zext_config_set_policy(
                        config,
                        c"send-without-link".as_ptr(),
                        c"accept".as_ptr(),
                    )
                };
                assert_eq!(told, Z_OK, "a test build's domain holds accept");
            });
        }
        #[cfg(not(feature = "config-policy"))]
        assert!(!accept, "a build without config-policy states no policy");
        let client = world.dialling();
        let zs = z_session_loan(client.place());
        let mut publisher: z_owned_publisher_t = core::mem::zeroed();
        assert_eq!(
            z_declare_publisher(zs, &mut publisher, &key(), core::ptr::null()),
            Z_OK
        );
        world.turns_to_rest();
        if write == Write::BatchFlush {
            assert_eq!(zp_batch_start(zs), Z_OK);
            assert_eq!(put(zs), Z_OK, "a put the open window holds");
        }
        match failure {
            None => {}
            Some(Failure::ToldClosed) => world.fault(&client, Fault::Closed),
            Some(Failure::TookMore) => {
                world.answer_next_send(&client, ZEXT_LINK_OK, Taken::MoreThanGiven);
            }
            Some(Failure::Closed) => world.answer_next_send(&client, ZEXT_LINK_CLOSED, Taken::All),
            Some(Failure::Failed) => world.answer_next_send(&client, ZEXT_LINK_FAILED, Taken::All),
            Some(Failure::Unnamed) => world.answer_next_send(&client, UNNAMED, Taken::All),
        }
        let code = make(write, zs, &publisher);
        if write == Write::BatchFlush {
            let _ = zp_batch_stop(zs);
        }
        if failure.is_none() {
            world.turns_to_rest();
        }
        z_publisher_drop(z_publisher_move(&mut publisher));
        z_subscriber_drop(z_subscriber_move(&mut subscriber));
        world.end([client, listening]);
        (code, heard.load(Ordering::SeqCst))
    }
}

/// Each write a client makes whose link fails its send, by every answer of the program's stack
/// the table holds, or whose link was told closed before it, answers the failed send, as the
/// pico ABI's client opens at `send-without-link = refuse`. The CONTROL is each write on a link
/// that takes it, answered `Z_OK` and heard by the listening session's subscriber (a get by
/// nobody, as nothing answers its key). Turned red by a write whose unicast link took nothing
/// answered as one sent (`leg_outcome` reading a link that is down as one the publish skips, or
/// `leg_sent` reading a send its link lost as taken), a get whose request its link lost answered
/// as one that reached nobody (`face_took`), or a flush that answers `Z_OK` whatever its link's
/// write came to (`SessionLinkActions::flushed`, `batch_door`).
#[test]
fn a_write_whose_link_fails_its_send_answers_the_failed_send() {
    for write in WRITES {
        let (code, heard) = answered(None, write, false);
        assert_eq!(code, Z_OK, "CONTROL: {write:?} on a link that takes it");
        assert!(
            write == Write::Get || heard > 0,
            "CONTROL: {write:?} reached the listening session's subscriber"
        );
    }
    let differ: Vec<String> = FAILURES
        .into_iter()
        .flat_map(|failure| WRITES.into_iter().map(move |write| (failure, write)))
        .filter_map(|(failure, write)| {
            let (code, _) = answered(Some(failure), write, false);
            (code != Z_ERR_TRANSPORT_TX_FAILED)
                .then(|| format!("{write:?} after {failure:?}: {code}"))
        })
        .collect();
    assert!(
        differ.is_empty(),
        "{} of {} writes did not answer the failed send ({Z_ERR_TRANSPORT_TX_FAILED}):\n{}",
        differ.len(),
        FAILURES.len() * WRITES.len(),
        differ.join("\n")
    );
}

/// Under `send-without-link = accept`, as zenoh answers a write it handed on, each write of the
/// table answers `Z_OK` whatever its link made of it. The CONTROL is the same client's write on
/// a link that takes it. Turned red by a session that answers a failed write by its role alone
/// (`SendWithoutLink::fails_unsent` not reading the policy), or by a get that refuses a link a
/// session under accept passes over (`Ending::passes_ended_links`).
#[cfg(feature = "config-policy")]
#[test]
fn under_accept_a_write_whose_link_fails_its_send_answers_sent() {
    for write in WRITES {
        let (code, heard) = answered(None, write, true);
        assert_eq!(code, Z_OK, "CONTROL: {write:?} on a link that takes it");
        assert!(
            write == Write::Get || heard > 0,
            "CONTROL: {write:?} reached the listening session's subscriber"
        );
    }
    let differ: Vec<String> = FAILURES
        .into_iter()
        .flat_map(|failure| WRITES.into_iter().map(move |write| (failure, write)))
        .filter_map(|(failure, write)| {
            let (code, _) = answered(Some(failure), write, true);
            (code != Z_OK).then(|| format!("{write:?} after {failure:?}: {code}"))
        })
        .collect();
    assert!(
        differ.is_empty(),
        "{} of {} writes under accept did not answer Z_OK:\n{}",
        differ.len(),
        FAILURES.len() * WRITES.len(),
        differ.join("\n")
    );
}
