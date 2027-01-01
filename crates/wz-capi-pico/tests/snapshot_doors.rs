// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The node's resource snapshot taken and read through the C doors (the sampled snapshot of the
//! observation plane).
//!
//! One test, in a process of its own, because the sampler is the process's: the arms run in order
//! against it. Two sessions of the simulated world (`crate::world`) handshake over streams of the
//! program's transport (`crate::streams`), so the listening one has received the handshake's
//! messages; the snapshot is taken of that session. The arms run in a simulation of the model
//! checker (`wz_host_sync::model`), whose clock is the one the sampler reads and moves only where
//! the test sleeps: the period is the build's (`SNAPSHOT_PERIOD_MS`, 1000 by default), a poll at
//! once finds none due however long the host kept the test's thread, and the arm that waits past
//! the period sleeps for it.

#![cfg(all(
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

use wz_capi_pico::result::{ZResult, Z_ERR_GENERIC, Z_ERR_NULL, Z_ERR_OVERFLOW, Z_OK};
use wz_capi_pico::snapshot::{
    zext_resource_reading_t, zext_snapshot_get_size, zext_snapshot_poll, zext_snapshot_read,
    zext_snapshot_set_source, ZEXT_SNAPSHOT_HAS_CPU, ZEXT_SNAPSHOT_HAS_HEAP,
    ZEXT_SNAPSHOT_HAS_TASKS,
};
use wz_capi_pico::{z_config_default, z_loaned_session_t, z_owned_config_t, z_session_loan};
use wz_session_core::caps::{SNAPSHOT_HISTOGRAM_BUCKETS, SNAPSHOT_PERIOD_MS};
use wz_session_core::resource_snapshot::{
    feature_bits, Snapshot, HAS_CPU, HAS_EVENTS, HAS_HEAP, HAS_TASKS, LAYOUT_VERSION,
};

use streams::Streams;
use world::World;

type Decoded = Snapshot<SNAPSHOT_HISTOGRAM_BUCKETS>;

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// The latest snapshot as the door writes it, decoded.
/// What one poll says of `session`: its code and whether it took a snapshot, read over `true`.
unsafe fn polled(session: *const z_loaned_session_t) -> (ZResult, bool) {
    let mut taken = true;
    let code = zext_snapshot_poll(session, &mut taken);
    (code, taken)
}

unsafe fn read_latest() -> Decoded {
    let mut bytes = vec![0u8; zext_snapshot_get_size()];
    let mut length = 0usize;
    assert_eq!(
        zext_snapshot_read(bytes.as_mut_ptr(), bytes.len(), &mut length),
        Z_OK
    );
    assert_eq!(length, bytes.len(), "the whole record is written");
    Decoded::from_bytes(&bytes[..length]).expect("the record decodes")
}

unsafe extern "C" fn platform(out: *mut zext_resource_reading_t, _context: *mut c_void) -> i8 {
    // A source writes no byte past the size the library hands it; one too short to hold the
    // readings answers nothing.
    if (*out).struct_size < std::mem::size_of::<zext_resource_reading_t>() {
        return -1;
    }
    *out = zext_resource_reading_t {
        available: ZEXT_SNAPSHOT_HAS_CPU | ZEXT_SNAPSHOT_HAS_HEAP | ZEXT_SNAPSHOT_HAS_TASKS,
        cpu_permille: 420,
        tasks: 7,
        heap_in_use: 10_000,
        heap_high_water: 12_000,
        ..Default::default()
    };
    0
}

/// Counts itself in the `u32` it is handed.
unsafe extern "C" fn count_a_drop(context: *mut c_void) {
    *context.cast::<u32>() += 1;
}

#[test]
fn a_snapshot_is_taken_on_its_period_and_read_as_bytes() {
    wz_host_sync::model::simulate(arms);
}

