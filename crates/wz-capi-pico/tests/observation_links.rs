// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The links between the instruments of the observation plane, through the C doors.
//!
//! One test, in a process of its own, because the clock registry, the event log, the supervisor and
//! the sampler are the process's: the arms run in order against them.
//!
//! * LINK 1, the events carry the time of the clock the program registered.
//! * LINK 2, a supervised checkpoint that misses its deadline writes one event, whatever the
//!   program's hook does.
//! * LINK 3, the snapshot carries the event ring's loss count, marked measured.
//!
//! The log is the process's instruments', which the first object opens: a config is made first.
//!
//! The links run in a simulation of the model checker (`wz_host_sync::model`), whose clock is the
//! one the supervisor reads and moves only where the test sleeps, and the sessions of LINK 3 are
//! sessions of the simulated world (`crate::world`) over streams of the program's transport
//! (`crate::streams`).

#![cfg(all(
    feature = "clock-source",
    feature = "event-ring",
    feature = "supervision",
    feature = "resource-snapshot",
    feature = "peer",
    feature = "model",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use wz_test_panics as _;

#[path = "support/program_streams.rs"]
mod streams;
#[path = "support/program_world.rs"]
mod world;

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};

use wz_capi_pico::clock_source::{zext_clock_source_register, zext_clock_source_unregister};
use wz_capi_pico::closures::{
    zext_closure_supervision, zext_closure_supervision_move, zext_owned_closure_supervision_t,
    zext_supervision_expiry_t,
};
use wz_capi_pico::event_log::{
    zext_event_emit, zext_event_read, zext_event_t, ZEXT_EVENT_LEVEL_LIBRARY, ZEXT_EVENT_RECORD,
    ZEXT_EVENT_SOURCE_LIBRARY, ZEXT_EVENT_SOURCE_SUPERVISION_EXPIRED,
};
use wz_capi_pico::result::Z_OK;
use wz_capi_pico::snapshot::{zext_snapshot_get_size, zext_snapshot_poll, zext_snapshot_read};
use wz_capi_pico::supervision::{
    zext_supervision_check, zext_supervision_set_callback, zext_supervision_start,
    zext_supervision_stop,
};
use wz_capi_pico::{
    z_config_default, z_config_drop, z_config_move, z_owned_config_t, z_session_loan,
};
use wz_session_core::caps::SNAPSHOT_HISTOGRAM_BUCKETS;
use wz_session_core::resource_snapshot::{feature_bits, Snapshot, HAS_EVENTS};

use streams::Streams;
use world::World;

/// Seconds ahead of the system clock, so an event stamped by the registered clock cannot be
/// mistaken for one stamped by the system's.
const AHEAD: u64 = 4_000_000_000;

unsafe extern "C" fn registered_clock(
    secs: *mut u64,
    nanos: *mut u32,
    _context: *mut c_void,
) -> i8 {
    *secs = AHEAD;
    *nanos = 0;
    0
}

static HOOK_CALLS: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn hook(_expiry: *const zext_supervision_expiry_t, _context: *mut c_void) {
    HOOK_CALLS.fetch_add(1, Ordering::SeqCst);
}

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// Every event from `cursor` on, as `(source, level, timestamp, args)`.
unsafe fn read_all(cursor: &mut u64) -> Vec<(u16, u8, u64, Vec<u64>)> {
    let mut all = Vec::new();
    loop {
        let mut out = zext_event_t::default();
        let mut args = [0u64; 8];
        assert_eq!(
            zext_event_read(cursor, &mut out, args.as_mut_ptr(), args.len()),
            Z_OK
        );
        if out.kind != ZEXT_EVENT_RECORD {
            return all;
        }
        let kept = usize::from(out.arg_count).min(args.len());
        all.push((out.source, out.level, out.timestamp, args[..kept].to_vec()));
    }
}

#[test]
fn the_instruments_are_linked_through_the_doors() {
    wz_host_sync::model::simulate(links);
}

