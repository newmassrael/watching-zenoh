// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An offloaded subscriber whose callback blocks, on a session that has a peer, in the simulated
//! world (`crate::sim_world`): what else the session reads goes on. What a lane does with what it
//! cannot hold is `tests/it/files/subscriber_offload.rs`'s, on a session alone.

use super::pair::{met, on_key, subscriber_of, undeclare_subscriber, Sender, Via};
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Condvar, Mutex};
use std::thread::ThreadId;

use crate::abi::{z_moved_closure_sample_t, z_owned_closure_sample_t, z_owned_subscriber_t};
use crate::offload::{
    wz_capi_c_declare_subscriber_offloaded, wz_capi_c_offload_options_t, WZ_CAPI_C_OVERLOAD_REJECT,
};

/// What the callback of a lane did, and whether it may end. A callback run on the thread that turns
/// the world is noted and not held, since nothing would let it go.
struct Lane {
    turns: ThreadId,
    state: Mutex<LaneState>,
    changed: Condvar,
    drops: AtomicUsize,
}

#[derive(Default)]
struct LaneState {
    begun: usize,
    on_the_turning_thread: bool,
    released: bool,
}

unsafe extern "C" fn block(
    _sample: *const crate::abi::z_loaned_sample_t,
    context: *mut std::ffi::c_void,
) {
    // SAFETY: the context is a leaked `Lane` of the test's.
    let lane = unsafe { &*context.cast::<Lane>() };
    let mut state = lane.state.lock().unwrap();
    state.begun += 1;
    if std::thread::current().id() == lane.turns {
        state.on_the_turning_thread = true;
    }
    lane.changed.notify_all();
    while !state.released && !state.on_the_turning_thread {
        state = lane.changed.wait(state).unwrap();
    }
}

unsafe extern "C" fn count_lane_drop(context: *mut std::ffi::c_void) {
    // SAFETY: as `block`.
    unsafe { &*context.cast::<Lane>() }
        .drops
        .fetch_add(1, SeqCst);
}

/// An offloaded subscriber whose callback is busy holds up its own lane and nothing else: while it
/// blocks on its first sample, the session goes on reading, and a plain subscriber of the same
/// session hears the client's put on another key. Undeclaring the offloaded one waits for its
/// thread, so its C `drop(context)` has run when the undeclare returns. Turned red by an offloaded
/// callback run where the session reads, and by an undeclare that leaves the thread running.
#[test]
fn an_offloaded_callback_that_blocks_holds_up_nothing_but_its_own_lane() {
    let lane: &'static Lane = Box::leak(Box::new(Lane {
        turns: std::thread::current().id(),
        state: Mutex::default(),
        changed: Condvar::new(),
        drops: AtomicUsize::new(0),
    }));
    let to_plain: &'static Heard = Box::leak(Box::default());
    let (world, peer, client) = met(&[], &[]);
    let offloaded = on_key("wz/coop/offload/slow", |ke| {
        // SAFETY: the closure, the options and the subscriber are locals handed on; the context is
        // 'static, and the session and the key stand for the call.
        unsafe {
            let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
            crate::sub::z_closure_sample(
                &mut closure,
                Some(block),
                Some(count_lane_drop),
                (lane as *const Lane).cast_mut().cast(),
            );
            let mut offloaded: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                wz_capi_c_declare_subscriber_offloaded(
                    z_session_loan(&*peer),
                    &mut offloaded,
                    ke,
                    (&mut closure as *mut z_owned_closure_sample_t)
                        .cast::<z_moved_closure_sample_t>(),
                    std::ptr::null_mut(),
                    &wz_capi_c_offload_options_t {
                        overload: WZ_CAPI_C_OVERLOAD_REJECT,
                        ..Default::default()
                    },
                ),
                Z_OK
            );
            offloaded
        }
    });
    let plain = subscriber_of(&peer, "wz/coop/offload/plain", to_plain);
    world.turns_to_rest();
    let slow = Sender::new(&client, Via::SessionPut, "wz/coop/offload/slow");
    slow.put(3);
    world.turns_to_rest();
    let begun = {
        let waiting = lane.state.lock().unwrap();
        let state = lane.changed.wait_while(waiting, |state| state.begun == 0);
        let state = state.unwrap();
        (state.begun, state.on_the_turning_thread)
    };
    assert_eq!(
        begun,
        (1, false),
        "the lane's own thread is in the callback"
    );

    let quick = Sender::new(&client, Via::SessionPut, "wz/coop/offload/plain");
    quick.put(3);
    world.turns_to_rest();
    assert_eq!(to_plain.samples.load(SeqCst), 1, "heard while it blocks");
    assert_eq!(lane.drops.load(SeqCst), 0);

    lane.state.lock().unwrap().released = true;
    lane.changed.notify_all();
    undeclare_subscriber(offloaded);
    assert_eq!(
        lane.drops.load(SeqCst),
        1,
        "the undeclare waited for the thread, which dropped the callback"
    );
    slow.end();
    quick.end();
    undeclare_subscriber(plain);
    world.end([client, peer]);
}
