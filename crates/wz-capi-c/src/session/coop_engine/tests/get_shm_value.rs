// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A get whose value is a chunk of shared memory, asked through the engine's get of one: the
//! session's own queryable is handed the chunk's bytes as the query's value, and its reply reaches
//! the get, which ends. The session is alone in the simulated world (`crate::sim_world`).

use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::pair::{alone, lent_as, on_key, undeclare_queryable};
use crate::abi::{
    z_loaned_query_t, z_loaned_reply_t, z_moved_bytes_t, z_moved_closure_query_t,
    z_moved_closure_reply_t, z_moved_fifo_handler_reply_t, z_moved_queryable_t, z_moved_reply_t,
    z_moved_slice_t, z_owned_bytes_t, z_owned_closure_query_t, z_owned_closure_reply_t,
    z_owned_fifo_handler_reply_t, z_owned_queryable_t, z_owned_reply_t, z_owned_slice_t,
    z_view_keyexpr_t,
};
use crate::bytes::{z_bytes_copy_from_str, z_bytes_to_slice};
use crate::get::{
    z_closure_reply, z_get, z_get_options_default, z_get_options_t, z_query_consolidation_none,
    z_reply_drop, z_reply_err_mut, z_reply_err_payload_mut, z_reply_loan_mut, z_reply_ok_mut,
};
use crate::handlers::{
    z_fifo_channel_reply_new, z_fifo_handler_reply_drop, z_fifo_handler_reply_loan,
    z_fifo_handler_reply_try_recv,
};
use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use crate::query::{
    z_closure_query, z_declare_queryable, z_query_payload, z_query_reply, z_query_reply_err,
    z_undeclare_queryable,
};
use crate::result::Z_OK;
use crate::session::z_session_loan;
use crate::shm::*;
use crate::slice::{z_slice_data, z_slice_drop, z_slice_len, z_slice_loan};

const KEYEXPR: &str = "wz/registry-get/shm-value";
const CHUNK: &[u8] = b"chunk";

