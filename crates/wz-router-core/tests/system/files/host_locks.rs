// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The reader-writer lock the host's router family keeps its tables under, between threads: who
//! gets in once a writer waits.

use std::sync::mpsc;
use std::time::Duration;

use wz_host_test_support::stall::until;
use wz_router_core::host_router::HostRouter;
use wz_router_core::router_locks::RouterLocks;

/// How many threads ask behind the writer: with a read that passes a waiting writer, one of them
/// alone that asks before the lock is let go reads what was there before the write.
const READERS: usize = 8;

/// A writer that waits gets in before every reader that asks behind it, so readers that take the
/// lock over and over never keep a writer out; and a thread that holds the lock to read takes it
/// again past that writer, where a read that queued would wait for the writer and the writer for
/// it. Turned red by a `read_behind_a_writer_waiting` that passes the writer; a `read_guard` that
/// queues behind it does not end.
#[test]
fn a_waiting_writer_is_ahead_of_the_readers_behind_it_and_not_of_a_read_held_again() {
    type Host = HostRouter;
    let lock = Host::rw_lock(0u64);
    let held = Host::read_guard(&lock);
    std::thread::scope(|scope| {
        let writer = scope.spawn(|| *Host::write_guard(&lock) = 1);
        // The lock turns a read that would queue away once a writer waits.
        until("the writer to wait", || lock.try_read().is_none());
        assert_eq!(*Host::read_guard(&lock), 0, "taken again past the writer");
        let (asking, asked) = mpsc::channel();
        let readers = [(); READERS].map(|()| {
            let (asking, lock) = (asking.clone(), &lock);
            scope.spawn(move || {
                asking.send(()).expect("the test hears it");
                *Host::read_behind_a_writer_waiting(lock, Duration::ZERO)
            })
        });
        for _ in 0..READERS {
            asked.recv().expect("each reader asks");
        }
        drop(held);
        writer.join().expect("the writer");
        assert_eq!(
            readers.map(|reader| reader.join().expect("a reader")),
            [1; READERS],
            "every reader behind the writer reads what it wrote"
        );
    });
}
