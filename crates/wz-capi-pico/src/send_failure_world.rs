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

use crate::abi::{z_loaned_keyexpr_t, z_owned_bytes_t, z_owned_keyexpr_t};
use crate::app_transport::{
    zext_link_result_t, ZEXT_LINK_CLOSED, ZEXT_LINK_FAILED, ZEXT_LINK_OK, ZEXT_LINK_WOULD_BLOCK,
};
use crate::keyexpr::{
    z_declare_keyexpr, z_keyexpr_drop, z_keyexpr_loan, z_keyexpr_move, z_undeclare_keyexpr,
};
use crate::pubsub::{
    z_declare_publisher, z_delete, z_owned_publisher_t, z_publisher_loan, z_publisher_move,
    z_publisher_put, z_undeclare_publisher, z_undeclare_subscriber,
};
use crate::querier::{
    z_declare_querier, z_owned_querier_t, z_querier_drop, z_querier_get,
    z_querier_get_options_default, z_querier_get_options_t, z_querier_loan, z_querier_move,
    z_undeclare_querier,
};
use crate::result::{
    ZResult, Z_ERR_GENERIC, Z_ERR_SESSION_CLOSED, Z_ERR_TRANSPORT_NOT_AVAILABLE,
    Z_ERR_TRANSPORT_TX_FAILED, Z_OK,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

impl World {
    /// The program's stack fails the next send of `node`'s, or its stream before it, as `failure`
    /// says.
    fn fail_next_write(&self, node: &Node, failure: Failure) {
        let (answer, taken) = match failure {
            Failure::ToldClosed => return self.fault(node, Fault::Closed),
            Failure::TookMore => (ZEXT_LINK_OK, Taken::MoreThanGiven),
            Failure::Closed => (ZEXT_LINK_CLOSED, Taken::All),
            Failure::Failed => (ZEXT_LINK_FAILED, Taken::All),
            Failure::Unnamed => (UNNAMED, Taken::All),
        };
        self.answer_next_send(node, answer, taken);
    }
}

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
    /// A get of a querier the client declared while its link was up.
    QuerierGet,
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

/// A get's closure, which hears no reply, its drop counted in `dropped`.
unsafe fn reply_closure(dropped: &AtomicUsize) -> z_owned_closure_reply_t {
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
    closure
}

/// The entities a write of the table is made through: the client's publisher, and its querier
/// where the write is a querier's get (null otherwise).
struct Writers {
    publisher: z_owned_publisher_t,
    querier: z_owned_querier_t,
}

impl Writers {
    /// The publisher of [`KEY`] on `zs`, and its querier where `write` is a querier's get.
    unsafe fn declare(zs: *const z_loaned_session_t, write: Write) -> Self {
        let mut writers = Self {
            publisher: core::mem::zeroed(),
            querier: core::mem::zeroed(),
        };
        assert_eq!(
            z_declare_publisher(zs, &mut writers.publisher, &key(), core::ptr::null()),
            Z_OK
        );
        if write == Write::QuerierGet {
            assert_eq!(
                z_declare_querier(zs, &mut writers.querier, &key(), core::ptr::null_mut()),
                Z_OK
            );
        }
        writers
    }

    /// Let go of both, a null querier included.
    unsafe fn let_go(mut self) {
        z_publisher_drop(z_publisher_move(&mut self.publisher));
        z_querier_drop(z_querier_move(&mut self.querier));
    }
}

/// Make `write` on `zs` through `writers`, a get's closure's drop counted in `dropped`.
unsafe fn make(
    write: Write,
    zs: *const z_loaned_session_t,
    writers: &Writers,
    dropped: &AtomicUsize,
) -> ZResult {
    let publisher = &writers.publisher;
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
            let mut closure = reply_closure(dropped);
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
        Write::QuerierGet => {
            let mut closure = reply_closure(dropped);
            let mut options: z_querier_get_options_t = core::mem::zeroed();
            z_querier_get_options_default(&mut options);
            z_querier_get(
                z_querier_loan(&writers.querier),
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
    // A get's closure is dropped at the end of its get, which the turns after the write or the
    // sessions' close bring.
    let dropped = AtomicUsize::new(0);
    // SAFETY: every pointer is to a live value of this frame or a session of the world's; each
    // owned value starts null and is let go before the world ends, and `heard` and `dropped`
    // outlive both sessions.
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
        let writers = Writers::declare(zs, write);
        world.turns_to_rest();
        if write.on_a_window() {
            assert_eq!(zp_batch_start(zs), Z_OK);
            assert_eq!(put(zs), Z_OK, "a put the open window holds");
        }
        if let Some(failure) = failure {
            world.fail_next_write(&client, failure);
        }
        let code = make(write, zs, &writers, &dropped);
        if write == Write::BatchFlush {
            let _ = zp_batch_stop(zs);
        }
        if failure.is_none() {
            world.turns_to_rest();
        }
        writers.let_go();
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
/// answered as one sent (`leg_failure` reading a link that is down as one the publish skips, or
/// `leg_sent` reading a send its link lost as taken), a get whose request its link lost answered
/// as one that reached nobody (`face_took`), a flush that answers `Z_OK` whatever its link's
/// write came to (`SessionLinkActions::flushed`, `batch_door`), or a flush that waits on a link
/// whose stack failed its write (`batch_written` reading `write_owed_now` as one that went).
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

/// Counts each query a queryable of the client's own is asked, in the count `context` names.
#[cfg(all(
    feature = "local-queryable",
    feature = "queryable",
    feature = "config-policy"
))]
unsafe extern "C" fn count_query(
    _query: *const crate::query::z_loaned_query_t,
    context: *mut c_void,
) {
    (*context.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst);
}

/// What a get answers on a client that has a queryable of its own on the key, under
/// `local-queryable = on`, whose link fails the get's send as `failure` says or takes it
/// (`None`); how often that queryable was asked, and how often the get's closure was dropped, both
/// as the call returned.
#[cfg(all(
    feature = "local-queryable",
    feature = "queryable",
    feature = "config-policy"
))]
fn asked_beside_its_own(failure: Option<Failure>) -> (ZResult, usize, usize) {
    use crate::query::{
        z_closure_query, z_closure_query_move, z_declare_queryable, z_owned_closure_query_t,
        z_owned_queryable_t, z_queryable_drop, z_queryable_move,
    };
    let world = World::new();
    let (asked, dropped) = (AtomicUsize::new(0), AtomicUsize::new(0));
    // SAFETY: every pointer is to a live value of this frame or a session of the world's; each
    // owned value starts null and is let go of before the world ends, and `asked` and `dropped`
    // outlive both sessions.
    unsafe {
        let listening = world.listening();
        world.configure_next_open(|config| {
            let told = crate::config_policy::zext_config_set_policy(
                config,
                c"local-queryable".as_ptr(),
                c"on".as_ptr(),
            );
            assert_eq!(told, Z_OK, "a build with local-queryable admits it on");
        });
        let client = world.dialling();
        let zs = z_session_loan(client.place());
        let mut closure: z_owned_closure_query_t = core::mem::zeroed();
        let context = core::ptr::from_ref(&asked).cast_mut().cast();
        assert_eq!(
            z_closure_query(&mut closure, Some(count_query), None, context),
            Z_OK
        );
        let mut queryable: z_owned_queryable_t = core::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                zs,
                &mut queryable,
                &key(),
                z_closure_query_move(&mut closure),
                core::ptr::null(),
            ),
            Z_OK
        );
        let writers = Writers::declare(zs, Write::Get);
        world.turns_to_rest();
        if let Some(failure) = failure {
            world.fail_next_write(&client, failure);
        }
        let code = make(Write::Get, zs, &writers, &dropped);
        let told = (
            code,
            asked.load(Ordering::SeqCst),
            dropped.load(Ordering::SeqCst),
        );
        writers.let_go();
        z_queryable_drop(z_queryable_move(&mut queryable));
        world.end([client, listening]);
        told
    }
}