/// How many queries the queryable was handed, and how many of them carried the chunk's bytes.
static QUERIES: AtomicUsize = AtomicUsize::new(0);
static WHOLE: AtomicUsize = AtomicUsize::new(0);
static REPLIES: AtomicUsize = AtomicUsize::new(0);
static OVER: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn on_query(query: *mut z_loaned_query_t, _ctx: *mut c_void) {
    let payload = z_query_payload(query);
    if !payload.is_null() {
        let mut slice: z_owned_slice_t = std::mem::zeroed();
        if z_bytes_to_slice(payload, &mut slice) == Z_OK {
            let loaned = z_slice_loan(&slice);
            let value = std::slice::from_raw_parts(z_slice_data(loaned), z_slice_len(loaned));
            WHOLE.fetch_add(usize::from(value == CHUNK), Ordering::SeqCst);
            z_slice_drop((&mut slice as *mut z_owned_slice_t).cast::<z_moved_slice_t>());
        }
    }
    QUERIES.fetch_add(1, Ordering::SeqCst);
    let key = CString::new(KEYEXPR).unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    if z_view_keyexpr_from_str(&mut view, key.as_ptr()) != Z_OK {
        return;
    }
    let body = CString::new("answer").unwrap();
    let mut answer: z_owned_bytes_t = std::mem::zeroed();
    if z_bytes_copy_from_str(&mut answer, body.as_ptr()) != Z_OK {
        return;
    }
    let _ = z_query_reply(
        query,
        z_view_keyexpr_loan(&view),
        (&mut answer as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
        std::ptr::null_mut(),
    );
}

unsafe extern "C" fn on_reply(_reply: *mut z_loaned_reply_t, _ctx: *mut c_void) {
    REPLIES.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn on_over(_ctx: *mut c_void) {
    OVER.fetch_add(1, Ordering::SeqCst);
}

/// The session's own queryable is handed the chunk's bytes as the get's value, and its one reply
/// reaches the get, which then ends. Turned red by a shared-memory get that drops its value
/// (`get::issue_shm_get` asking without the chunk), or one whose replies or end never reach its
/// closure.
#[test]
fn a_get_whose_value_is_shared_memory_hands_its_bytes_to_the_sessions_own_queryable() {
    let (world, session) = alone();
    // SAFETY: every owned value is a live local, dropped or moved once.
    unsafe {
        let key = CString::new(KEYEXPR).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let mut qclosure: z_owned_closure_query_t = std::mem::zeroed();
        z_closure_query(&mut qclosure, Some(on_query), None, std::ptr::null_mut());
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&*session),
                &mut queryable,
                z_view_keyexpr_loan(&view),
                (&mut qclosure as *mut z_owned_closure_query_t).cast::<z_moved_closure_query_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );

        let mut provider: z_owned_shm_provider_t = std::mem::zeroed();
        assert_eq!(z_shm_provider_default_new(&mut provider, 4096), Z_OK);
        let mut alloc: z_buf_layout_alloc_result_t = std::mem::zeroed();
        z_shm_provider_alloc(&mut alloc, z_shm_provider_loan(&provider), CHUNK.len());
        assert_eq!(alloc.status, ZC_BUF_LAYOUT_ALLOC_STATUS_OK);
        std::ptr::copy_nonoverlapping(
            CHUNK.as_ptr(),
            z_shm_mut_data_mut(z_shm_mut_loan_mut(&mut alloc.buf)),
            CHUNK.len(),
        );
        let mut value: z_owned_bytes_t = std::mem::zeroed();
        assert_eq!(
            z_bytes_from_shm_mut(
                &mut value,
                (&mut alloc.buf as *mut z_owned_shm_mut_t).cast::<z_moved_shm_mut_t>(),
            ),
            Z_OK
        );
        let mut options: z_get_options_t = std::mem::zeroed();
        z_get_options_default(&mut options);
        options.payload = (&mut value as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>();

        let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
        z_closure_reply(
            &mut closure,
            Some(on_reply),
            Some(on_over),
            std::ptr::null_mut(),
        );
        assert_eq!(
            z_get(
                z_session_loan(&*session),
                z_view_keyexpr_loan(&view),
                std::ptr::null(),
                (&mut closure as *mut z_owned_closure_reply_t).cast::<z_moved_closure_reply_t>(),
                &mut options,
            ),
            Z_OK
        );
        world.turns_until("the get ends", || OVER.load(Ordering::SeqCst) > 0);
        assert_eq!(OVER.load(Ordering::SeqCst), 1, "the get ends once");
        assert_eq!(
            REPLIES.load(Ordering::SeqCst),
            1,
            "the queryable's reply reached the get"
        );
        assert_eq!(
            (QUERIES.load(Ordering::SeqCst), WHOLE.load(Ordering::SeqCst)),
            (1, 1),
            "the queryable was handed the chunk's bytes"
        );

        assert_eq!(
            z_undeclare_queryable(
                (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
            ),
            Z_OK
        );
        z_shm_provider_drop(
            (&mut provider as *mut z_owned_shm_provider_t).cast::<z_moved_shm_provider_t>(),
        );
    }
    world.end([session]);
}

const ANSWERED: &str = "wz/registry-get/shm-answer";

/// What a queryable that answers with chunks is given: the provider they are of.
struct Answers(*const z_loaned_shm_provider_t);

/// A payload that is a chunk of `provider`'s holding [`CHUNK`].
///
/// # Safety
/// `provider` is a live provider's loan.
unsafe fn chunk_payload(provider: *const z_loaned_shm_provider_t) -> z_owned_bytes_t {
    let mut alloc: z_buf_layout_alloc_result_t = std::mem::zeroed();
    z_shm_provider_alloc(&mut alloc, provider, CHUNK.len());
    assert_eq!(alloc.status, ZC_BUF_LAYOUT_ALLOC_STATUS_OK);
    std::ptr::copy_nonoverlapping(
        CHUNK.as_ptr(),
        z_shm_mut_data_mut(z_shm_mut_loan_mut(&mut alloc.buf)),
        CHUNK.len(),
    );
    let mut payload: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(
        z_bytes_from_shm_mut(
            &mut payload,
            (&mut alloc.buf as *mut z_owned_shm_mut_t).cast::<z_moved_shm_mut_t>(),
        ),
        Z_OK
    );
    payload
}

/// Answers a query with a value and then an error, each a chunk the queryable keeps no hold of.
unsafe extern "C" fn answers_with_chunks(query: *mut z_loaned_query_t, answers: *mut c_void) {
    let provider = (*answers.cast::<Answers>()).0;
    let mut value = chunk_payload(provider);
    let answered = on_key(ANSWERED, |ke| {
        z_query_reply(
            query,
            ke,
            (&mut value as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
            std::ptr::null_mut(),
        )
    });
    assert_eq!(answered, Z_OK);
    let mut error = chunk_payload(provider);
    let answered = z_query_reply_err(
        query,
        (&mut error as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
        std::ptr::null_mut(),
    );
    assert_eq!(answered, Z_OK);
}

/// Whether `reply` is a value, and how its payload is lent ([`lent_as`]).
///
/// # Safety
/// `reply` is a live reply's mutable loan.
unsafe fn answer_lent(reply: *mut z_loaned_reply_t) -> (bool, (bool, bool)) {
    let sample = z_reply_ok_mut(reply);
    if sample.is_null() {
        let error = z_reply_err_mut(reply);
        (false, lent_as(z_reply_err_payload_mut(error)))
    } else {
        (true, lent_as(crate::sample::z_sample_payload_mut(sample)))
    }
}

/// The answers a get was handed, each as [`answer_lent`] says.
type Seen = std::sync::Mutex<Vec<(bool, (bool, bool))>>;

unsafe extern "C" fn sees(reply: *mut z_loaned_reply_t, seen: *mut c_void) {
    (*seen.cast::<Seen>())
        .lock()
        .unwrap()
        .push(answer_lent(reply));
}

/// The chunk a queryable answers its own session's get with, as a value or as an error, is held by
/// the reply alone: it may be written in the get's callback, and by who receives the reply from a
/// channel. Turned red by a reply that lends the chunk and keeps a hold of it (`query::reply_buffer`),
/// an error sent as its bytes, or a channel that copies the reply it was handed.
#[test]
fn a_chunk_answered_to_the_sessions_own_get_is_the_replys_alone() {
    let (world, session) = alone();
    // SAFETY: every owned value is a live local, dropped or moved once; the contexts outlive the
    // entities they are given to.
    unsafe {
        let mut provider: z_owned_shm_provider_t = std::mem::zeroed();
        assert_eq!(z_shm_provider_default_new(&mut provider, 1 << 16), Z_OK);
        let mut answers = Answers(z_shm_provider_loan(&provider));
        let mut qclosure: z_owned_closure_query_t = std::mem::zeroed();
        z_closure_query(
            &mut qclosure,
            Some(answers_with_chunks),
            None,
            (&mut answers as *mut Answers).cast(),
        );
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        let declared = on_key(ANSWERED, |ke| {
            z_declare_queryable(
                z_session_loan(&*session),
                &mut queryable,
                ke,
                (&mut qclosure as *mut z_owned_closure_query_t).cast::<z_moved_closure_query_t>(),
                std::ptr::null_mut(),
            )
        });
        assert_eq!(declared, Z_OK);

        // Each answer is handed on as it comes, so the two are told apart by their order.
        let ask = |mut closure: z_owned_closure_reply_t| {
            let mut options: z_get_options_t = std::mem::zeroed();
            z_get_options_default(&mut options);
            options.consolidation = z_query_consolidation_none();
            let asked = on_key(ANSWERED, |ke| {
                z_get(
                    z_session_loan(&*session),
                    ke,
                    std::ptr::null(),
                    (&mut closure as *mut z_owned_closure_reply_t)
                        .cast::<z_moved_closure_reply_t>(),
                    &mut options,
                )
            });
            assert_eq!(asked, Z_OK);
            world.turns_to_rest();
        };
        let alone_with_it = [(true, (true, true)), (false, (true, true))];

        let seen: &'static Seen = Box::leak(Box::default());
        let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
        z_closure_reply(
            &mut closure,
            Some(sees),
            None,
            (seen as *const Seen).cast_mut().cast(),
        );
        ask(closure);
        assert_eq!(*seen.lock().unwrap(), alone_with_it, "in the callback");

        let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
        let mut handler: z_owned_fifo_handler_reply_t = std::mem::zeroed();
        z_fifo_channel_reply_new(&mut closure, &mut handler, 4);
        ask(closure);
        let received = [(); 2].map(|()| {
            let mut reply: z_owned_reply_t = std::mem::zeroed();
            assert_eq!(
                z_fifo_handler_reply_try_recv(z_fifo_handler_reply_loan(&handler), &mut reply),
                Z_OK
            );
            let lent = answer_lent(z_reply_loan_mut(&mut reply));
            z_reply_drop((&mut reply as *mut z_owned_reply_t).cast::<z_moved_reply_t>());
            lent
        });
        assert_eq!(received, alone_with_it, "from the channel");

        z_fifo_handler_reply_drop(
            (&mut handler as *mut z_owned_fifo_handler_reply_t)
                .cast::<z_moved_fifo_handler_reply_t>(),
        );
        undeclare_queryable(queryable);
        z_shm_provider_drop(
            (&mut provider as *mut z_owned_shm_provider_t).cast::<z_moved_shm_provider_t>(),
        );
    }
    world.end([session]);
}
