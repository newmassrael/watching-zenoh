// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The timestamp a program states on a put or a delete of its advanced publisher: the one the sample
//! is sent with and the one its cache keeps it with. A sample put with none takes the publisher's.
//!
//! The two sessions are of the simulated world (`crate::world`) over streams of the program's
//! transport (`crate::streams`), so every wait is a count of turns.

#![cfg(all(
    feature = "peer",
    feature = "advanced",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use wz_capi_pico::advanced::{
    ze_advanced_publisher_delete, ze_advanced_publisher_delete_options_default,
    ze_advanced_publisher_delete_options_t, ze_advanced_publisher_loan, ze_advanced_publisher_move,
    ze_advanced_publisher_options_default, ze_advanced_publisher_options_t,
    ze_advanced_publisher_put, ze_advanced_publisher_put_options_default,
    ze_advanced_publisher_put_options_t, ze_advanced_subscriber_move,
    ze_advanced_subscriber_options_default, ze_advanced_subscriber_options_t,
    ze_declare_advanced_publisher, ze_declare_advanced_subscriber, ze_owned_advanced_publisher_t,
    ze_owned_advanced_subscriber_t, ze_undeclare_advanced_publisher,
    ze_undeclare_advanced_subscriber,
};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move, z_config_default,
    z_loaned_sample_t, z_owned_config_t, z_sample_kind, z_sample_kind_t, z_sample_timestamp,
    z_session_loan, z_timestamp_t, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    Z_OK, Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT,
};

use crate::streams::Streams;
use crate::world::World;

/// Of each sample delivered, its kind and the time and the clock of its timestamp.
type Heard = Mutex<Vec<(z_sample_kind_t, u64, [u8; 16])>>;

/// The clock of every timestamp the program states here, which is no session's.
const PROGRAM: [u8; 16] = [7; 16];

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, heard: *mut c_void) {
    let stamp = z_sample_timestamp(sample)
        .as_ref()
        .expect("an advanced publisher's sample has a timestamp");
    let heard = &*(heard as *const Heard);
    heard
        .lock()
        .unwrap()
        .push((z_sample_kind(sample), stamp.time, stamp.id.id));
}

unsafe extern "C" fn on_drop(heard: *mut c_void) {
    drop(Arc::from_raw(heard as *const Heard));
}

fn stated(time: u64) -> z_timestamp_t {
    // SAFETY: a timestamp is plain data.
    let mut stamp: z_timestamp_t = unsafe { std::mem::zeroed() };
    stamp.valid = true;
    stamp.id.id = PROGRAM;
    stamp.time = time;
    stamp
}

unsafe fn put(publisher: &ze_owned_advanced_publisher_t, mut stamp: Option<z_timestamp_t>) {
    let mut options: ze_advanced_publisher_put_options_t = std::mem::zeroed();
    ze_advanced_publisher_put_options_default(&mut options);
    if let Some(stamp) = &mut stamp {
        options.put_options.timestamp = stamp;
    }
    let mut payload = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, c"v".as_ptr()), Z_OK);
    let loaned = ze_advanced_publisher_loan(publisher);
    assert_eq!(
        ze_advanced_publisher_put(loaned, z_bytes_move(&mut payload), &mut options),
        Z_OK
    );
}

unsafe fn delete(publisher: &ze_owned_advanced_publisher_t, mut stamp: z_timestamp_t) {
    let mut options: ze_advanced_publisher_delete_options_t = std::mem::zeroed();
    ze_advanced_publisher_delete_options_default(&mut options);
    options.timestamp = (&raw mut stamp).cast();
    let loaned = ze_advanced_publisher_loan(publisher);
    assert_eq!(ze_advanced_publisher_delete(loaned, &options), Z_OK);
}

unsafe fn config() -> z_owned_config_t {
    let mut config = std::mem::zeroed();
    assert_eq!(z_config_default(&mut config), Z_OK);
    config
}

/// Turned red by a row of the advanced doors that reads no timestamp, a write that hands the
/// publisher's block none, or a cache that keeps a sample with another than it was sent with.
#[test]
fn a_stated_timestamp_is_the_samples_live_and_from_the_cache() {
    let _program = crate::programs::admit();
    // SAFETY: every value is a live local of this frame, let go of once, at its end.
    unsafe {
        let world = World::new();
        let streams = Streams::new();
        let listener = streams.open_listening(&world, &mut config());
        let dialler = streams.open_dialling(&world, &mut config());
        world.until("both links to come up", || {
            world.faces_up(&listener) > 0 && world.faces_up(&dialler) > 0
        });
        let mut key: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"demo/adv/stated".as_ptr()),
            Z_OK
        );

        let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut options);
        options.cache.is_enabled = true;
        options.cache.max_samples = 8;
        options.sample_miss_detection.is_enabled = true;
        let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
        assert_eq!(
            ze_declare_advanced_publisher(
                z_session_loan(&*listener),
                &mut publisher,
                z_view_keyexpr_loan(&key),
                &options,
            ),
            Z_OK
        );
        put(&publisher, Some(stated(42)));
        delete(&publisher, stated(43));
        // A history get asked before the cache's declaration crossed the link ends with nothing.
        world.for_ms(100);

        let heard: Arc<Heard> = Arc::default();
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut closure,
                Some(on_sample),
                Some(on_drop),
                Arc::into_raw(heard.clone()) as *mut c_void,
            ),
            Z_OK
        );
        let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
        ze_advanced_subscriber_options_default(&mut options);
        options.history.is_enabled = true;
        options.history.max_samples = 8;
        let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
        assert_eq!(
            ze_declare_advanced_subscriber(
                z_session_loan(&*dialler),
                &mut subscriber,
                z_view_keyexpr_loan(&key),
                z_closure_sample_move(&mut closure),
                &mut options,
            ),
            Z_OK
        );
        let arrived = |count: usize| heard.lock().unwrap().len() >= count;
        world.until("the cache's two samples", || arrived(2));
        put(&publisher, Some(stated(44)));
        delete(&publisher, stated(45));
        put(&publisher, None);
        world.until("the three put live", || arrived(5));

        let heard = heard.lock().unwrap().clone();
        assert_eq!(
            heard[..4],
            [
                (Z_SAMPLE_KIND_PUT, 42, PROGRAM),
                (Z_SAMPLE_KIND_DELETE, 43, PROGRAM),
                (Z_SAMPLE_KIND_PUT, 44, PROGRAM),
                (Z_SAMPLE_KIND_DELETE, 45, PROGRAM),
            ],
            "the two the cache kept, then the two sent live"
        );
        let (kind, _, clock) = heard[4];
        assert_eq!(kind, Z_SAMPLE_KIND_PUT);
        assert_ne!(
            clock, PROGRAM,
            "a put that states none takes the publisher's"
        );

        assert_eq!(
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
            Z_OK
        );
        assert_eq!(
            ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher)),
            Z_OK
        );
        world.close(dialler);
        world.close(listener);
    }
}
