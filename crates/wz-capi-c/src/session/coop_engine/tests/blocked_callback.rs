// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A subscriber's callback that blocks past the session's lease leaves the peers hearing the
//! session while it blocks, as upstream zenoh's does: zenoh's receive task calls the callbacks
//! (`io/zenoh-transport/src/unicast/universal/link.rs` @ `transport.read_messages(batch, link,`)
//! while its transmit task sends a KeepAlive on each tick the link was silent in (same file @ `let
//! message: TransportMessage = KeepAlive.into();`), so a peer's lease of the session runs on
//! whatever its callbacks do. The session here sends its keep-alives beside its read
//! (`LeaseTask`); the control opens the same listener with them left to the read, zenoh-pico's
//! one executor, and its dialler loses the link while the callback blocks.
//!
//! The listener is driven by the library, on threads of its own, since which thread sends is the
//! subject; the dialler is stepped by the test, and the two meet in the simulated world
//! (`crate::sim_world`). The callback blocks until the test lets it go, and the time the lease is
//! counted in is the world's, which the test alone moves: so the callback has blocked for as long as
//! the test moved the time on, however long the host took. The step of a face is lent to the thread
//! that calls back for it, so no other thread that reads sends that face's keep-alives.
//!
//! What a session does once its callback returns is not judged here: upstream's own receive task
//! finds its lease of the peer expired then (same file @ `bail!("{link}: expired after {}
//! milliseconds"`), which a block past the lease always reaches.

use std::ffi::c_void;
use std::sync::{Condvar, Mutex};

use wz_codecs::wire_const::T_MID_KEEP_ALIVE;

use super::lease_expiry::batches;
use super::matching::publisher_matches;
use super::pair::{on_key, publisher_of, undeclare_publisher, undeclare_subscriber};
use super::*;
use crate::abi::{
    z_moved_bytes_t, z_moved_closure_sample_t, z_moved_config_t, z_owned_bytes_t,
    z_owned_closure_sample_t, z_owned_subscriber_t,
};
use crate::sim_world::World;

const KEY: &str = "wz/coop/blocking";

/// The lease each end states, in milliseconds.
const LEASE_MS: u64 = 1_000;

/// What holds the listener's callbacks: whether one is in it, and whether they may leave.
#[derive(Default)]
struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

#[derive(Default)]
struct GateState {
    entered: bool,
    open: bool,
}

impl Gate {
    fn wait_entered(&self) {
        let state = self.state.lock().unwrap();
        let _entered = self
            .changed
            .wait_while(state, |state| !state.entered)
            .unwrap();
    }

    fn open(&self) {
        self.state.lock().unwrap().open = true;
        self.changed.notify_all();
    }
}

unsafe extern "C" fn block(_sample: *const crate::abi::z_loaned_sample_t, context: *mut c_void) {
    // SAFETY: the context is a leaked `Gate` of the test's.
    let gate = unsafe { &*context.cast::<Gate>() };
    let mut state = gate.state.lock().unwrap();
    state.entered = true;
    gate.changed.notify_all();
    let _open = gate.changed.wait_while(state, |state| !state.open).unwrap();
}

/// The door that opens a session as `z_open` does, its keep-alives sent where `lease` says.
fn by_keeping(
    lease: Option<LeaseBesideRead>,
) -> impl FnOnce(*mut z_owned_session_t, *mut z_moved_config_t) -> ZResult {
    move |session, config| {
        // SAFETY: the place of a session and a config of the world's, both live for the call.
        let config = match unsafe { crate::session::take_config(session, config) } {
            Ok(config) => config,
            Err(code) => return code,
        };
        match open_keeping(config, NO_SHM_CLIENTS, lease) {
            Ok(opened) => {
                let handle = Box::into_raw(Box::new(opened)) as Handle;
                // SAFETY: as above.
                unsafe { *session = z_owned_session_t::from_handle(handle) };
                Z_OK
            }
            Err(refused) => refused.code(),
        }
    }
}