/// A get whose link fails its send, by every answer of the program's stack the table holds, answers
/// the failed send on a client that has a queryable of its own on the key too, and does not ask it,
/// its closure dropped once in the call, as zenoh-pico asks the session's own only once its send
/// succeeded (`vendor/zenoh-pico/src/net/primitives.c` @
/// `if (ret == _Z_RES_OK && allow_local) {`). The CONTROL is the get its link takes, `Z_OK`, which
/// asks that queryable. Turned red by a get that asks the session's own whatever its send came to
/// (`Session::issue_order`), whose answer hides the failed send.
#[cfg(all(
    feature = "local-queryable",
    feature = "queryable",
    feature = "config-policy"
))]
#[test]
fn a_get_whose_link_fails_its_send_asks_no_queryable_of_its_own_session() {
    let (code, asked, _) = asked_beside_its_own(None);
    assert_eq!((code, asked), (Z_OK, 1), "CONTROL: a link that takes it");
    let differ: Vec<String> = FAILURES
        .into_iter()
        .filter_map(|failure| {
            let told = asked_beside_its_own(Some(failure));
            (told != (Z_ERR_TRANSPORT_TX_FAILED, 0, 1)).then(|| format!("{failure:?}: {told:?}"))
        })
        .collect();
    assert!(
        differ.is_empty(),
        "the get's code, how often its own queryable was asked and its closure dropped, not \
         ({Z_ERR_TRANSPORT_TX_FAILED}, 0, 1):\n{}",
        differ.join("\n")
    );
}

/// Under `send-without-link = accept`, as zenoh answers a write it handed on, each write of the
/// table answers `Z_OK` whatever its link made of it. The CONTROL is the same client's write on
/// a link that takes it. Turned red by a session that answers a failed write whatever its policy
/// says (`SessionLinkActions::fails_unsent`), or by a get that refuses a link a session under accept
/// passes over (`Ending::passes_ended_links`).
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
const STANDING_WRITES: [Write; 8] = [
    Write::Put,
    Write::Delete,
    Write::PublisherPut,
    Write::Get,
    Write::QuerierGet,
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
/// `return _z_session_is_closed(zn) ? _Z_ERR_SESSION_CLOSED : _Z_RES_OK;`), a querier's get
/// `Z_OK` too, held back by its filter or asking nobody, its closure dropped in the call
/// (`vendor/zenoh-pico/src/api/api.c` @ `} else if (closure.drop != NULL) {`), and a batch door the
/// transport that is not there (`vendor/zenoh-pico/src/transport/transport.c` @
/// `_Z_ERROR_RETURN(_Z_ERR_TRANSPORT_NOT_AVAILABLE);`). A publisher's put is the failed send
/// whether or not its router opened its write filter before the loss: pico keeps the filter as it
/// stood and answers `Z_OK` to a put it drops where nothing opened it
/// (`vendor/zenoh-pico/src/api/api.c` @ `// Check if write filter is active before writing`),
/// and wz answers no write as sent for what a peer that is gone had said.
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
            Write::Get | Write::QuerierGet => Z_OK,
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
        let writers = Writers::declare(zs, write);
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
        let code = make(write, zs, &writers, &dropped);
        let dropped_at_return = dropped.load(Ordering::SeqCst);
        writers.let_go();
        if let Some(subscriber) = subscriber.as_mut() {
            z_subscriber_drop(z_subscriber_move(subscriber));
        }
        world.end([client, listening]);
        (code, dropped_at_return)
    }
}

/// Every write of a client whose session holds no transport, its link lost and its dial again
/// refused, or whose session was closed, answers what the table of `ruled` holds, and the closure
/// of a get or of a querier's get is dropped once before the get returns. Turned red by a put on a session with no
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
            let want_dropped = usize::from(matches!(write, Write::Get | Write::QuerierGet));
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

/// A start whose window stands open answers `_Z_ERR_GENERIC`, behind a flush too, and a stop alone
/// lets the next start answer `Z_OK`
/// (`vendor/zenoh-pico/src/transport/transport.c` @ `if (ztc->_batch_state == _Z_BATCHING_ACTIVE) {`).
/// The CONTROL is the flush and the stop, each `Z_OK` with a window and with none. Turned red by
/// a door that answers the second start as taken.
#[test]
fn a_start_on_an_open_window_answers_as_pico() {
    let world = World::new();
    let listening = world.listening();
    let client = world.dialling();
    world.turns_to_rest();
    // SAFETY: a session of the world's.
    let answers = unsafe {
        let zs = z_session_loan(client.place());
        [
            zp_batch_flush(zs),
            zp_batch_stop(zs),
            zp_batch_start(zs),
            zp_batch_start(zs),
            zp_batch_flush(zs),
            zp_batch_start(zs),
            zp_batch_stop(zs),
            zp_batch_start(zs),
            zp_batch_stop(zs),
        ]
    };
    world.end([client, listening]);
    assert_eq!(
        answers,
        [
            Z_OK,
            Z_OK,
            Z_OK,
            Z_ERR_GENERIC,
            Z_OK,
            Z_ERR_GENERIC,
            Z_OK,
            Z_OK,
            Z_OK
        ]
    );
}

/// A publisher's put on a client whose link was lost, its dial again refused, answers the failed
/// send where nothing opened its write filter before the loss too: no peer is left to judge the
/// write by, and it reached nobody. The CONTROL is the same put where the listening session's
/// subscriber opened the filter, and a put of the session, which no filter holds back. Turned red
/// by a session with no transport that judges a write by what its last link left
/// (`Declarations::write_verdicts_at`), which answers it `Z_OK` with nobody told.
#[test]
fn a_publisher_put_nothing_opened_is_refused_once_the_link_is_lost() {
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
    #[cfg(feature = "config-policy")]
    {
        let (kept, _) = answered_standing(Standing::Unlinked, Write::PublisherPut, false, true);
        assert_eq!(
            kept, Z_OK,
            "CONTROL: a client that accepts one with no link"
        );
    }
    let (unopened, _) = answered_standing(Standing::Unlinked, Write::PublisherPut, false, false);
    assert_eq!(
        unopened, Z_ERR_TRANSPORT_TX_FAILED,
        "a put of a publisher nothing opened the filter for"
    );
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

/// A declaration the client's program makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Declaration {
    /// `z_declare_keyexpr` of a key the session has not declared.
    Keyexpr,
    /// `z_declare_keyexpr` of a key the session declared whole while its link was up.
    KeyexprAgain,
    Publisher,
    /// A publisher on a key the session declared whole while its link was up.
    PublisherOnDeclared,
    Querier,
    /// A querier on a key the session declared whole while its link was up.
    QuerierOnDeclared,
    Subscriber,
    /// A subscriber on a key the session declared whole while its link was up.
    SubscriberOnDeclared,
    #[cfg(feature = "queryable")]
    Queryable,
    #[cfg(feature = "liveliness")]
    Token,
    #[cfg(feature = "liveliness")]
    LivelinessSubscriber,
    /// A liveliness subscriber on a key the session declared whole while its link was up.
    #[cfg(feature = "liveliness")]
    LivelinessSubscriberOnDeclared,
}

impl Declaration {
    /// Whether the declaration names the key the session declared, not a view of its text.
    fn on_declared(self) -> bool {
        match self {
            Self::KeyexprAgain
            | Self::PublisherOnDeclared
            | Self::QuerierOnDeclared
            | Self::SubscriberOnDeclared => true,
            #[cfg(feature = "liveliness")]
            Self::LivelinessSubscriberOnDeclared => true,
            _ => false,
        }
    }
}

