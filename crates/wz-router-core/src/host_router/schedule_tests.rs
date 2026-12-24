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

/// Each hold of the family is of its kind, under every schedule of the two threads that ask: a
/// read, however it is taken, lets another thread's read in and holds its write off; a write holds
/// a read off until it is let go of, and the read sees what it left; a held mutex reads as held
/// and is not taken by a take that does not wait. Turned red by a read that takes the lock alone,
/// a write that shares it, or a mutex answered for as free while it is held.
#[test]
fn each_hold_of_the_family_is_of_its_kind() {
    type Host = HostRouter;
    // The model's clock moves once every other thread waits or has ended.
    let others_wait = || wz_host_sync::sleep_ms(1);
    check(move || {
        let lock = Host::rw_lock(5u32);
        for queued in [false, true] {
            let held = if queued {
                Host::read_behind_a_writer_waiting(&lock, Duration::ZERO)
            } else {
                Host::read_guard(&lock)
            };
            let before = *held;
            scope(|threads| {
                let read = threads.spawn(|| Host::read(&lock, |value| *value));
                assert_eq!(read.join(), before, "a read is let in beside a read");
                threads.spawn(|| Host::write(&lock, |value| *value += 1));
                others_wait();
                assert_eq!(*held, before, "a write is not");
                drop(held);
            });
        }
        let mut held = Host::write_guard(&lock);
        scope(|threads| {
            let read = threads.spawn(|| *Host::read_guard(&lock));
            others_wait();
            *held *= 3;
            drop(held);
            assert_eq!(read.join(), 21, "a read waits for the write before it");
        });
    });

    let mutex = <Host as RouterLocks>::mutex(1u64);
    assert!(!Host::is_held(&mutex), "CONTROL: no one holds it");
    let mut held = Host::guard(&mutex);
    *held += 1;
    assert!(Host::is_held(&mutex));
    assert_eq!(Host::try_with(&mutex, |value| *value), None);
    drop(held);
    assert_eq!(Host::try_with(&mutex, |value| *value), Some(2));
    assert_eq!(Host::with(&mutex, |value| *value), 2);
}
