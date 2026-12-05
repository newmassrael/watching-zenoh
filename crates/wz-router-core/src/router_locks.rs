// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The locks a router's forwarder keeps its state under, named by the engine that runs it.
//!
//! A [`RwLockFamily`] answers a closure, which is all a plane of the session needs and all a
//! kernel's lock can give. The forwarder needs more of its engine's locks, and this family is where
//! that more is asked: a guard it holds across several statements, a lock it makes by value in the
//! state it builds (so a router family's locks move freely, which a host's do; no MCU image builds
//! a router), a take that does not wait, and the questions the engine's own lock answers for a
//! router under load: a read that lets a writer that has waited too long in first, and what a
//! report of a stopped thread says about the lock it may be stopped on.

use core::fmt;
use core::ops::{Deref, DerefMut};
use core::time::Duration;

use wz_session_core::plane_lock::RwLockFamily;

/// The locks of an engine that runs a router's forwarder.
pub trait RouterLocks: RwLockFamily {
    /// The mutex held, for as long as it lives.
    type Guard<'a, T: 'a>: DerefMut<Target = T>;

    /// The reader-writer lock held to read, for as long as it lives.
    type ReadGuard<'a, T: 'a>: Deref<Target = T>;

    /// The reader-writer lock held to write, for as long as it lives.
    type WriteGuard<'a, T: 'a>: DerefMut<Target = T>;

    /// How a reader-writer lock is held at one moment, as a report says it.
    type Contention: fmt::Display;

    /// A mutex over `value`, made where it is returned and moved from there.
    fn mutex<T>(value: T) -> Self::Lock<T>;

    /// A reader-writer lock over `value`, made where it is returned and moved from there.
    fn rw_lock<T>(value: T) -> Self::RwLock<T>;

    /// The mutex, held until the guard is dropped; waits for it.
    fn guard<'a, T: 'a>(lock: &'a Self::Lock<T>) -> Self::Guard<'a, T>;

    /// `f` on the value under `lock` if no one holds it; `None` when someone does.
    fn try_with<T, R>(lock: &Self::Lock<T>, f: impl FnOnce(&mut T) -> R) -> Option<R>;

    /// Whether some thread holds `lock` now: a reading for a report, never for a decision.
    fn is_held<T>(lock: &Self::Lock<T>) -> bool;

    /// The reader-writer lock held to read until the guard is dropped. Any number of readers hold it
    /// at once, and a thread that holds it to read may take it to read again.
    fn read_guard<'a, T: 'a>(lock: &'a Self::RwLock<T>) -> Self::ReadGuard<'a, T>;

    /// The reader-writer lock held to write until the guard is dropped.
    fn write_guard<'a, T: 'a>(lock: &'a Self::RwLock<T>) -> Self::WriteGuard<'a, T>;

    /// The reader-writer lock held to read, as [`read_guard`](Self::read_guard) holds it, unless a
    /// writer has waited `longer_than` already: then this reader queues behind it. For a thread
    /// that takes the lock over and over and holds no guard of it when it does; never for one that
    /// does.
    fn read_behind_a_writer_waiting<'a, T: 'a>(
        lock: &'a Self::RwLock<T>,
        longer_than: Duration,
    ) -> Self::ReadGuard<'a, T>;

    /// How `lock` is held and how long its oldest writer has waited, read without taking it.
    fn contention<T>(lock: &Self::RwLock<T>) -> Self::Contention;
}