/// A subscriber of [`KEY`] on `session` whose callback `gate` holds.
fn subscribe_blocking(session: &z_owned_session_t, gate: &'static Gate) -> z_owned_subscriber_t {
    on_key(KEY, |ke| {
        // SAFETY: the closure and the subscriber are locals handed on; the context is 'static, and
        // the session and the key stand for the call.
        unsafe {
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(block),
                None,
                (gate as *const Gate).cast_mut().cast(),
            );
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                crate::sub::z_declare_subscriber(
                    z_session_loan(session),
                    &mut subscriber,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                ),
                Z_OK
            );
            subscriber
        }
    })
}

/// `judge` with a listener whose keep-alives go where `lease` says and a dialler that holds its one
/// link to it, a callback of the listener's blocked by the dialler's put, what the listener writes
/// from here on read on its way, and the world's time standing still.
fn while_blocked(lease: Option<LeaseBesideRead>, judge: impl FnOnce(&World)) {
    let world = World::timed_by_looks(0);
    let gate: &'static Gate = Box::leak(Box::default());
    let at = format!("[\"{}\"]", World::locator(0));
    let mode = ("mode", "\"peer\"".to_owned());
    let states = ("transport/link/tx/lease", LEASE_MS.to_string());
    let (code, listener) = world.open_threaded_by(
        &[
            mode.clone(),
            ("listen/endpoints", at.clone()),
            states.clone(),
        ],
        by_keeping(lease),
    );
    assert_eq!(code, Z_OK, "the listener opens");
    let subscriber = subscribe_blocking(&listener, gate);
    let dialler = world.opened(
        &[
            mode,
            ("listen/endpoints", "[]".to_owned()),
            ("connect/endpoints", at),
            states,
        ],
        "the dialler opens",
    );
    let publisher = publisher_of(&dialler, KEY);
    world.turns_beside(|| publisher_matches(&publisher));
    // SAFETY: the publisher is live; the payload is a local moved in.
    unsafe {
        let mut payload = payload_of(4);
        assert_eq!(
            crate::publisher::z_publisher_put(
                crate::publisher::z_publisher_loan(&publisher),
                (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
    }
    world.turns(1);
    gate.wait_entered();
    assert_eq!(world.streams(), (1, 1), "the dialler holds its link");
    // A dialler that lost its link dials again, which is no part of what is read.
    world.refuse_dials(0, u32::MAX);
    world.tap(&listener);
    judge(&world);
    gate.open();
    undeclare_publisher(publisher);
    undeclare_subscriber(subscriber);
    world.end([dialler, listener]);
}

/// How many keep-alives the listener wrote since this was last asked.
fn keep_alives(world: &World) -> usize {
    batches(&world.tapped())
        .iter()
        .filter(|batch| batch.first() == Some(&T_MID_KEEP_ALIVE))
        .count()
}

/// zenoh-c's session: its keep-alives go beside its read, so the dialler hears one in each half of
/// the lease and keeps its link through a callback that blocks for two of them. CONTROL: the test
/// below. Turned red by a session whose keep-alives the read alone sends (`open_config` stating no
/// `LeaseBesideRead`) or a lease turn that sends none: the listener then writes nothing, and the test
/// waits for it.
#[test]
fn a_callback_that_blocks_past_the_lease_leaves_the_peers_hearing_the_session() {
    while_blocked(Some(LeaseBesideRead), |world| {
        for half in 1..=4 {
            world.advance_ms(LEASE_MS / 2);
            world.turns_beside(|| keep_alives(world) > 0);
            // Heard by the dialler before the time moves on.
            world.turns(1);
            assert_eq!(world.streams(), (1, 1), "after {half} halves of the lease");
        }
    });
}

/// The same listener with its keep-alives left to its read, zenoh-pico's contract, falls silent while
/// its callback blocks: it writes nothing, and the dialler's lease of it runs out. Turned red by a
/// callback that leaves its face to another thread that reads, or by a dialler whose session holds a
/// link its lease ended until the silent peer ends its stream.
#[test]
fn a_callback_that_blocks_past_the_lease_silences_a_session_whose_read_keeps_it() {
    while_blocked(None, |world| {
        world.advance_ms(LEASE_MS / 2);
        world.turns(1);
        assert_eq!(world.streams(), (1, 1), "CONTROL: the lease runs yet");
        world.advance_ms(LEASE_MS);
        world.turns(1);
        assert_eq!(world.streams(), (1, 0), "the dialler let its link go");
        assert_eq!(world.tapped(), [], "the listener wrote nothing");
    });
}
