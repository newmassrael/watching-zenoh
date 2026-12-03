// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! An advanced subscriber that holds the samples its history waits for in bytes the program lends
//! it (`zext_declare_advanced_subscriber`), across two sessions on loopback: a listener whose
//! advanced publisher keeps four samples in its cache, and a dialler whose subscriber asks for
//! them.
//!
//! ## What is measured
//!
//! - Bytes sized for the whole history (`zext_advanced_subscriber_storage_size(4, ..)`) under
//!   `ZEXT_HISTORY_EVICT_OLDEST` deliver the four samples in the order they were put.
//! - Bytes sized for one sample under `ZEXT_HISTORY_REFUSE_NEW` hold the first history sample and
//!   refuse the rest: the get's end delivers that one alone, and a put after it is delivered live
//!   past the hole the refused ones left.
//! - The same bytes under `ZEXT_HISTORY_REFUSE_NEW`, for a publisher that stamps its samples with
//!   a time and no sequence number, hold the first and count the three refused in the
//!   subscriber's losses (`zext_advanced_subscriber_get_losses`), which no miss listener is told of.
//! - The bytes are released once per declaration, at its undeclare, and not before.
//!
//! ## What keeps it non-vacuous
//!
//! A history get asked before the publisher's cache was declared to the dialler ends with nothing:
//! the subscriber is declared again until its history arrives, each declaration undeclared and its
//! bytes counted released, so the assertions read a history that came through the lent bytes.

#![cfg(all(feature = "peer", feature = "advanced"))]

use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_pico::advanced::{
    ze_advanced_publisher_loan, ze_advanced_publisher_move, ze_advanced_publisher_options_default,
    ze_advanced_publisher_options_t, ze_advanced_publisher_put, ze_advanced_subscriber_loan,
    ze_advanced_subscriber_move, ze_advanced_subscriber_options_default,
    ze_advanced_subscriber_options_t, ze_declare_advanced_publisher, ze_owned_advanced_publisher_t,
    ze_owned_advanced_subscriber_t, ze_undeclare_advanced_publisher,
    ze_undeclare_advanced_subscriber, zext_advanced_subscriber_get_losses,
    zext_advanced_subscriber_losses_t,
};
use wz_capi_pico::history_storage::{
    zext_advanced_subscriber_options_t, zext_advanced_subscriber_storage_size,
    zext_declare_advanced_subscriber, zext_history_overflow_t, zext_history_storage_t,
    ZEXT_HISTORY_EVICT_OLDEST, ZEXT_HISTORY_REFUSE_NEW,
};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_bytes_to_slice, z_close, z_closure_sample,
    z_closure_sample_move, z_config_default, z_config_loan_mut, z_config_move, z_loaned_sample_t,
    z_open, z_owned_config_t, z_owned_session_t, z_owned_slice_t, z_sample_payload, z_session_drop,
    z_session_loan, z_session_loan_mut, z_session_move, z_slice_data, z_slice_drop, z_slice_len,
    z_slice_loan, z_slice_move, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_OK,
};
use wz_runtime_tokio_test_support::free_port;

/// What the subscriber was delivered, each payload as text.
type Delivered = Arc<Mutex<Vec<String>>>;

/// The four samples the publisher's cache keeps before the subscriber asks.
const HISTORY: [&CStr; 4] = [c"one", c"two", c"three", c"four"];

/// The longest sample any test here puts: its key and payload together, with room to spare.
const SAMPLE_BYTES: usize = 64;

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let delivered = &*(ctx as *const Mutex<Vec<String>>);
    let mut slice: z_owned_slice_t = std::mem::zeroed();
    if z_bytes_to_slice(z_sample_payload(sample), &mut slice) != Z_OK {
        return;
    }
    let loaned = z_slice_loan(&slice);
    let (data, len) = (z_slice_data(loaned), z_slice_len(loaned));
    if !data.is_null() {
        let bytes = std::slice::from_raw_parts(data, len);
        delivered
            .lock()
            .unwrap()
            .push(String::from_utf8_lossy(bytes).into_owned());
    }
    z_slice_drop(z_slice_move(&mut slice));
}

unsafe extern "C" fn on_drop(ctx: *mut c_void) {
    drop(Arc::from_raw(ctx as *const Mutex<Vec<String>>));
}

/// Counts the releases of lent bytes whose context is an `AtomicUsize`.
unsafe extern "C" fn count_release(_bytes: *mut c_void, context: *mut c_void) {
    (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

unsafe fn open_with(key: u8, endpoint: &CStr) -> Option<z_owned_session_t> {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(z_config_loan_mut(&mut cfg), key, endpoint.as_ptr()),
        Z_OK
    );
    let mut session: z_owned_session_t = std::mem::zeroed();
    (z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) == Z_OK).then_some(session)
}