/// Every declaration of the table the build carries.
fn declarations() -> Vec<Declaration> {
    #[allow(unused_mut)]
    let mut all = vec![
        Declaration::Keyexpr,
        Declaration::KeyexprAgain,
        Declaration::Publisher,
        Declaration::PublisherOnDeclared,
        Declaration::Querier,
        Declaration::QuerierOnDeclared,
        Declaration::Subscriber,
        Declaration::SubscriberOnDeclared,
    ];
    #[cfg(feature = "queryable")]
    all.push(Declaration::Queryable);
    #[cfg(feature = "liveliness")]
    all.extend([
        Declaration::Token,
        Declaration::LivelinessSubscriber,
        Declaration::LivelinessSubscriberOnDeclared,
    ]);
    all
}

/// Where the client's session stands when the program declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Linked {
    /// Its link up.
    Up,
    /// Its one link lost and let go of, and every dial again refused.
    Lost,
    /// Driven by the application, whose steps have not brought its link up yet.
    NeverUp,
    /// Its link failed the undeclaration of a subscriber so, and no step of the session read the
    /// link's end yet.
    Refused(Failure),
    /// Its link up, and failing the declaration's first send so.
    Fails(Failure),
    /// Its link up, and failing the first send of the undeclaration of what was declared so.
    FailsAfter(Failure),
}

/// What zenoh-pico's client answers `declaration` once its link is lost and its transport
/// cleared, or wz's rule of a session pico never has, a link that refused a change being lost
/// from then on: every declaration that sends fails
/// its first send (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `ret = _Z_ERR_TRANSPORT_NOT_AVAILABLE;`), a key not declared whole being declared first
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `ret = _z_send_declare(zn, &n_msg);`), so each
/// answers `_Z_ERR_TRANSPORT_NOT_AVAILABLE`; a key declared whole again sends nothing and is
/// `Z_OK` (`vendor/zenoh-pico/src/session/keyexpr.c` @
/// `_z_declared_keyexpr_is_fully_optimized(keyexpr, _Z_RC_IN_VAL(zs))`); a publisher or a querier
/// on such a key fails its filter's Interest, the generic error
/// (`vendor/zenoh-pico/src/net/filtering.c` @ `_Z_ERROR_RETURN(_Z_ERR_GENERIC);`); a subscriber
/// on it fails its own declaration (`vendor/zenoh-pico/src/net/primitives.c` @
/// `z_result_t res = _z_send_declare(_Z_RC_IN_VAL(zn), &n_msg);`); a liveliness subscriber on it
/// fails its Interest, the failed send (`vendor/zenoh-pico/src/net/liveliness.c` @
/// `res = _Z_ERR_TRANSPORT_TX_FAILED;`). Under `send-without-link = accept`, as zenoh keeps a
/// declaration for the link that comes up, and with the link up, each is `Z_OK`; so is each on a
/// session the application drives before its link first comes up, which pico's open, returning
/// only with a link up, has no such session of: wz keeps the declaration and tells it to the link
/// that comes up.
fn ruled_declaration(linked: Linked, declaration: Declaration, accept: bool) -> ZResult {
    if accept || !matches!(linked, Linked::Lost | Linked::Refused(_)) {
        return Z_OK;
    }
    match ruled_unsent(declaration) {
        #[cfg(feature = "liveliness")]
        unsent if declaration == Declaration::LivelinessSubscriberOnDeclared => unsent,
        Z_ERR_TRANSPORT_TX_FAILED => Z_ERR_TRANSPORT_NOT_AVAILABLE,
        ruled => ruled,
    }
}

