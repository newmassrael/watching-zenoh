// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What threads do to each other through the family's locks, asked of every schedule of them.

use super::*;
use crate::router_locks::LockCell;
use wz_host_sync::model::{check, scope};

/// A cell is shared by threads through the family's lock: the update of each is counted, under
/// every schedule of the two. Turned red by an update that reads and writes under two holds of
/// the lock.
#[test]
fn the_updates_of_two_threads_are_each_counted() {
    check(|| {
        let cell = LockCell::<HostRouter, u64>::new(0);
        scope(|threads| {
            threads.spawn(|| cell.update(|value| value + 1));
            cell.update(|value| value + 1);
        });
        assert_eq!(cell.get(), 2);
    });
}

/// A thread that holds a read of the family's reader-writer lock takes it again while a writer
/// waits, under every schedule of the two, and one that queues behind the writer that waits
/// ([`RouterLocks::read_behind_a_writer_waiting`]) reads what it wrote. Turned red by a
/// `read_guard` that queues behind a waiting writer (a deadlock: the writer waits for the read
/// this thread holds), or by a `read_behind_a_writer_waiting` that goes past it.
#[test]
fn a_read_is_taken_again_beside_a_waiting_writer_and_a_queued_one_after_it() {
    check(|| {
        let lock = HostRouter::<()>::rw_lock(1_u32);
        let held = HostRouter::<()>::read_guard(&lock);
        let late = scope(|threads| {
            threads.spawn(|| *HostRouter::<()>::write_guard(&lock) = 2);
            // The model's clock moves once every other thread waits: the writer does.
            wz_host_sync::sleep_ms(1);
            let again = HostRouter::<()>::read_guard(&lock);
            assert_eq!((*held, *again), (1, 1), "no write while it is read");
            let late = threads
                .spawn(|| *HostRouter::<()>::read_behind_a_writer_waiting(&lock, Duration::ZERO));
            wz_host_sync::sleep_ms(1);
            drop(held);
            drop(again);
            late.join()
        });
        assert_eq!(late, 2, "the queued read came after the writer");
    });
}
