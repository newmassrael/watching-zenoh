// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The memory of a session dropped while the program's transport it listened over goes on under
//! another session: it is the program's again (`zext_memory_provide`) as the drop ends. One test, in
//! a process of its own, because the memory provided for sessions is the process's; a simulation of
//! the model checker (`wz_host_sync::model`) runs it, whose clock moves where a step waits.

#![cfg(all(
    feature = "app-transport",
    feature = "memory-provider",
    feature = "link-tcp",
    feature = "peer",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "model",
    any(feature = "multi-thread", feature = "single-thread")
))]

#[path = "support/still_program.rs"]
mod still_program;

use std::alloc::Layout;
use std::ffi::c_void;
use std::sync::Mutex;

use wz_capi_pico::app_transport::{
    zext_transport_drop, zext_transport_move, zext_transport_storage_t,
};
use wz_capi_pico::memory_provider::{zext_memory_provide, zext_memory_t, ZEXT_MEMORY_SESSION};
use wz_capi_pico::session_step::zext_session_step;
use wz_capi_pico::{z_owned_session_t, z_session_loan, Z_OK};
use wz_host_sync::model::check;

use still_program::{end, listening, over, Program};

/// The blocks the library holds of the program's, in the order it took them.
type Blocks = Mutex<Vec<usize>>;

unsafe extern "C" fn reserve(bytes: usize, align: usize, context: *mut c_void) -> *mut c_void {
    let layout = Layout::from_size_align(bytes, align).expect("a layout");
    // SAFETY: the library asks for no block of no bytes; the context is the test's blocks.
    let (block, blocks) = unsafe {
        (
            std::alloc::alloc(layout),
            &*context.cast_const().cast::<Blocks>(),
        )
    };
    blocks
        .lock()
        .expect("no test panicked")
        .push(block as usize);
    block.cast()
}

unsafe extern "C" fn release(base: *mut c_void, _bytes: usize, context: *mut c_void) {
    // SAFETY: as in `reserve`. The block is left to the process: its size alone names no layout.
    let blocks = unsafe { &*context.cast_const().cast::<Blocks>() };
    let mut blocks = blocks.lock().expect("no test panicked");
    let before = blocks.len();
    blocks.retain(|block| *block != base as usize);
    assert_eq!(blocks.len() + 1, before, "a block given back once");
}

/// The bound of a step's wait, which nothing ends sooner.
const BOUND_MS: u32 = 1;

/// The steps after which a session that just opened waits for input.
const SETTLED: usize = 8;

fn step(session: &z_owned_session_t) {
    for _ in 0..SETTLED {
        // SAFETY: an open session, which this thread alone calls the library for, and no report.
        let stepped =
            unsafe { zext_session_step(z_session_loan(session), BOUND_MS, std::ptr::null_mut()) };
        assert_eq!(stepped, Z_OK, "a step of an open session");
    }
}

/// Two sessions listen over one transport, each found waiting by a stream the program accepts on
/// its listener. The one dropped gives its memory back then, whichever opened first, while the
/// other is open and the transport the program's: nothing the transport keeps of its links holds
/// it. Turned red by a wake kept with the row of a link its session let go, or handed out of
/// another link's row in its place, whose count of the session no call gives back.
#[test]
fn a_dropped_sessions_memory_comes_back_beside_a_session_still_open() {
    check(|| {
        for dropped_first in [0, 1] {
            let blocks = Blocks::default();
            let memory = zext_memory_t {
                struct_size: size_of::<zext_memory_t>(),
                base: std::ptr::null_mut(),
                len: 0,
                reserve: Some(reserve),
                release: Some(release),
                context: std::ptr::from_ref(&blocks).cast_mut().cast(),
            };
            let held = || blocks.lock().expect("no test panicked").clone();
            let program = Program::default();
            let mut storage = zext_transport_storage_t::new();
            // SAFETY: the storage, the program and the blocks outlive the transport and the
            // sessions, all gone below; the memory stated is taken back before they go.
            unsafe {
                assert_eq!(zext_memory_provide(ZEXT_MEMORY_SESSION, &memory), Z_OK);
                let mut transport = over(&program, &mut storage);
                let mut sessions = Vec::new();
                for locator in [c"tcp/192.0.2.1:7447", c"tcp/192.0.2.1:7448"] {
                    let before = held();
                    let session = listening(&transport, locator);
                    let mut own = held();
                    own.retain(|block| !before.contains(block));
                    assert!(
                        !own.is_empty(),
                        "CONTROL: the session lies in the program's"
                    );
                    sessions.push((session, own));
                }
                for (session, _) in &sessions {
                    step(session);
                }
                for nth in 0..sessions.len() {
                    program.accept(&transport, nth);
                }
                let (dropped, _) = sessions.remove(dropped_first);
                let (open, own) = sessions.remove(0);
                end(dropped);
                assert_eq!(held(), own, "the memory of the open session alone");
                step(&open);
                end(open);
                assert_eq!(held(), [0; 0], "and none after it");
                assert_eq!(program.dropped(), 0, "CONTROL: the transport goes on");
                zext_transport_drop(zext_transport_move(&mut transport));
                assert_eq!(program.dropped(), 1);
                let none = zext_memory_provide(ZEXT_MEMORY_SESSION, std::ptr::null());
                assert_eq!(none, Z_OK, "no block is out");
            }
        }
    });
}