/// What zenoh-pico's client answers `declaration` whose first send its link fails: the failed send
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_send_declare(`), where the
/// declaration sends one; the generic error where that send is a filter's Interest
/// (`vendor/zenoh-pico/src/net/filtering.c` @ `_Z_ERROR_RETURN(_Z_ERR_GENERIC);`), its key
/// declared whole before. On the text of the declared [`KEY`] the first send is the key's
/// declaration, told again under the id its peer holds it by
/// (`vendor/zenoh-pico/src/session/resource.c` @ `declaration of already declared resource`).
fn ruled_unsent(declaration: Declaration) -> ZResult {
    match declaration {
        Declaration::KeyexprAgain => Z_OK,
        Declaration::PublisherOnDeclared | Declaration::QuerierOnDeclared => Z_ERR_GENERIC,
        _ => Z_ERR_TRANSPORT_TX_FAILED,
    }
}

/// What zenoh-pico's client answers the undeclaration of `declaration`, made on `key`, whose first
/// send its link fails: the failed send (`vendor/zenoh-pico/src/net/primitives.c` @
/// `ret = _Z_ERR_TRANSPORT_TX_FAILED;`), but `Z_OK` for a publisher's and a querier's, which read no
/// answer of their filter's end (`vendor/zenoh-pico/src/net/filtering.c` @
/// `_z_remove_interest(_Z_RC_IN_VAL(&s), filter->_interest_id);`), and for a key another
/// declaration of the session still holds, which sends nothing
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `} else if (ret > 0) {`).
fn ruled_undeclared(declaration: Declaration, key: &str) -> ZResult {
    match declaration {
        Declaration::Keyexpr if key == KEY => Z_OK,
        Declaration::KeyexprAgain
        | Declaration::Publisher
        | Declaration::PublisherOnDeclared
        | Declaration::Querier
        | Declaration::QuerierOnDeclared => Z_OK,
        _ => Z_ERR_TRANSPORT_TX_FAILED,
    }
}

/// A sample closure that hears nothing.
unsafe fn sample_closure() -> z_owned_closure_sample_t {
    let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
    assert_eq!(
        z_closure_sample(&mut closure, None, None, core::ptr::null_mut()),
        Z_OK
    );
    closure
}

/// Make `declaration` on `zs` on the key `on` and, past `between`, undeclare what it declared (a
/// refused one is left null): what the two answered.
unsafe fn declare(
    declaration: Declaration,
    zs: *const z_loaned_session_t,
    on: *const z_loaned_keyexpr_t,
    between: &dyn Fn(),
) -> [ZResult; 2] {
    match declaration {
        Declaration::Keyexpr | Declaration::KeyexprAgain => {
            let mut declared: z_owned_keyexpr_t = core::mem::zeroed();
            let code = z_declare_keyexpr(zs, &mut declared, on);
            between();
            [code, z_undeclare_keyexpr(zs, z_keyexpr_move(&mut declared))]
        }
        Declaration::Publisher | Declaration::PublisherOnDeclared => {
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            let code = z_declare_publisher(zs, &mut publisher, on, core::ptr::null());
            between();
            [
                code,
                z_undeclare_publisher(z_publisher_move(&mut publisher)),
            ]
        }
        Declaration::Querier | Declaration::QuerierOnDeclared => {
            let mut querier: z_owned_querier_t = core::mem::zeroed();
            let code = z_declare_querier(zs, &mut querier, on, core::ptr::null_mut());
            between();
            [code, z_undeclare_querier(z_querier_move(&mut querier))]
        }
        Declaration::Subscriber | Declaration::SubscriberOnDeclared => {
            let mut closure = sample_closure();
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let code = z_declare_subscriber(
                zs,
                &mut subscriber,
                on,
                z_closure_sample_move(&mut closure),
                core::ptr::null(),
            );
            between();
            [
                code,
                z_undeclare_subscriber(z_subscriber_move(&mut subscriber)),
            ]
        }
        #[cfg(feature = "queryable")]
        Declaration::Queryable => {
            use crate::query::{
                z_closure_query, z_closure_query_move, z_declare_queryable,
                z_owned_closure_query_t, z_owned_queryable_t, z_queryable_move,
                z_undeclare_queryable,
            };
            let mut answer: z_owned_closure_query_t = core::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut answer, None, None, core::ptr::null_mut()),
                Z_OK
            );
            let mut queryable: z_owned_queryable_t = core::mem::zeroed();
            let code = z_declare_queryable(
                zs,
                &mut queryable,
                on,
                z_closure_query_move(&mut answer),
                core::ptr::null(),
            );
            between();
            [
                code,
                z_undeclare_queryable(z_queryable_move(&mut queryable)),
            ]
        }
        #[cfg(feature = "liveliness")]
        Declaration::Token => {
            use crate::liveliness::{
                z_liveliness_declare_token, z_liveliness_token_move, z_liveliness_undeclare_token,
                z_owned_liveliness_token_t,
            };
            let mut token: z_owned_liveliness_token_t = core::mem::zeroed();
            let code = z_liveliness_declare_token(zs, &mut token, on, core::ptr::null());
            between();
            [
                code,
                z_liveliness_undeclare_token(z_liveliness_token_move(&mut token)),
            ]
        }
        #[cfg(feature = "liveliness")]
        Declaration::LivelinessSubscriber | Declaration::LivelinessSubscriberOnDeclared => {
            let mut closure = sample_closure();
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let code = crate::liveliness::z_liveliness_declare_subscriber(
                zs,
                &mut subscriber,
                on,
                z_closure_sample_move(&mut closure),
                core::ptr::null_mut(),
            );
            between();
            [
                code,
                z_undeclare_subscriber(z_subscriber_move(&mut subscriber)),
            ]
        }
    }
}

/// What `declaration` answers on a client of a new world that stands as `linked`, which declared
/// [`KEY`] whole as it opened, under `send-without-link = accept` where `accept`, and what the
/// undeclaration after it answers. One not on the declared key names `text`.
fn declared_on(linked: Linked, declaration: Declaration, accept: bool, text: &str) -> [ZResult; 2] {
    let world = World::new();
    // SAFETY: every pointer is to a live value of this frame or a session of the world's; each
    // owned value starts null and is let go of before the world ends.
    unsafe {
        let listening = world.listening();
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
        let client = match linked {
            Linked::NeverUp => world.driven(),
            _ => world.dialling(),
        };
        let zs = z_session_loan(client.place());
        let mut whole: z_owned_keyexpr_t = core::mem::zeroed();
        assert_eq!(z_declare_keyexpr(zs, &mut whole, &key()), Z_OK);
        let mut gone: z_owned_subscriber_t = core::mem::zeroed();
        if let Linked::Refused(_) = linked {
            let mut closure = sample_closure();
            let made = z_declare_subscriber(
                zs,
                &mut gone,
                &z_loaned_keyexpr_t::borrowed("demo/gone".as_ptr(), 9),
                z_closure_sample_move(&mut closure),
                core::ptr::null(),
            );
            assert_eq!(made, Z_OK, "CONTROL: a link that is up takes it");
        }
        if linked != Linked::NeverUp {
            world.turns_to_rest();
        }
        if linked == Linked::Lost {
            world.refuse_dials();
            world.fault(&client, Fault::Closed);
            world.turns_until("the loss", || faces_up(&client) == 0);
        }
        if let Linked::Refused(failure) = linked {
            world.refuse_dials();
            world.fail_next_write(&client, failure);
            let undeclared = z_undeclare_subscriber(z_subscriber_move(&mut gone));
            let failed = [Z_ERR_TRANSPORT_TX_FAILED, Z_OK][usize::from(accept)];
            assert_eq!(
                undeclared, failed,
                "CONTROL: the link fails the undeclaration by {failure:?}"
            );
        }
        let view = z_loaned_keyexpr_t::borrowed(text.as_ptr(), text.len());
        let on: *const z_loaned_keyexpr_t = if declaration.on_declared() {
            z_keyexpr_loan(&whole)
        } else {
            &view
        };
        if let Linked::Fails(failure) = linked {
            world.fail_next_write(&client, failure);
        }
        let answers = declare(declaration, zs, on, &|| {
            if let Linked::FailsAfter(failure) = linked {
                world.fail_next_write(&client, failure);
            }
        });
        z_keyexpr_drop(z_keyexpr_move(&mut whole));
        world.end([client, listening]);
        answers
    }
}

/// What `declaration` answers as [`declared_on`] makes it, on a view of [`KEY`].
fn declared(linked: Linked, declaration: Declaration, accept: bool) -> ZResult {
    let [code, _] = declared_on(linked, declaration, accept, KEY);
    code
}

/// Every declaration of the table on a client whose link was lost, its dial again refused,
/// answers what zenoh-pico's client answers it once its transport is cleared, the table of
/// `ruled_declaration`, and answers the same once its link failed an earlier undeclaration, before
/// the session read the link's end; the CONTROL is each declaration with the link up, `Z_OK`, and each on a
/// session the application drives before its link first comes up, `Z_OK` as wz keeps it. Turned
/// red by a declaration the session keeps whatever its link (`Session::declaration_unlinked` not
/// read by `declaration_prologue`, or `KeyStated::needs_link` not stated by an entity's door), one refused before any link came up (`links_so_far` not
/// read), one kept as told between a link's refusal and its end (`faces_reached` counting a face
/// that hears no change), or a refusal answered by one code for every kind (`Told::unsent`).
#[test]
fn a_declaration_after_the_link_is_lost_answers_as_pico_rules() {
    let stands: Vec<Linked> = [Linked::Up, Linked::Lost, Linked::NeverUp]
        .into_iter()
        .chain(FAILURES.map(Linked::Refused))
        .collect();
    let differ: Vec<String> = stands
        .iter()
        .flat_map(|linked| {
            declarations()
                .into_iter()
                .map(move |declaration| (*linked, declaration))
        })
        .filter_map(|(linked, declaration)| {
            let code = declared(linked, declaration, false);
            let want = ruled_declaration(linked, declaration, false);
            (code != want).then(|| format!("{declaration:?} {linked:?}: {code} (want {want})"))
        })
        .collect();
    assert!(
        differ.is_empty(),
        "{} of {} declarations did not answer as ruled:\n{}",
        differ.len(),
        stands.len() * declarations().len(),
        differ.join("\n")
    );
}

/// A key no session of the world has declared.
const FRESH: &str = "demo/fresh";

/// Every declaration of the table whose first send its client's link fails, by every answer of the
/// program's stack the table holds, answers what zenoh-pico's client answers the send it made in
/// the call, and so does its undeclaration whose first send is failed
/// (`vendor/zenoh-pico/src/link/link.c` @ `z_result_t _z_link_send_wbuf(`): on a key the session
/// has not declared, and on the text of one it has. The CONTROL is each on a link that takes both,
/// `Z_OK` twice. Turned red by a send of the session's own whose link's failure is not its answer
/// (`OutboundMessage::told`), which a key and the entity on it in one frame show, as no second
/// send of the call meets the link's closed gate; by an operation that reads no refusal of the
/// rows it tells once it has decided (`Session::planned_whole`); or by a filter's failed Interest
/// answered as a table past its room (`refusal_code`).
#[test]
fn a_declaration_or_undeclaration_whose_link_fails_its_send_answers_the_failed_send() {
    let on_keys = || {
        declarations().into_iter().flat_map(|declaration| {
            let texts: &[&str] = if declaration.on_declared() {
                &[KEY]
            } else {
                &[FRESH, KEY]
            };
            texts.iter().map(move |text| (declaration, *text))
        })
    };
    for (declaration, text) in on_keys() {
        assert_eq!(
            declared_on(Linked::Up, declaration, false, text),
            [Z_OK; 2],
            "CONTROL: {declaration:?} on {text} with a link that takes both"
        );
    }
    let mut differ = Vec::<String>::new();
    for failure in FAILURES {
        for (declaration, text) in on_keys() {
            let [declared, _] = declared_on(Linked::Fails(failure), declaration, false, text);
            let [_, undeclared] =
                declared_on(Linked::FailsAfter(failure), declaration, false, text);
            for (what, code, want) in [
                ("declared", declared, ruled_unsent(declaration)),
                (
                    "undeclared",
                    undeclared,
                    ruled_undeclared(declaration, text),
                ),
            ] {
                if code != want {
                    differ.push(format!(
                        "{declaration:?} on {text} {what} after {failure:?}: {code} (want {want})"
                    ));
                }
            }
        }
    }
    assert!(
        differ.is_empty(),
        "{} answers differ from zenoh-pico's:\n{}",
        differ.len(),
        differ.join("\n")
    );
}

/// Under `send-without-link = accept` every declaration of the table on a client whose link was
/// lost, or failed an earlier undeclaration and has yet to be read as lost, is `Z_OK`, kept for the
/// link that comes up. Turned red by a declaration refused for want
/// of a transport whatever the session's policy states.
#[cfg(feature = "config-policy")]
#[test]
fn under_accept_a_declaration_after_the_link_is_lost_is_kept() {
    let stands: Vec<Linked> = core::iter::once(Linked::Lost)
        .chain(FAILURES.map(Linked::Refused))
        .collect();
    let differ: Vec<String> = stands
        .iter()
        .flat_map(|linked| declarations().into_iter().map(move |made| (*linked, made)))
        .filter_map(|(linked, declaration)| {
            let code = declared(linked, declaration, true);
            (code != Z_OK).then(|| format!("{declaration:?} {linked:?}: {code}"))
        })
        .collect();
    assert!(
        differ.is_empty(),
        "{} of {} declarations under accept were refused:\n{}",
        differ.len(),
        stands.len() * declarations().len(),
        differ.join("\n")
    );
}

/// Keeps the key each sample the listening session hears came under, in the list `context` names.
unsafe extern "C" fn hear_key(sample: *const z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: `context` is the list the test hands the closure, which outlives both sessions, and
    // `sample` is live for this call.
    let heard = &*context.cast::<std::sync::Mutex<Vec<String>>>();
    let key = crate::keyexpr::keyexpr_str(crate::pubsub::z_sample_keyexpr(sample));
    heard
        .lock()
        .expect("no test holds it and panics")
        .push(key.unwrap_or_default().to_owned());
}

/// A view of a text longer than a session stores (`MAX_KEYEXPR_BYTES`) is made, as zenoh-pico's
/// is, and is cut nowhere past it: each declaration, which keeps its key in a row, is refused for
/// want of room, and a put names the whole key to its peer, or is refused where no message of the
/// session carries it. Turned red by a row or a message that takes a part of the key, by a place of
/// a fixed size written past, or by a view held to the bound of a stored key.
#[test]
fn a_view_past_the_bound_is_kept_by_no_row_and_cut_by_no_message() {
    let bound = wz_session_core::caps::MAX_KEYEXPR_BYTES;
    // A message counts the bytes of its key in sixteen bits.
    let past_a_message = usize::from(u16::MAX) + 1;
    let heard = std::sync::Mutex::new(Vec::<String>::new());
    let world = World::new();
    // SAFETY: every pointer is to a live value of this frame or a session of the world's; each
    // owned value starts null and is let go of before the world ends, and `heard` and each key
    // outlive both sessions.
    unsafe {
        let listening = world.listening();
        let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
        let context = core::ptr::from_ref(&heard).cast_mut().cast();
        assert_eq!(
            z_closure_sample(&mut closure, Some(hear_key), None, context),
            Z_OK
        );
        let every = z_loaned_keyexpr_t::borrowed("**".as_ptr(), 2);
        let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(listening.place()),
                &mut subscriber,
                &every,
                z_closure_sample_move(&mut closure),
                core::ptr::null(),
            ),
            Z_OK
        );
        let client = world.dialling();
        let zs = z_session_loan(client.place());
        world.turns_to_rest();

        for (len, sent) in [
            (bound + 1, Z_OK),
            (past_a_message, Z_ERR_TRANSPORT_TX_FAILED),
        ] {
            let text = "k".repeat(len);
            let mut view: crate::abi::z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                crate::keyexpr::z_view_keyexpr_from_substr(&mut view, text.as_ptr().cast(), len),
                Z_OK
            );
            let on = crate::keyexpr::z_view_keyexpr_loan(&view);
            for declaration in declarations() {
                if !declaration.on_declared() {
                    assert_eq!(
                        declare(declaration, zs, on, &|| ())[0],
                        crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
                        "{declaration:?} on a key of {len} bytes"
                    );
                }
            }
            let mut bytes = payload();
            let put = z_put(zs, on, z_bytes_move(&mut bytes), core::ptr::null());
            world.turns_to_rest();
            assert_eq!(put, sent, "a put on a key of {len} bytes");
            let keys = core::mem::take(&mut *heard.lock().expect("no callback panicked"));
            assert_eq!(
                keys.len(),
                usize::from(sent == Z_OK),
                "a key of {len} bytes"
            );
            assert!(
                keys.iter().all(|key| *key == text),
                "a key of {len} bytes, cut"
            );
        }

        z_subscriber_drop(z_subscriber_move(&mut subscriber));
        world.end([client, listening]);
    }
}

/// Keeps the length of the key of each query the listening session hears, in the list `context`
/// names.
unsafe extern "C" fn hear_query(
    query: *const crate::query::z_loaned_query_t,
    context: *mut c_void,
) {
    // SAFETY: `context` is the list the test hands the closure, which outlives both sessions, and
    // `query` is live for this call.
    let heard = &*context.cast::<std::sync::Mutex<Vec<usize>>>();
    let key = crate::keyexpr::keyexpr_str(crate::query::z_query_keyexpr(query));
    heard
        .lock()
        .expect("no test holds it and panics")
        .push(key.map_or(0, str::len));
}

/// A get on a key longer than a session stores (`MAX_KEYEXPR_BYTES`) answers the code a
/// declaration on it answers, its closure dropped once in the call and no peer asked: the row that
/// would judge its replies cannot keep the key, and zenoh-pico refuses a get it cannot hold
/// pending with that code (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_z_pending_query_t *pq = _z_unsafe_register_pending_query(zn);`). The CONTROL is the get on a
/// key at the bound, which a peer's queryable hears. Turned red by a refusal of the row answered
/// as a get that reached nobody.
#[test]
fn a_get_on_a_key_past_the_bound_is_refused_and_asks_no_peer() {
    use crate::query::{
        z_closure_query, z_closure_query_move, z_declare_queryable, z_owned_closure_query_t,
        z_owned_queryable_t, z_queryable_drop, z_queryable_move,
    };
    let bound = wz_session_core::caps::MAX_KEYEXPR_BYTES;
    let heard = std::sync::Mutex::new(Vec::<usize>::new());
    let world = World::new();
    // SAFETY: every pointer is to a live value of this frame or a session of the world's; each
    // owned value starts null and is let go of before the world ends, and `heard` and each key
    // outlive both sessions.
    unsafe {
        let listening = world.listening();
        let mut closure: z_owned_closure_query_t = core::mem::zeroed();
        let context = core::ptr::from_ref(&heard).cast_mut().cast();
        assert_eq!(
            z_closure_query(&mut closure, Some(hear_query), None, context),
            Z_OK
        );
        let every = z_loaned_keyexpr_t::borrowed("**".as_ptr(), 2);
        let mut queryable: z_owned_queryable_t = core::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(listening.place()),
                &mut queryable,
                &every,
                z_closure_query_move(&mut closure),
                core::ptr::null(),
            ),
            Z_OK
        );
        let client = world.dialling();
        let zs = z_session_loan(client.place());
        world.turns_to_rest();

        for (len, answer, asked) in [
            (bound, Z_OK, &[bound][..]),
            (bound + 1, crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY, &[]),
        ] {
            let text = "k".repeat(len);
            let mut view: crate::abi::z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                crate::keyexpr::z_view_keyexpr_from_substr(&mut view, text.as_ptr().cast(), len),
                Z_OK
            );
            let dropped = AtomicUsize::new(0);
            let mut closure = reply_closure(&dropped);
            let mut options: z_get_options_t = core::mem::zeroed();
            z_get_options_default(&mut options);
            let got = z_get(
                zs,
                crate::keyexpr::z_view_keyexpr_loan(&view),
                c"".as_ptr(),
                z_closure_reply_move(&mut closure),
                &mut options,
            );
            let ended_in_the_call = dropped.load(Ordering::SeqCst);
            world.turns_to_rest();
            assert_eq!(
                (got, &heard.lock().expect("no callback panicked")[..]),
                (answer, asked),
                "a key of {len} bytes: what the get answers and the keys its peer was asked"
            );
            heard.lock().expect("no callback panicked").clear();
            assert_eq!(dropped.load(Ordering::SeqCst), 1, "a key of {len} bytes");
            if answer != Z_OK {
                assert_eq!(
                    ended_in_the_call, 1,
                    "a refused get drops its closure in the call"
                );
            }
        }

        z_queryable_drop(z_queryable_move(&mut queryable));
        world.end([client, listening]);
    }
}