/// Two sessions on loopback: a listener and a dialler.
unsafe fn connected_pair() -> (z_owned_session_t, z_owned_session_t) {
    let port = free_port();
    let endpoint = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let listener = open_with(Z_CONFIG_LISTEN_KEY, &endpoint).expect("the listener opens");
    for _ in 0..250 {
        if let Some(dialler) = open_with(Z_CONFIG_CONNECT_KEY, &endpoint) {
            return (listener, dialler);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the dialler never opened");
}

unsafe fn close(mut session: z_owned_session_t) {
    z_close(z_session_loan_mut(&mut session), std::ptr::null());
    z_session_drop(z_session_move(&mut session));
}

/// An advanced publisher on `key` of `session` with a cache of eight samples, which has put
/// [`HISTORY`]: with sequence numbers when `sequenced`, else stamped with a time alone, as a cache
/// with no miss detection is.
unsafe fn publisher_with_history(
    session: &z_owned_session_t,
    key: &z_view_keyexpr_t,
    sequenced: bool,
) -> ze_owned_advanced_publisher_t {
    let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
    ze_advanced_publisher_options_default(&mut options);
    options.cache.is_enabled = true;
    options.cache.max_samples = 8;
    options.sample_miss_detection.is_enabled = sequenced;
    let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
    assert_eq!(
        ze_declare_advanced_publisher(
            z_session_loan(session),
            &mut publisher,
            z_view_keyexpr_loan(key),
            &options,
        ),
        Z_OK
    );
    for payload in HISTORY {
        put(&publisher, payload);
    }
    publisher
}

unsafe fn put(publisher: &ze_owned_advanced_publisher_t, payload: &CStr) {
    let mut bytes = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut bytes, payload.as_ptr()), Z_OK);
    assert_eq!(
        ze_advanced_publisher_put(
            ze_advanced_publisher_loan(publisher),
            z_bytes_move(&mut bytes),
            std::ptr::null_mut(),
        ),
        Z_OK
    );
}

/// Wait until `delivered` holds `count` payloads, for at most `budget`.
fn wait_for(delivered: &Delivered, count: usize, budget: Duration) -> bool {
    let deadline = Instant::now() + budget;
    while delivered.lock().unwrap().len() < count {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

/// A subscriber of `session` on `key` asking for its history, declared over `words` lent
/// with `overflow` until the history's first `first` samples arrive: each declaration whose get
/// ended before the publisher's cache was known is undeclared and declared again. The subscriber,
/// what it was delivered, and how many declarations were made.
unsafe fn subscribed_with_history(
    session: &z_owned_session_t,
    key: &z_view_keyexpr_t,
    words: &mut [u64],
    overflow: zext_history_overflow_t,
    released: &AtomicUsize,
    first: usize,
) -> (ze_owned_advanced_subscriber_t, Delivered, usize) {
    for declarations in 1..=20 {
        let ext = zext_advanced_subscriber_options_t {
            storage: zext_history_storage_t {
                bytes: words.as_mut_ptr().cast(),
                len: std::mem::size_of_val(words),
                release: Some(count_release),
                release_context: released as *const AtomicUsize as *mut c_void,
                overflow,
                reserved: [0; 7],
            },
            ..zext_advanced_subscriber_options_t::DEFAULT
        };
        let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
        ze_advanced_subscriber_options_default(&mut options);
        options.history.is_enabled = true;
        options.history.max_samples = 8;
        options.recovery.is_enabled = false;
        let delivered: Delivered = Arc::new(Mutex::new(Vec::new()));
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut closure,
                Some(on_sample),
                Some(on_drop),
                Arc::into_raw(delivered.clone()) as *mut c_void,
            ),
            Z_OK
        );
        let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
        assert_eq!(
            zext_declare_advanced_subscriber(
                z_session_loan(session),
                &mut subscriber,
                z_view_keyexpr_loan(key),
                z_closure_sample_move(&mut closure),
                &mut options,
                &ext,
            ),
            Z_OK
        );
        assert_eq!(
            released.load(Ordering::SeqCst),
            declarations - 1,
            "held while declared"
        );
        if wait_for(&delivered, first, Duration::from_secs(2)) {
            return (subscriber, delivered, declarations);
        }
        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
            Z_OK
        );
        assert_eq!(released.load(Ordering::SeqCst), declarations);
    }
    panic!("no declaration of the subscriber was answered with its history");
}