/// The links, in order, on the simulation's clock.
#[cfg(feature = "link-tcp")]
fn links() {
    assert_eq!(ZEXT_EVENT_LEVEL_LIBRARY, 255);
    assert_eq!(
        ZEXT_EVENT_SOURCE_SUPERVISION_EXPIRED,
        ZEXT_EVENT_SOURCE_LIBRARY
    );
    // SAFETY: fresh configs and sessions of the world, each closed before the function returns.
    unsafe {
        let mut first: z_owned_config_t = std::mem::zeroed();
        assert_eq!(
            z_config_default(&mut first),
            Z_OK,
            "the first object opens the log"
        );
        z_config_drop(z_config_move(&mut first));
        let mut cursor = 0u64;

        // LINK 1: an event written while a clock is registered carries that clock's seconds.
        let mut handle = 0u32;
        assert_eq!(
            zext_clock_source_register(
                &mut handle,
                Some(registered_clock),
                None,
                std::ptr::null_mut()
            ),
            Z_OK
        );
        assert_eq!(zext_event_emit(3, 0x4200, std::ptr::null(), 0), Z_OK);
        let events = read_all(&mut cursor);
        assert_eq!(events.len(), 1);
        assert_eq!(
            events[0].2 >> 32,
            AHEAD,
            "the event is stamped by the registered clock"
        );
        assert_eq!(zext_clock_source_unregister(handle), Z_OK);

        // LINK 2: a checkpoint that misses its deadline writes one event, carrying the library's
        // level and source and the checkpoint's number, and the program's hook still runs.
        let mut owned = zext_owned_closure_supervision_t {
            context: std::ptr::null_mut(),
            call: None,
            drop: None,
        };
        assert_eq!(
            zext_closure_supervision(&mut owned, Some(hook), None, std::ptr::null_mut()),
            Z_OK
        );
        assert_eq!(
            zext_supervision_set_callback(zext_closure_supervision_move(&mut owned)),
            Z_OK
        );
        assert_eq!(zext_supervision_start(1, 100), Z_OK);
        wz_host_sync::sleep_ms(250);
        assert_eq!(zext_supervision_check(), Z_OK);
        assert_eq!(zext_supervision_check(), Z_OK);
        let events = read_all(&mut cursor);
        assert_eq!(events.len(), 1, "one expiry, one event: {events:?}");
        let (source, level, timestamp, args) = &events[0];
        assert_eq!(*source, ZEXT_EVENT_SOURCE_SUPERVISION_EXPIRED);
        assert_eq!(*level, ZEXT_EVENT_LEVEL_LIBRARY);
        assert_eq!(args, &[1]);
        assert!(
            *timestamp >> 32 > 1_700_000_000,
            "stamped with the time now"
        );
        assert_eq!(HOOK_CALLS.load(Ordering::SeqCst), 1);
        assert_eq!(zext_supervision_stop(1), Z_OK);

        // LINK 3: the snapshot says the ring was measured, and that it refused nothing: the build
        // keeps overwrite-oldest, which refuses none (the drop-newest count is `wz-node-time`'s
        // unit test).
        let world = World::new();
        let streams = Streams::new();
        let listener = streams.open_listening(&world, &mut config());
        let dialler = streams.open_dialling(&world, &mut config());
        world.until("the dialler's link to come up", || {
            world.faces_up(&dialler) > 0
        });
        let mut taken = false;
        assert_eq!(
            zext_snapshot_poll(z_session_loan(&*listener), &mut taken),
            Z_OK
        );
        assert!(taken, "the first poll takes one");
        let mut bytes = vec![0u8; zext_snapshot_get_size()];
        let mut length = 0usize;
        assert_eq!(
            zext_snapshot_read(bytes.as_mut_ptr(), bytes.len(), &mut length),
            Z_OK
        );
        let snapshot =
            Snapshot::<SNAPSHOT_HISTOGRAM_BUCKETS>::from_bytes(&bytes[..length]).unwrap();
        assert_eq!(snapshot.available & HAS_EVENTS, HAS_EVENTS);
        assert_eq!(snapshot.events_dropped, 0);
        let all = feature_bits::CLOCK_SOURCE
            | feature_bits::EVENT_RING
            | feature_bits::SUPERVISION
            | feature_bits::RESOURCE_SNAPSHOT;
        assert_eq!(
            snapshot.features, all,
            "the image says it has all four instruments"
        );
        world.close(dialler);
        world.close(listener);
    }
}