/// A querier's get on a session the application drives, made before its link first comes up,
/// asks nobody: `Z_OK`, its closure dropped once before the call returns, and counted among the
/// writes not sent, as a session's get is. The CONTROL is the querier's declaration, `Z_OK`.
/// Turned red by a querier's get that does not read `write_unlinked`, or a filter of a querier
/// declared before any link that holds its get back uncounted.
#[test]
fn a_querier_get_before_the_link_first_comes_up_asks_nobody() {
    let world = World::new();
    let dropped = AtomicUsize::new(0);
    // SAFETY: every pointer is to a live value of this frame or a session of the world's; each
    // owned value starts null and is let go of before the world ends, and `dropped` outlives both
    // sessions.
    unsafe {
        let listening = world.listening();
        let driven = world.driven();
        let zs = z_session_loan(driven.place());
        assert_eq!(
            faces_up(&driven),
            0,
            "the open returned before the link was up"
        );
        let writers = Writers::declare(zs, Write::QuerierGet);
        let code = make(Write::QuerierGet, zs, &writers, &dropped);
        assert_eq!(code, Z_OK);
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "dropped as the call returned"
        );
        let handle = session_handle(zs).expect("the driven session's handle");
        assert_eq!(engine_held(handle).take_writes_not_sent(), 1);
        writers.let_go();
        world.end([driven, listening]);
    }
}