/// The arms, in order, on the simulation's clock.
#[cfg(feature = "link-tcp")]
fn arms() {
    assert_eq!(ZEXT_SNAPSHOT_HAS_CPU, u16::from(HAS_CPU));
    assert_eq!(ZEXT_SNAPSHOT_HAS_HEAP, u16::from(HAS_HEAP));
    assert_eq!(ZEXT_SNAPSHOT_HAS_TASKS, u16::from(HAS_TASKS));
    // SAFETY: fresh configs and sessions of the world, each closed before the function returns; the
    // buffers are sized by the door's own answer.
    unsafe {
        let mut drops = 0u32;
        // ARM 1: before the first snapshot there is nothing to read, and the size is the build's.
        assert_eq!(zext_snapshot_get_size(), Decoded::SIZE);
        let mut one = [0u8; 1];
        let mut length = 0usize;
        assert_eq!(
            zext_snapshot_read(one.as_mut_ptr(), one.len(), &mut length),
            Z_ERR_GENERIC,
            "no snapshot yet"
        );
        assert_eq!(polled(std::ptr::null()), (Z_ERR_NULL, false));
        assert_eq!(
            zext_snapshot_poll(std::ptr::null(), std::ptr::null_mut()),
            Z_ERR_NULL
        );

        // The listening session receives the handshake of the one that dials it: the dialler's
        // link is up once the listener has answered the last of it.
        let world = World::new();
        let streams = Streams::new();
        let listener = streams.open_listening(&world, &mut config());
        let dialler = streams.open_dialling(&world, &mut config());
        world.until("the dialler's link to come up", || {
            world.faces_up(&dialler) > 0
        });

        // ARM 2: with a source set, the first poll takes a snapshot of what the source answered and
        // of the messages the session received; a second poll at once finds none due.
        assert_eq!(
            zext_snapshot_set_source(Some(platform), Some(count_a_drop), (&raw mut drops).cast()),
            Z_OK
        );
        assert_eq!(drops, 0, "CONTROL: held");
        assert_eq!(polled(z_session_loan(&*listener)), (Z_OK, true));
        assert_eq!(polled(z_session_loan(&*listener)), (Z_OK, false));
        let first = read_latest();
        // The ring's loss count is the library's to state, so it is measured exactly when the
        // build has the ring, whatever the program's source answers.
        let ring = if cfg!(feature = "event-ring") {
            HAS_EVENTS
        } else {
            0
        };
        assert_eq!(first.available, HAS_CPU | HAS_HEAP | HAS_TASKS | ring);
        assert_eq!(first.cpu_permille, 420);
        assert_ne!(
            first.features & feature_bits::RESOURCE_SNAPSHOT,
            0,
            "the image says it has the snapshot it just took"
        );
        assert_eq!(
            first.features & feature_bits::SUPERVISION != 0,
            cfg!(feature = "supervision"),
            "and says it has the other instruments exactly when it was built with them"
        );
        assert_eq!(first.tasks, 7);
        assert_eq!((first.heap_in_use, first.heap_high_water), (10_000, 12_000));
        assert!(
            first.messages >= 2,
            "the handshake's messages were received and counted: {first:?}"
        );
        assert!(
            first.intervals.iter().sum::<u64>() < first.messages,
            "the first message has no interval"
        );

        // ARM 3: the record starts with its layout version and size, which is what lets a reader
        // of another build tell what it holds.
        let mut bytes = vec![0u8; zext_snapshot_get_size()];
        let mut length = 0usize;
        assert_eq!(
            zext_snapshot_read(bytes.as_mut_ptr(), bytes.len(), &mut length),
            Z_OK
        );
        assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), LAYOUT_VERSION);
        assert_eq!(
            usize::from(u16::from_le_bytes([bytes[2], bytes[3]])),
            length
        );

        // ARM 4: the doors refuse what they cannot use.
        assert_eq!(
            zext_snapshot_read(bytes.as_mut_ptr(), bytes.len() - 1, &mut length),
            Z_ERR_OVERFLOW,
            "a buffer smaller than the record gets none of it"
        );
        assert_eq!(
            zext_snapshot_read(std::ptr::null_mut(), bytes.len(), &mut length),
            Z_ERR_NULL
        );
        assert_eq!(
            zext_snapshot_read(bytes.as_mut_ptr(), bytes.len(), std::ptr::null_mut()),
            Z_ERR_NULL
        );

        // ARM 5: past the period the next poll takes another, numbered after the first; with no
        // source the platform's parts are marked unavailable and not read as zero. The dialling
        // session is closed first, and the count of what the node received does not fall with it.
        world.close(dialler);
        wz_host_sync::sleep_ms(SNAPSHOT_PERIOD_MS as u64 + 100);
        assert_eq!(
            zext_snapshot_set_source(None, None, std::ptr::null_mut()),
            Z_OK
        );
        assert_eq!(drops, 1, "the source cleared is let go of");
        assert_eq!(polled(z_session_loan(&*listener)), (Z_OK, true));
        let second = read_latest();
        assert_eq!(second.sequence, first.sequence.wrapping_add(1));
        assert_eq!(
            second.available, ring,
            "no source, so none of the platform's parts is available"
        );
        assert_eq!(second.cpu_permille, 0);
        assert!(
            second.messages >= first.messages,
            "the count only grows: {} then {}",
            first.messages,
            second.messages
        );
        assert!(second.interval_sum_us >= first.interval_sum_us);

        world.close(listener);
    }
}
