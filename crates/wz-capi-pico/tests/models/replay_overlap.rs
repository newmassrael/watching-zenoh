// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A replay cache answering two overlapping queries of each of two links while two other threads
//! put on its publisher, with the sends not held (`replay-serve-holds-sends = off`, the default): in
//! every schedule drawn no link hears a value twice, and a value a link does not hear is one its put
//! told the program of, or one the cache counts as given up.

use wz_capi_pico::replay_publisher::{
    zext_owned_replay_publisher_t, zext_replay_publisher_counts_t, zext_replay_publisher_drop,
    zext_replay_publisher_get_counts, zext_replay_publisher_get_phase, zext_replay_publisher_loan,
    zext_replay_publisher_move, zext_replay_publisher_new_in, zext_replay_publisher_put,
    zext_replay_publisher_record, zext_replay_publisher_serve, zext_replay_publisher_storage_size,
    zext_replay_shape_t, ZEXT_REPLAY_SEND_EVENT, ZEXT_REPLAY_SERVING_IDLE,
};

use wz_capi_pico::{
    z_bytes_to_slice, z_owned_slice_t, z_query_consolidation_none, z_slice_data, z_slice_drop,
    z_slice_len, z_slice_loan, z_slice_move,
};

use super::*;

/// The links that ask, each with two gets and a subscriber.
const LINKS: usize = 2;

/// The values put while the queries are asked, half by each of two threads.
const VALUES: u8 = 12;

/// The puts of every run that were made while an answer was under way.
static BESIDE: AtomicUsize = AtomicUsize::new(0);

/// The puts of every run the program was told did not go.
static REFUSED: AtomicUsize = AtomicUsize::new(0);

/// The values of every run a link missed with its put untold, and those the caches counted.
static MISSED: AtomicUsize = AtomicUsize::new(0);
static COUNTED: AtomicUsize = AtomicUsize::new(0);
const KEY: &CStr = c"demo/replay/one";
const ASKED: &CStr = c"demo/replay/one/ask";

#[derive(Default)]
struct Got {
    values: Mutex<Vec<Vec<u8>>>,
    probed: AtomicBool,
    ends: AtomicUsize,
}

/// # Safety
/// `payload` is a loaned payload.
unsafe fn bytes_of(payload: *const wz_capi_pico::z_loaned_bytes_t) -> Vec<u8> {
    // SAFETY: the caller's; the slice is made and let go of here.
    unsafe {
        let mut slice: z_owned_slice_t = std::mem::zeroed();
        assert_eq!(z_bytes_to_slice(payload, &mut slice), Z_OK);
        let loaned = z_slice_loan(&slice);
        let bytes = std::slice::from_raw_parts(z_slice_data(loaned), z_slice_len(loaned)).to_vec();
        z_slice_drop(z_slice_move(&mut slice));
        bytes
    }
}

unsafe extern "C" fn on_value(sample: *const z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: the context the test made, leaked; the sample is the call's.
    let (got, bytes) = unsafe {
        let bytes = bytes_of(z_sample_payload(sample));
        (&*context.cast::<Got>(), bytes)
    };
    if bytes == b"probe" {
        got.probed.store(true, Ordering::SeqCst);
    } else {
        got.values.lock().push(bytes);
    }
}

unsafe extern "C" fn on_answer(_reply: *mut z_loaned_reply_t, _context: *mut c_void) {}

unsafe extern "C" fn on_answered(context: *mut c_void) {
    // SAFETY: the context the test made, leaked.
    let got = unsafe { &*context.cast::<Got>() };
    got.ends.fetch_add(1, Ordering::SeqCst);
}