/// What the program of a get told its end heard: the ends it was told, the last of them, and the
/// drops of its closure.
#[cfg(all(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "config-policy"
))]
type Ends = [AtomicUsize; 3];

/// A told get's end: counted, and kept as the last.
#[cfg(all(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "config-policy"
))]
unsafe extern "C" fn hear_end(end: crate::get_end::zext_get_end_t, context: *mut c_void) {
    let heard = &*context.cast::<Ends>();
    heard[0].fetch_add(1, Ordering::SeqCst);
    heard[1].store(usize::from(end), Ordering::SeqCst);
}

/// A told get's closure's drop: counted.
#[cfg(all(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "config-policy"
))]
unsafe extern "C" fn hear_drop(context: *mut c_void) {
    (*context.cast::<Ends>())[2].fetch_add(1, Ordering::SeqCst);
}

/// `zext_get` and `zext_liveliness_get` on a session the application drives whose one link is gone
/// ask nobody: `Z_OK`, the end told `ZEXT_GET_ANSWERED` once and the closure dropped once, both
/// before the call returns, for each target and with no destination, the node that was linked and one
/// that never was. The CONTROL is a destination of no bytes, refused and told `ZEXT_GET_REFUSED`.
/// Turned red by a get the call takes told that it was refused (`Session::issue_order`).
#[cfg(all(
    feature = "get-options",
    feature = "get-to-peer",
    feature = "config-policy"
))]
#[test]
fn a_told_get_after_the_link_is_lost_is_told_what_the_call_answers() {
    use crate::get_end::{zext_get, zext_get_options_t, ZEXT_GET_ANSWERED, ZEXT_GET_REFUSED};
    use crate::zid::{z_id_t, z_info_zid};

    let world = World::new();
    // SAFETY: every pointer is to a live value of this frame or a session of the world's; each
    // closure is moved into its call, which drops it before it returns.
    unsafe {
        let listening = world.listening();
        world.configure_next_open(|config| {
            let stated = crate::config_policy::zext_config_set_policy(
                config,
                c"targeted-query".as_ptr(),
                c"on".as_ptr(),
            );
            assert_eq!(stated, Z_OK, "a test build's domain holds on");
        });
        let driven = world.driven();
        world.turns_until("the link", || faces_up(&driven) == 1);
        let linked = z_info_zid(z_session_loan(listening.place()));
        world.refuse_dials();
        world.fault(&driven, Fault::Closed);
        world.turns_until("the loss", || faces_up(&driven) == 0);

        let zs = z_session_loan(driven.place());
        let told = |ask: &dyn Fn(*mut crate::get::z_moved_closure_reply_t) -> ZResult| {
            let heard = Ends::default();
            let mut closure: z_owned_closure_reply_t = core::mem::zeroed();
            assert_eq!(
                z_closure_reply(
                    &mut closure,
                    Some(no_reply),
                    Some(hear_drop),
                    core::ptr::from_ref(&heard).cast_mut().cast(),
                ),
                Z_OK
            );
            let code = ask(z_closure_reply_move(&mut closure));
            let [ends, last, drops] = heard.map(AtomicUsize::into_inner);
            (code, ends, last, drops)
        };
        let answered = (Z_OK, 1, usize::from(ZEXT_GET_ANSWERED), 1);
        let nodes = [
            None,
            Some(linked),
            Some(z_id_t { id: [0x5a; 16] }),
            Some(z_id_t { id: [0; 16] }),
        ];
        for node in &nodes {
            let refused = node.as_ref().is_some_and(|node| node.id == [0; 16]);
            let destination = node.as_ref().map_or(core::ptr::null(), core::ptr::from_ref);
            let as_answered = |what: &str, heard: (ZResult, usize, usize, usize)| {
                if refused {
                    assert_ne!(heard.0, Z_OK, "CONTROL: {what} to a node of no bytes");
                    let end = usize::from(ZEXT_GET_REFUSED);
                    assert_eq!((heard.1, heard.2, heard.3), (1, end, 1), "CONTROL: {what}");
                } else {
                    let node = node.as_ref().map(|node| node.id);
                    assert_eq!(heard, answered, "{what} to {node:?}");
                }
            };
            for target in 0..3 {
                let heard = told(&|closure| {
                    let mut options: z_get_options_t = core::mem::zeroed();
                    z_get_options_default(&mut options);
                    options.target = target;
                    let ext = zext_get_options_t {
                        ended: Some(hear_end),
                        destination,
                        ..zext_get_options_t::default()
                    };
                    zext_get(zs, &key(), c"".as_ptr(), closure, &mut options, &ext)
                });
                as_answered(&format!("a get of target {target}"), heard);
            }
            #[cfg(feature = "liveliness-get")]
            {
                use crate::get_end::{zext_liveliness_get, zext_liveliness_get_options_t};
                let heard = told(&|closure| {
                    let ext = zext_liveliness_get_options_t {
                        ended: Some(hear_end),
                        destination,
                        ..zext_liveliness_get_options_t::default()
                    };
                    zext_liveliness_get(zs, &key(), closure, core::ptr::null_mut(), &ext)
                });
                as_answered("a liveliness get", heard);
            }
        }
        world.end([driven, listening]);
    }
}

