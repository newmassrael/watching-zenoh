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
use crate::result::{
    ZResult, Z_ERR_SESSION_CLOSED, Z_ERR_TRANSPORT_NOT_AVAILABLE, Z_ERR_TRANSPORT_TX_FAILED, Z_OK,
};
use crate::session::{engine_held, session_handle};
use crate::sim_world::{Fault, Node, Taken, World};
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
    /// The start of a batch window.
    BatchStart,
    /// The stop of a batch window holding a put.
    BatchStop,
}

impl Write {
    /// Whether the write is made on a batch window the client opened, and put a byte in, before
    /// its link failed it.
    fn on_a_window(self) -> bool {
        matches!(self, Self::BatchFlush | Self::BatchStop)
    }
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

/// A get's closure's drop: each counted.
unsafe extern "C" fn count_drop(context: *mut c_void) {
    (*context.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst);
}

/// A subscriber of `listening`'s session on [`KEY`], each sample counted in `heard`, which
/// outlives it.
unsafe fn subscribe(listening: &Node, heard: &AtomicUsize) -> z_owned_subscriber_t {
    let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
    assert_eq!(
        z_closure_sample(
            &mut closure,
            Some(count_sample),
            None,
            core::ptr::from_ref(heard).cast_mut().cast(),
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
    subscriber
}

/// A put of a byte on `zs`, with the default options.
unsafe fn put(zs: *const z_loaned_session_t) -> ZResult {
    let mut bytes = payload();
    z_put(zs, &key(), z_bytes_move(&mut bytes), core::ptr::null())
}

/// Make `write` on `zs`, whose publisher is `publisher`, a get's closure's drop counted in
/// `dropped`.
unsafe fn make(
    write: Write,
    zs: *const z_loaned_session_t,
    publisher: &z_owned_publisher_t,
    dropped: &AtomicUsize,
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
                z_closure_reply(
                    &mut closure,
                    Some(no_reply),
                    Some(count_drop),
                    core::ptr::from_ref(dropped).cast_mut().cast(),
                ),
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
        Write::BatchStart => zp_batch_start(zs),
        Write::BatchStop => zp_batch_stop(zs),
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
        let mut subscriber = subscribe(&listening, &heard);
        #[cfg(feature = "config-policy")]
        if accept {
            world.configure_next_open(|config| {
                let told = crate::config_policy::zext_config_set_policy(
                    config,
                    c"send-without-link".as_ptr(),
                    c"accept".as_ptr(),
                );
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
        if write.on_a_window() {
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
        let code = make(write, zs, &publisher, &AtomicUsize::new(0));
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

/// How many links of `node`'s session are up.
fn faces_up(node: &Node) -> usize {
    // SAFETY: a session of the world's, whose handle stands while the test holds the node.
    unsafe { session_handle(z_session_loan(node.place())) }
        .map_or(0, |handle| engine_held(handle).faces_up())
}

/// Where the client's session stands when the program writes.
#[derive(Clone, Copy, Debug)]
enum Standing {
    /// Open, its one link lost and let go of, and every dial again refused: a session that holds
    /// no transport.
    Unlinked,
    /// Closed by `z_close`.
    Closed,
}

/// Every write a session that stands so is asked.
const STANDING_WRITES: [Write; 7] = [
    Write::Put,
    Write::Delete,
    Write::PublisherPut,
    Write::Get,
    Write::BatchStart,
    Write::BatchFlush,
    Write::BatchStop,
];

/// What zenoh-pico's client answers `write` on a session that stands as `standing`, and the
/// value-absent rule wz holds where pico's differs, under `send-without-link = accept` where
/// `accept`. Unlinked, as pico's client between the loss of its link and its reopen, which
/// clears the transport (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
/// `_z_transport_clear(&zs->_tp);`): a put, a delete or a publisher's put the failed send
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `ret = _Z_ERR_TRANSPORT_TX_FAILED;`), a get
/// `Z_OK`, asking nobody (`vendor/zenoh-pico/src/net/primitives.c` @
/// `return _z_session_is_closed(zn) ? _Z_ERR_SESSION_CLOSED : _Z_RES_OK;`), and a batch door the
/// transport that is not there (`vendor/zenoh-pico/src/transport/transport.c` @
/// `_Z_ERROR_RETURN(_Z_ERR_TRANSPORT_NOT_AVAILABLE);`). A publisher's put is the failed send
/// where its router opened its write filter before the loss, which leaves the filter as it
/// stood, and held back as `Z_OK` where nothing opened it
/// (`vendor/zenoh-pico/src/api/api.c` @ `// Check if write filter is active before writing`).
/// Under accept a put, a delete and a publisher's put are answered sent, as zenoh answers one it handed on. Closed, every call the
/// closed session's code: upstream's put, delete and batch doors read no session check and still
/// send on the transport its close leaves standing, answering `Z_OK`; wz's `z_close` ends the
/// session's links, so it cannot send the write and answers `Z_ERR_SESSION_CLOSED`.
fn ruled(standing: Standing, write: Write, accept: bool) -> ZResult {
    match standing {
        Standing::Closed => Z_ERR_SESSION_CLOSED,
        Standing::Unlinked => match write {
            Write::Put | Write::Delete | Write::PublisherPut if accept => Z_OK,
            Write::Put | Write::Delete | Write::PublisherPut => Z_ERR_TRANSPORT_TX_FAILED,
            Write::Get => Z_OK,
            Write::BatchStart | Write::BatchFlush | Write::BatchStop => {
                Z_ERR_TRANSPORT_NOT_AVAILABLE
            }
        },
    }
}

/// What `write` answers on a client of a new world whose session stands as `standing`, and how
/// many times a get's closure was dropped by the time the call returned (none for any other
/// write). The listening session holds a subscriber of the key, which opens the client's
/// publisher's write filter, where `opened`. The client states `send-without-link = accept`
/// where `accept`.
fn answered_standing(
    standing: Standing,
    write: Write,
    opened: bool,
    accept: bool,
) -> (ZResult, usize) {
    let world = World::new();
    let dropped = AtomicUsize::new(0);
    let heard = AtomicUsize::new(0);
    // SAFETY: every pointer is to a live value of this frame or a session of the world's; each
    // owned value starts null and is let go before the world ends, and `dropped` and `heard`
    // outlive both sessions.
    unsafe {
        let listening = world.listening();
        let mut subscriber = opened.then(|| subscribe(&listening, &heard));
        #[cfg(feature = "config-policy")]
        if accept {
            world.configure_next_open(|config| {
                let told = crate::config_policy::zext_config_set_policy(
                    config,
                    c"send-without-link".as_ptr(),
                    c"accept".as_ptr(),
                );
                assert_eq!(told, Z_OK, "a test build's domain holds accept");
            });
        }
        #[cfg(not(feature = "config-policy"))]
        assert!(!accept, "a build without config-policy states no policy");
        let mut client = world.dialling();
        let zs = z_session_loan(client.place());
        let mut publisher: z_owned_publisher_t = core::mem::zeroed();
        assert_eq!(
            z_declare_publisher(zs, &mut publisher, &key(), core::ptr::null()),
            Z_OK
        );
        world.turns_to_rest();
        if write.on_a_window() {
            assert_eq!(zp_batch_start(zs), Z_OK);
            assert_eq!(put(zs), Z_OK, "a put the open window holds");
        }
        match standing {
            Standing::Unlinked => {
                world.refuse_dials();
                world.fault(&client, Fault::Closed);
                world.turns_until("the loss", || faces_up(&client) == 0);
            }
            Standing::Closed => assert_eq!(world.close(&mut client), Z_OK),
        }
        let code = make(write, zs, &publisher, &dropped);
        let dropped_at_return = dropped.load(Ordering::SeqCst);
        z_publisher_drop(z_publisher_move(&mut publisher));
        if let Some(subscriber) = subscriber.as_mut() {
            z_subscriber_drop(z_subscriber_move(subscriber));
        }
        world.end([client, listening]);
        (code, dropped_at_return)
    }
}

/// Every write of a client whose session holds no transport, its link lost and its dial again
/// refused, or whose session was closed, answers what the table of `ruled` holds, and a get's
/// closure is dropped once before the get returns. Turned red by a put on a session with no
/// transport answered as one on a transport that is not there (`write_unlinked` read only for a
/// session the application drives, or answered `_Z_ERR_TRANSPORT_NOT_AVAILABLE` at the door),
/// a get with no one to ask answered as refused, a write on a closed session answered by its
/// door's own code (`life_refusal`), or a batch door that does not read the session's life.
#[test]
fn a_write_on_a_session_with_no_link_or_closed_answers_as_pico_rules() {
    let differ: Vec<String> = [Standing::Unlinked, Standing::Closed]
        .into_iter()
        .flat_map(|standing| {
            STANDING_WRITES
                .into_iter()
                .map(move |write| (standing, write))
        })
        .filter_map(|(standing, write)| {
            let (code, dropped) = answered_standing(standing, write, true, false);
            let want = ruled(standing, write, false);
            let want_dropped = usize::from(write == Write::Get);
            (code != want || dropped != want_dropped).then(|| {
                format!(
                    "{write:?} {standing:?}: {code} (want {want}), closure dropped {dropped} \
                     (want {want_dropped})"
                )
            })
        })
        .collect();
    assert!(
        differ.is_empty(),
        "{} of {} writes did not answer as ruled:\n{}",
        differ.len(),
        2 * STANDING_WRITES.len(),
        differ.join("\n")
    );
}

/// A publisher's put on a client whose link was lost, its dial again refused, is held back and
/// answered `Z_OK` where nothing opened its write filter before the loss, as zenoh-pico's
/// publisher answers a put its filter holds back whatever its transport. The CONTROL is the same
/// put where the listening session's subscriber opened the filter, the failed send, and a put of
/// the session, which no filter holds back, the failed send too. Turned red by a client's
/// filters judged anew once its link is lost (`Declarations::publish_verdicts` not writing each
/// word back as it stood), or by a session with no transport that holds nothing back.
#[test]
fn a_publisher_put_nothing_opened_is_held_back_once_the_link_is_lost() {
    let (opened, _) = answered_standing(Standing::Unlinked, Write::PublisherPut, true, false);
    assert_eq!(
        opened, Z_ERR_TRANSPORT_TX_FAILED,
        "CONTROL: a put its router's subscriber opened the filter for"
    );
    let (put, _) = answered_standing(Standing::Unlinked, Write::Put, false, false);
    assert_eq!(
        put, Z_ERR_TRANSPORT_TX_FAILED,
        "CONTROL: a put of the session with no transport"
    );
    let (held, _) = answered_standing(Standing::Unlinked, Write::PublisherPut, false, false);
    assert_eq!(held, Z_OK, "a put its filter holds back");
}

/// Under `send-without-link = accept` a put, a delete and a publisher's put on a session that
/// holds no transport are answered sent, and every other row of `ruled` holds as under refuse.
/// Turned red by a session that refuses a write with no transport whatever its policy states.
#[cfg(feature = "config-policy")]
#[test]
fn under_accept_a_write_on_a_session_with_no_link_answers_sent() {
    let differ: Vec<String> = [Standing::Unlinked, Standing::Closed]
        .into_iter()
        .flat_map(|standing| {
            STANDING_WRITES
                .into_iter()
                .map(move |write| (standing, write))
        })
        .filter_map(|(standing, write)| {
            let (code, _) = answered_standing(standing, write, true, true);
            let want = ruled(standing, write, true);
            (code != want).then(|| format!("{write:?} {standing:?}: {code} (want {want})"))
        })
        .collect();
    assert!(
        differ.is_empty(),
        "{} of {} writes under accept did not answer as ruled:\n{}",
        differ.len(),
        2 * STANDING_WRITES.len(),
        differ.join("\n")
    );
}