/// Lent bytes sized for `samples` samples of [`SAMPLE_BYTES`], as words.
fn lent_words(samples: usize) -> Vec<u64> {
    let mut bytes = 0;
    // SAFETY: `bytes` is a live local.
    let sized = unsafe { zext_advanced_subscriber_storage_size(samples, SAMPLE_BYTES, &mut bytes) };
    assert_eq!(sized, Z_OK, "a hold-back of {samples} samples fits");
    assert!(bytes > 0);
    vec![0; bytes.div_ceil(8)]
}

#[test]
fn lent_bytes_sized_for_the_history_deliver_it_whole_and_in_order() {
    let _program = crate::programs::admit();
    unsafe {
        let (listener, dialler) = connected_pair();
        let mut key: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"demo/lent/whole".as_ptr()),
            Z_OK
        );
        let mut publisher = publisher_with_history(&listener, &key, true);
        let released = AtomicUsize::new(0);
        let mut words = lent_words(HISTORY.len());
        let (mut subscriber, delivered, declarations) = subscribed_with_history(
            &dialler,
            &key,
            &mut words,
            ZEXT_HISTORY_EVICT_OLDEST,
            &released,
            HISTORY.len(),
        );
        assert_eq!(
            *delivered.lock().unwrap(),
            ["one", "two", "three", "four"],
            "the history the cache gave, whole and in the order it was put"
        );
        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
            Z_OK
        );
        assert_eq!(
            released.load(Ordering::SeqCst),
            declarations,
            "released once per declaration, by its undeclare"
        );
        assert_eq!(
            ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)),
            Z_OK
        );
        close(dialler);
        close(listener);
    }
}

#[test]
fn lent_bytes_that_refuse_new_keep_the_first_and_go_on_live_past_the_rest() {
    let _program = crate::programs::admit();
    unsafe {
        let (listener, dialler) = connected_pair();
        let mut key: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"demo/lent/refuse".as_ptr()),
            Z_OK
        );
        let mut publisher = publisher_with_history(&listener, &key, true);
        let released = AtomicUsize::new(0);
        let mut words = lent_words(1);
        let (mut subscriber, delivered, declarations) = subscribed_with_history(
            &dialler,
            &key,
            &mut words,
            ZEXT_HISTORY_REFUSE_NEW,
            &released,
            1,
        );
        // Whatever else the get's end would deliver has arrived by now.
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            *delivered.lock().unwrap(),
            ["one"],
            "the bytes held the first sample and refused the rest"
        );
        put(&publisher, c"five");
        assert!(
            wait_for(&delivered, 2, Duration::from_secs(10)),
            "the live put arrives"
        );
        assert_eq!(
            *delivered.lock().unwrap(),
            ["one", "five"],
            "a live sample goes on past the hole the refused ones left"
        );
        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
            Z_OK
        );
        assert_eq!(released.load(Ordering::SeqCst), declarations);
        assert_eq!(
            ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)),
            Z_OK
        );
        close(dialler);
        close(listener);
    }
}

#[test]
fn lent_bytes_that_refuse_a_timestamped_sample_count_it_lost() {
    let _program = crate::programs::admit();
    unsafe {
        let (listener, dialler) = connected_pair();
        let mut key: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"demo/lent/stamped".as_ptr()),
            Z_OK
        );
        let mut publisher = publisher_with_history(&listener, &key, false);
        let released = AtomicUsize::new(0);
        let mut words = lent_words(1);
        let (mut subscriber, delivered, declarations) = subscribed_with_history(
            &dialler,
            &key,
            &mut words,
            ZEXT_HISTORY_REFUSE_NEW,
            &released,
            1,
        );
        // Whatever else the get's end would deliver has arrived by now.
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            *delivered.lock().unwrap(),
            ["one"],
            "the bytes held the first sample and refused the rest"
        );
        let mut losses = zext_advanced_subscriber_losses_t {
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            struct_size: std::mem::size_of::<zext_advanced_subscriber_losses_t>(),
            unattributed: u64::MAX,
        };
        assert_eq!(
            zext_advanced_subscriber_get_losses(
                ze_advanced_subscriber_loan(&subscriber),
                &mut losses
            ),
            Z_OK
        );
        assert_eq!(
            losses.unattributed, 3,
            "each refused sample of no sequence number is counted"
        );
        assert_eq!(
            losses.struct_size,
            std::mem::size_of::<zext_advanced_subscriber_losses_t>()
        );
        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
            Z_OK
        );
        assert_eq!(released.load(Ordering::SeqCst), declarations);
        assert_eq!(
            ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)),
            Z_OK
        );
        close(dialler);
        close(listener);
    }
}
