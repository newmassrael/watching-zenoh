// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The memory the keeper shares with every process on the clock, as `c/memory.h` lays it out.

use std::fs::File;
use std::io;
use std::mem::size_of;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicI32, AtomicI64, AtomicU32, AtomicU8, Ordering};

const WAITERS: usize = 1024;
const REFUSAL_BYTES: usize = 56;

const IDLE: u32 = 0;
const ARMED: u32 = 1;
const DUE: u32 = 2;

/// One thread, and the wait for a time it is in.
#[repr(C)]
pub struct Waiter {
    tid: AtomicI32,
    state: AtomicU32,
    deadline: AtomicI64,
}

#[repr(C)]
pub struct Memory {
    now: AtomicI64,
    wall: AtomicI64,
    /// 1 while the name is written, 2 once it is.
    refused: AtomicU32,
    refusal: [AtomicU8; REFUSAL_BYTES],
    waiters: [Waiter; WAITERS],
}

impl Memory {
    /// The memory in `file`, whose clock starts at `now` and whose calendar is `wall` ahead of it.
    pub fn over(file: &File, now: i64, wall: i64) -> io::Result<&'static Memory> {
        file.set_len(size_of::<Memory>() as u64)?;
        // SAFETY: a new shared mapping of the file, which is as long as asked.
        let at = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size_of::<Memory>(),
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        if at == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the mapping is never unmapped, is as long and as aligned as a `Memory`, and every
        // field of one is an atomic for which zero is a value.
        let memory = unsafe { &*at.cast::<Memory>() };
        memory.now.store(now, Ordering::SeqCst);
        memory.wall.store(wall, Ordering::SeqCst);
        Ok(memory)
    }

    /// The call a process made that the clock does not answer.
    pub fn refusal(&self) -> Option<String> {
        if self.refused.load(Ordering::SeqCst) != 2 {
            return None;
        }
        let bytes = self.refusal.iter().map(|byte| byte.load(Ordering::SeqCst));
        let name: Vec<u8> = bytes.take_while(|byte| *byte != 0).collect();
        Some(String::from_utf8_lossy(&name).into_owned())
    }

    /// Frees the places of the threads that are not among `living`.
    pub fn forget_all_but(&self, living: impl Fn(i32) -> bool) {
        for waiter in &self.waiters {
            let tid = waiter.tid.load(Ordering::SeqCst);
            if tid != 0 && !living(tid) {
                waiter.state.store(IDLE, Ordering::SeqCst);
                waiter.tid.store(0, Ordering::SeqCst);
            }
        }
    }

    /// Moves the clock to the earliest deadline, unless it is past it, and says whose wait it ends:
    /// one thread's, the first of its place among those of one deadline.
    pub fn move_to_next(&self) -> Option<i32> {
        let armed = |waiter: &&Waiter| waiter.state.load(Ordering::SeqCst) == ARMED;
        let waiting = self.waiters.iter().filter(armed);
        let next = waiting.min_by_key(|waiter| waiter.deadline.load(Ordering::SeqCst))?;
        let deadline = next.deadline.load(Ordering::SeqCst);
        self.now.fetch_max(deadline, Ordering::SeqCst);
        next.state.store(DUE, Ordering::SeqCst);
        Some(next.tid.load(Ordering::SeqCst))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory(waits: &[(i32, u32, i64)]) -> Box<Memory> {
        let waiter = |at: usize| {
            let (tid, state, deadline) = waits.get(at).copied().unwrap_or_default();
            Waiter {
                tid: tid.into(),
                state: state.into(),
                deadline: deadline.into(),
            }
        };
        Box::new(Memory {
            now: 100.into(),
            wall: 0.into(),
            refused: 0.into(),
            refusal: std::array::from_fn(|_| 0.into()),
            waiters: std::array::from_fn(waiter),
        })
    }

    fn now(of: &Memory) -> i64 {
        of.now.load(Ordering::SeqCst)
    }

    /// Turned red by a clock that ends two waits at once, or passes over the one in the first place.
    #[test]
    fn the_earliest_deadlines_wait_ends_and_then_the_next() {
        let of = memory(&[
            (7, ARMED, 300),
            (8, ARMED, 200),
            (9, IDLE, 150),
            (6, ARMED, 200),
        ]);
        assert_eq!((of.move_to_next(), now(&of)), (Some(8), 200));
        assert_eq!((of.move_to_next(), now(&of)), (Some(6), 200));
        assert_eq!((of.move_to_next(), now(&of)), (Some(7), 300));
        assert_eq!((of.move_to_next(), now(&of)), (None, 300));
    }

    /// Turned red by a clock that takes a deadline before now as its time.
    #[test]
    fn the_clock_never_goes_back() {
        let of = memory(&[(7, ARMED, 40)]);
        assert_eq!((of.move_to_next(), now(&of)), (Some(7), 100));
    }

    /// Turned red by a place kept for a thread that is gone, whose deadline the clock would go to.
    #[test]
    fn a_thread_that_is_gone_waits_for_nothing() {
        let of = memory(&[(7, ARMED, 200), (8, ARMED, 300)]);
        of.forget_all_but(|tid| tid == 8);
        assert_eq!((of.move_to_next(), now(&of)), (Some(8), 300));
    }

    #[test]
    fn a_refusal_is_said_once_its_name_is_written() {
        let of = memory(&[]);
        of.refused.store(1, Ordering::SeqCst);
        assert_eq!(of.refusal(), None);
        for (byte, of) in b"alarm".iter().zip(&of.refusal) {
            of.store(*byte, Ordering::SeqCst);
        }
        of.refused.store(2, Ordering::SeqCst);
        assert_eq!(of.refusal().as_deref(), Some("alarm"));
    }
}