/// The error replies a get's closure was called with, and how often it was dropped.
#[cfg(feature = "config-policy")]
type Told = [AtomicUsize; 2];

/// A get's callback: each error reply counted.
#[cfg(feature = "config-policy")]
unsafe extern "C" fn hear_error(reply: *mut z_loaned_reply_t, context: *mut c_void) {
    if !crate::get::z_reply_is_ok(reply) {
        (*context.cast::<Told>())[0].fetch_add(1, Ordering::SeqCst);
    }
}

/// A told get's closure's drop: each counted.
#[cfg(feature = "config-policy")]
unsafe extern "C" fn count_end(context: *mut c_void) {
    (*context.cast::<Told>())[1].fetch_add(1, Ordering::SeqCst);
}

/// A get made before the program's steps opened the links is told so, a querier's as the session's,
/// by one error reply before its closure is dropped in the call: whether the open began the dial or
/// left it to the first step (`link-activation`), and whether `send-without-link` refuses a write
/// with no link or accepts it, as a session that accepts judges its filters with no peer. Turned
/// red by a querier's get its filter ends with nothing said while a node is ahead
/// (`Session::write_filter_holds_back`), and by an open that leaves no word of the dial it began
/// (`Session::opening_over`).
#[cfg(feature = "config-policy")]
#[test]
fn a_querier_get_before_the_steps_opened_the_links_is_told_as_a_get_is() {
    let told = |write: Write, opened: &'static core::ffi::CStr, value: &'static core::ffi::CStr| {
        let world = World::new();
        let heard = Told::default();
        // SAFETY: every pointer is to a live value of this frame or a session of the world's; each
        // owned value starts null and is let go of before the world ends, and `heard` outlives
        // both sessions.
        unsafe {
            let listening = world.listening();
            world.configure_next_open(move |config| {
                for (policy, value) in [(c"link-activation", opened), (c"send-without-link", value)]
                {
                    let stated = crate::config_policy::zext_config_set_policy(
                        config,
                        policy.as_ptr(),
                        value.as_ptr(),
                    );
                    assert_eq!(stated, Z_OK, "{policy:?}: a test build holds each value");
                }
            });
            let driven = world.driven();
            let zs = z_session_loan(driven.place());
            assert_eq!(faces_up(&driven), 0, "the open returned before the link");
            let writers = Writers::declare(zs, Write::QuerierGet);
            let mut closure: z_owned_closure_reply_t = core::mem::zeroed();
            assert_eq!(
                z_closure_reply(
                    &mut closure,
                    Some(hear_error),
                    Some(count_end),
                    core::ptr::from_ref(&heard).cast_mut().cast(),
                ),
                Z_OK
            );
            let closure = z_closure_reply_move(&mut closure);
            let code = if write == Write::QuerierGet {
                z_querier_get(
                    z_querier_loan(&writers.querier),
                    c"".as_ptr(),
                    closure,
                    core::ptr::null_mut(),
                )
            } else {
                z_get(zs, &key(), c"".as_ptr(), closure, core::ptr::null_mut())
            };
            let at_return = [0, 1].map(|at: usize| heard[at].load(Ordering::SeqCst));
            writers.let_go();
            world.end([driven, listening]);
            (code, at_return)
        }
    };
    for opened in [c"at-open", c"at-first-run"] {
        for value in [c"refuse", c"accept"] {
            for write in [Write::Get, Write::QuerierGet] {
                assert_eq!(
                    told(write, opened, value),
                    (Z_OK, [1, 1]),
                    "{write:?} {opened:?} {value:?}"
                );
            }
        }
    }
}

/// A session whose document has a datagram link's fragments paced (`datagram-fragment-pacing`) is
/// refused as one the library cannot serve, whether or not it states the two numbers they would be
/// paced by: the library sends only from the slots its links lend, so a sender that found a paced
/// ring full would have no batch kept to send at the due (`wz_capi_coop::PacingRefused::LendOnly`).
/// The CONTROL is the same document with the policy off, which reads neither number. Turned red by an
/// open that takes the policy and paces nothing under it.
#[cfg(all(
    feature = "config-policy",
    feature = "config-document",
    feature = "config-limits"
))]
#[test]
fn a_document_that_paces_fragments_is_refused_at_the_open() {
    use crate::result::ZEXT_ERR_UNSUPPORTED;
    let answered = |pacing: &str, burst: u32, gap_us: u32| {
        let world = World::new();
        let listening = world.listening();
        let text = std::ffi::CString::new(std::format!(
            "{{ zext: {{ version: 1, policies: {{ \"datagram-fragment-pacing\": \"{pacing}\" }}, \
             limits: {{ DATAGRAM_FRAGMENT_BURST: {burst}, DATAGRAM_FRAGMENT_GAP_US: {gap_us} }} }} }}"
        ))
        .expect("no NUL in the document");
        world.configure_next_open(move |config| {
            // SAFETY: the config the open is about to consume, loaned, and a C string.
            let taken =
                unsafe { crate::config_policy::zext_config_apply_document(config, text.as_ptr()) };
            assert_eq!(taken, Z_OK, "{text:?} is read");
        });
        let opened = world.try_dialling_by(|session, config, options| {
            // SAFETY: the open's own arguments, handed on whole.
            unsafe { crate::z_open(session, config, options) }
        });
        match opened {
            Ok(dialling) => {
                world.end([dialling, listening]);
                Z_OK
            }
            Err(code) => {
                world.end([listening]);
                code
            }
        }
    };
    for (burst, gap_us) in [(4, 1_000), (0, 1_000), (4, 0)] {
        assert_eq!(
            answered("on", burst, gap_us),
            ZEXT_ERR_UNSUPPORTED,
            "{burst} at once, {gap_us} us apart"
        );
        assert_eq!(answered("off", burst, gap_us), Z_OK, "CONTROL");
    }
}

/// The waits of a write to a peer that reads nothing, against the build's and the document's: a
/// module of its own, which one leg runs in a build that states both limits.
#[cfg(all(
    not(wz_additional_apart),
    feature = "segment-sender",
    feature = "transfer-sender",
    feature = "replay-cache",
    feature = "link-facts",
    feature = "config-policy",
    feature = "config-limits"
))]
mod stated_waits {
    use super::*;