fn replay_beside_puts() {
    let streams = Streams::new();
    // SAFETY: every object is the test's own, alive while it is used, and let go of once every
    // thread has ended.
    unsafe {
        let listener = open_with(&streams, Z_CONFIG_LISTEN_KEY, |config| {
            state_in(config, Z_CONFIG_MODE_KEY, c"peer");
        });
        let diallers: [z_owned_session_t; LINKS] = core::array::from_fn(|_| {
            open_with(&streams, Z_CONFIG_CONNECT_KEY, |config| {
                state_in(config, Z_CONFIG_MODE_KEY, c"peer");
            })
        });
        let gots: [&'static Got; LINKS] = core::array::from_fn(|_| &*Box::leak(Box::default()));
        let contexts: [*mut c_void; LINKS] =
            gots.map(|got| core::ptr::from_ref(got).cast_mut().cast());
        let mut subscribers: [z_owned_subscriber_t; LINKS] =
            core::array::from_fn(|at| subscriber_on(&diallers[at], KEY, on_value, contexts[at]));

        let view = key(KEY);
        let mut publisher: z_owned_publisher_t = std::mem::zeroed();
        assert_eq!(
            z_declare_publisher(
                z_session_loan(&listener),
                &mut publisher,
                z_view_keyexpr_loan(&view),
                std::ptr::null(),
            ),
            Z_OK
        );
        let heard = until(|| {
            put(&listener, KEY, c"probe");
            gots.iter().all(|got| got.probed.load(Ordering::SeqCst))
        });
        assert!(heard, "CONTROL: no put crossed");

        let shape = zext_replay_shape_t {
            struct_size: std::mem::size_of::<zext_replay_shape_t>(),
            frame_max: 8,
            depth: 2,
            instances: 1,
        };
        let mut size = 0;
        assert_eq!(zext_replay_publisher_storage_size(&shape, &mut size), Z_OK);
        let storage: &'static mut [u8] = Vec::leak(vec![0_u8; size]);
        let mut cache: zext_owned_replay_publisher_t = std::mem::zeroed();
        assert_eq!(
            zext_replay_publisher_new_in(
                &mut cache,
                storage.as_mut_ptr().cast(),
                storage.len(),
                z_session_loan(&listener),
                z_publisher_loan(&publisher),
                &shape,
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        let loan = zext_replay_publisher_loan(&cache);
        let first = b"old";
        assert_eq!(
            zext_replay_publisher_record(loan, 0, 1, first.as_ptr(), first.len()),
            Z_OK
        );
        assert_eq!(
            zext_replay_publisher_serve(
                loan,
                z_view_keyexpr_loan(&view),
                c"/ask".as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );

        let cache_at = loan as usize;
        let told: &'static [AtomicBool; VALUES as usize] =
            Box::leak(Box::new(std::array::from_fn(|_| AtomicBool::new(false))));
        let dialled: &[z_owned_session_t; LINKS] = &diallers;
        model::scope(|scope| {
            let putter = |from: u8| {
                for value in (from..VALUES).step_by(2) {
                    let frame = [b'v', value];
                    let mut phase = 0;
                    assert_eq!(
                        zext_replay_publisher_get_phase(cache_at as *const _, &mut phase),
                        Z_OK
                    );
                    BESIDE.fetch_add(
                        usize::from(phase != ZEXT_REPLAY_SERVING_IDLE),
                        Ordering::SeqCst,
                    );
                    let code = zext_replay_publisher_put(
                        cache_at as *const _,
                        0,
                        2,
                        frame.as_ptr(),
                        frame.len(),
                        ZEXT_REPLAY_SEND_EVENT,
                        std::ptr::null_mut(),
                    );
                    if code != Z_OK {
                        told[usize::from(value)].store(true, Ordering::SeqCst);
                        REFUSED.fetch_add(1, Ordering::SeqCst);
                    }
                }
            };
            let first = scope.spawn(move || putter(0));
            let second = scope.spawn(move || putter(1));
            for at in (0..LINKS).chain(0..LINKS) {
                let mut closure = std::mem::zeroed();
                assert_eq!(
                    z_closure_reply(
                        &mut closure,
                        Some(on_answer),
                        Some(on_answered),
                        contexts[at]
                    ),
                    Z_OK
                );
                let asked = key(ASKED);
                let mut options: z_get_options_t = std::mem::zeroed();
                z_get_options_default(&mut options);
                options.consolidation = z_query_consolidation_none();
                assert_eq!(
                    z_get(
                        z_session_loan(&dialled[at]),
                        z_view_keyexpr_loan(&asked),
                        std::ptr::null(),
                        z_closure_reply_move(&mut closure),
                        &mut options,
                    ),
                    Z_OK
                );
            }
            first.join();
            second.join();
        });
        assert!(
            until(|| gots.iter().all(|got| got.ends.load(Ordering::SeqCst) == 2)),
            "the gets end"
        );
        let _ = until(|| {
            gots.iter()
                .all(|got| got.values.lock().len() >= usize::from(VALUES))
        });
        wz_host_sync::sleep_ms(WINDOW_MS);
        let mut counts = zext_replay_publisher_counts_t::default();
        assert_eq!(zext_replay_publisher_get_counts(loan, &mut counts), Z_OK);
        assert_eq!(
            counts.answers,
            2 * LINKS as u64,
            "CONTROL: every query was answered"
        );
        let mut missed_untold = 0_u64;
        for (link, got) in gots.iter().enumerate() {
            let values = got.values.lock().clone();
            let mut times = [0_usize; VALUES as usize];
            for value in &values {
                times[usize::from(value[1])] += 1;
            }
            assert!(
                times.iter().all(|&of| of <= 1),
                "link {link} heard a value twice: {times:?}"
            );
            missed_untold += (0..times.len())
                .filter(|&value| times[value] == 0 && !told[value].load(Ordering::SeqCst))
                .count() as u64;
        }
        MISSED.fetch_add(missed_untold as usize, Ordering::SeqCst);
        COUNTED.fetch_add(counts.deferred_overwritten as usize, Ordering::SeqCst);
        assert!(
            missed_untold <= counts.deferred_overwritten,
            "values neither heard, told nor counted: {missed_untold} missed, {} counted",
            counts.deferred_overwritten
        );

        zext_replay_publisher_drop(zext_replay_publisher_move(&mut cache));
        assert_eq!(
            z_undeclare_publisher(z_publisher_move(&mut publisher)),
            Z_OK
        );
        for subscriber in &mut subscribers {
            assert_eq!(z_undeclare_subscriber(z_subscriber_move(subscriber)), Z_OK);
        }
        for dialler in diallers {
            close(dialler);
        }
        close(listener);
    }
}

/// Runs drawn over the sessions' read tasks and the putting threads.
#[test]
fn values_put_beside_two_answers_of_a_link_reach_it_or_are_told() {
    let search = Search {
        sampled: Some(Sampled {
            seed: 0x77a7_5eed,
            runs: 3_000,
            depth: 4,
        }),
        ..SAMPLED
    };
    model::check_with(search, replay_beside_puts);
    let refused = REFUSED.load(Ordering::SeqCst);
    std::eprintln!(
        "over the runs: {refused} puts refused, {} missed untold, {} counted",
        MISSED.load(Ordering::SeqCst),
        COUNTED.load(Ordering::SeqCst)
    );
    assert!(
        BESIDE.load(Ordering::SeqCst) > 0,
        "CONTROL: no put of any run was beside an answer"
    );
}
