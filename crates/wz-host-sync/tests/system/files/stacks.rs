// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A thread on a stack of a stated size, in a program whose thread-locals take more than that size.

use std::cell::Cell;
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_host_sync::{spawn_sized_as, ThreadRole};

/// The bytes of the stack each thread of these tests is given.
const STACK: usize = 256 << 10;

/// The bytes of this program's own thread-locals: more than [`STACK`].
const LOCALS: usize = 384 << 10;

/// The bytes of its stack a thread's body writes: most of [`STACK`].
const WRITTEN: usize = 192 << 10;

thread_local! {
    static WIDE: Cell<[u8; LOCALS]> = const { Cell::new([0; LOCALS]) };
}

static SIZED: ThreadRole = ThreadRole::new("sized");

/// Write [`WRITTEN`] bytes of the calling thread's stack, and count them.
#[inline(never)]
fn write_the_stack() -> usize {
    let mut room = [0u8; WRITTEN];
    black_box(&mut room).fill(1);
    room.iter().copied().map(usize::from).sum()
}

/// A thread is started on a small stack, and has that stack for its body, in a program whose
/// thread-locals are wider than it. Turned red by the C library's taking them out of the stack
/// asked for: it then refuses the thread, or leaves its body less.
#[test]
fn a_small_stack_is_the_bodys_beside_wide_thread_locals() {
    let wrote = Arc::new(AtomicUsize::new(0));
    let told = Arc::clone(&wrote);
    let thread = spawn_sized_as(&SIZED, STACK, move || {
        WIDE.with(|wide| black_box(wide.as_ptr()));
        told.store(write_the_stack(), Ordering::Release);
    })
    .expect("the host starts the thread");
    thread.join();
    assert_eq!(wrote.load(Ordering::Acquire), WRITTEN, "the body ran whole");
}