    /// A write to a peer that reads nothing, by how it waits for room.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Waits {
        /// A put that may not be dropped.
        Blocking,
        /// A put that may be dropped.
        Dropping,
        /// A get, whose request may not be dropped.
        Get,
    }

    /// The most a write takes past its wait beside an eighth of it, and more than a write that waits
    /// for nothing takes: the looks a write makes, a millisecond of the world each.
    const LOOKS_MS: u64 = 20;

    /// How long, in milliseconds of the world's time, each write as `waits` says took of the listening
    /// session to a peer that reads nothing, up to the first the full link gave no room, which is the
    /// last; `stated` holds the documents that session's config applies, in their order.
    fn times_to_a_stopped_peer(waits: Waits, stated: &[&str]) -> Vec<u64> {
        /// More writes than a link of the build holds unsent.
        const FILL_AT_MOST: usize = 256;
        /// How far the world's time moves at each look.
        const STEP_MS: u64 = 1;
        let world = World::moving(STEP_MS);
        #[cfg(feature = "config-document")]
        for text in stated {
            let text = std::ffi::CString::new(*text).expect("no NUL in the document");
            world.configure_next_open(move |config| {
                // SAFETY: the config the open is about to consume, loaned, and a C string.
                let taken = unsafe {
                    crate::config_policy::zext_config_apply_document(config, text.as_ptr())
                };
                assert_eq!(taken, Z_OK, "{text:?} is read");
            });
        }
        #[cfg(not(feature = "config-document"))]
        assert!(
            stated.is_empty(),
            "a build without config-document reads none"
        );
        let sending = world.listening();
        let stopped = world.dialling();
        world.turns_to_rest();
        world.stop_reading(&stopped, 0);
        let dropped = AtomicUsize::new(0);
        // SAFETY: the options, the closure and each payload are live values of this frame, `dropped`
        // outlives the session, and the session is the world's.
        let write = || unsafe {
            let zs = z_session_loan(sending.place());
            let from_ms = world.now_ms();
            if waits == Waits::Get {
                let mut closure = reply_closure(&dropped);
                let mut options: z_get_options_t = core::mem::zeroed();
                z_get_options_default(&mut options);
                z_get(
                    zs,
                    &key(),
                    c"".as_ptr(),
                    z_closure_reply_move(&mut closure),
                    &mut options,
                );
            } else {
                let mut options: crate::pubsub::z_put_options_t = core::mem::zeroed();
                crate::pubsub::z_put_options_default(&mut options);
                options.congestion_control = if waits == Waits::Blocking {
                    crate::qos::Z_CONGESTION_CONTROL_BLOCK
                } else {
                    crate::qos::Z_CONGESTION_CONTROL_DROP
                };
                let mut bytes = payload();
                z_put(zs, &key(), z_bytes_move(&mut bytes), &options);
            }
            world.now_ms() - from_ms
        };
        let mut times = Vec::new();
        while times.last().is_none_or(|took_ms| *took_ms < LOOKS_MS / 4) {
            assert!(
                times.len() < FILL_AT_MOST,
                "{waits:?}: no write found the link full: {times:?}"
            );
            times.push(write());
        }
        world.read_again();
        world.end([stopped, sending]);
        times
    }

    /// Hold that the last of `times` is a wait of `wait_ms`, and no more than an eighth of it and
    /// [`LOOKS_MS`] over. The CONTROLS are the writes the link took before it was full, each answered
    /// at once.
    fn ends_at(waits: Waits, times: &[u64], wait_ms: u64) {
        let (took_ms, taken) = times.split_last().expect("a write was made");
        assert!(
            !taken.is_empty(),
            "CONTROL: {waits:?}: the link took no write"
        );
        assert!(
            (wait_ms..=wait_ms + wait_ms / 8 + LOOKS_MS).contains(took_ms),
            "{waits:?} waits {wait_ms} ms: ended after {took_ms} ms, those before it in {taken:?}"
        );
    }

    /// The wait of a write as `waits` says, in milliseconds, of a pair of waits in microseconds: of one
    /// that may be dropped, then of one that may not.
    fn wait_ms(waits: Waits, (drop_us, close_us): (u64, u64)) -> u64 {
        match waits {
            Waits::Dropping => drop_us / 1_000,
            Waits::Blocking | Waits::Get => close_us / 1_000,
        }
    }

    /// Every write that waits.
    const WAITS: [Waits; 3] = [Waits::Blocking, Waits::Dropping, Waits::Get];

    /// A write of a session whose config states no wait ends, to a peer that reads nothing, at the
    /// build's: `WAIT_BEFORE_DROP_US` where it may be dropped, `WAIT_BEFORE_CLOSE_US` where it may not,
    /// a get among those. A leg runs it in a build that states both limits. Turned red by a wait that is
    /// a constant of the source beside the limit.
    #[test]
    fn a_write_to_a_stopped_peer_ends_at_the_builds_wait_where_nothing_is_stated() {
        use wz_session_core::caps;
        let build = (
            caps::WAIT_BEFORE_DROP_US as u64,
            caps::WAIT_BEFORE_CLOSE_US as u64,
        );
        for waits in WAITS {
            let times = times_to_a_stopped_peer(waits, &[]);
            ends_at(waits, &times, wait_ms(waits, build));
        }
    }

    /// A write ends, to a peer that reads nothing, at the wait the config's document states of its kind,
    /// whatever the build's is: at two pairs of waits, so the bound is the document's, a document after
    /// it that states none moving none. Turned red by an open that reads no wait of the document, which
    /// waits the build's, or one that reads it in another unit.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_put_on_a_stopped_peer_ends_at_the_documents_wait() {
        for stated in [(50_000, 700_000), (300_000, 200_000)] {
            let text = std::format!(
                "{{ transport: {{ link: {{ tx: {{ queue: {{ congestion_control: {{ \
                 drop: {{ wait_before_drop: {} }}, block: {{ wait_before_close: {} }} }} }} }} }} }} }}",
                stated.0,
                stated.1
            );
            for waits in WAITS {
                let times = times_to_a_stopped_peer(waits, &[&text, "{ zext: { version: 1 } }"]);
                ends_at(waits, &times, wait_ms(waits, stated));
            }
        }
    }

    /// A write ends, to a peer that reads nothing, at the session's limits: those its document states
    /// by their names, those of the profile it names in a build that declares `brisk-harbour` and
    /// `wide-estuary` (`tests/profiles/build_profiles.toml` of the session core, which a leg builds
    /// with, its own two limits others than theirs), and under
    /// both, whichever states one, the document's own wait. Turned red by a wait that reads the build's
    /// limit past its session's, or a limit that stands over the document's wait.
    #[cfg(feature = "config-document")]
    #[test]
    fn a_write_to_a_stopped_peer_ends_at_its_sessions_limits() {
        const PROFILES: [&str; 2] = ["brisk-harbour", "wide-estuary"];
        let by_name = "limits: { WAIT_BEFORE_DROP_US: 60000, WAIT_BEFORE_CLOSE_US: 400000 }";
        let mut layers = std::vec![(std::string::String::from(by_name), (60_000, 400_000))];
        for profile in PROFILES {
            if wz_session_core::policy_document::Profile::find(profile).is_some() {
                layers.push((std::format!("profile: \"{profile}\""), (10_000, 500_000)));
            }
        }
        let declared = option_env!("WZ_SESSION_PROFILES_FILE")
            .is_some_and(|file| file.ends_with("tests/profiles/build_profiles.toml"));
        assert_eq!(
            layers.len(),
            if declared { 1 + PROFILES.len() } else { 1 },
            "a build of the file holds each profile"
        );
        let own = (90_000, 700_000);
        let transport = std::format!(
            "transport: {{ link: {{ tx: {{ queue: {{ congestion_control: {{ \
             drop: {{ wait_before_drop: {} }}, block: {{ wait_before_close: {} }} }} }} }} }} }}",
            own.0,
            own.1
        );
        for (layer, stated) in layers {
            let alone = std::format!("{{ zext: {{ version: 1, {layer} }} }}");
            let under = std::format!("{{ {transport}, zext: {{ version: 1, {layer} }} }}");
            for waits in WAITS {
                for (text, ends) in [(&alone, stated), (&under, own)] {
                    let times = times_to_a_stopped_peer(waits, &[text]);
                    ends_at(waits, &times, wait_ms(waits, ends));
                }
            }
        }
    }
}
