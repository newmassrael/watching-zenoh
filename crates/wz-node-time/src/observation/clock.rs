// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The clock a program registers, and what it tells the library about whether that clock is
//! synchronised (the clock of the observation plane).
//!
//! A device often has a better clock than the system's, a disciplined hardware clock or a time
//! master on its bus. A program registers it as a read callback, and a timestamp is then stamped
//! with it. The rules for which source answers, and for a source that cannot say what time it is,
//! are those of [`crate::clock_registry`]; this is the C face of that registry and adds
//! none.
//!
//! The registry is the process's instruments' (`crate::instruments`), its places laid in the block
//! an ABI's first object opens them over, as many as the runtime limits say (`CLOCK_SOURCES`).
//! Every door is refused by name before that and after they are released
//! ([`ClockRefusal::NotOpen`], [`ClockRefusal::Released`]); the clocks registered go with the
//! places, and a node reads the system clock while none is registered.
//!
//! The library cannot know whether the registered clock follows a reference. The program can, so
//! it reports it ([`report`]), and a build whose `clock-quality-stamping` policy is `trusted-only`
//! stamps no data until it has said so; a program that reads the clock is given its time whatever
//! its standing.

use core::ffi::c_void;

pub use crate::clock_registry::{ClockCall, ReadContextLastFn, ReadFn};
use crate::clock_registry::{NotRegistered, ReadCallback, RegistryFull, SourceId};
use crate::instruments::{with_clocks, Closed};
pub use crate::program_closure::DropFn;

/// Why a door of the registry refused: its own, apart from the other instruments' `Refusal`, as
/// the registry lies in the block an ABI's first object opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockRefusal {
    /// Every place the runtime limits lend the registry (`CLOCK_SOURCES`) holds a clock.
    Full,
    /// A handle that names no registered clock, or an event that is none of the three.
    Invalid,
    /// No first object of an ABI has opened the process's instruments.
    NotOpen,
    /// The process's instruments were let go with the block they lay in, and no first object has
    /// opened them since.
    Released,
}

impl From<Closed> for ClockRefusal {
    fn from(closed: Closed) -> Self {
        match closed {
            Closed::NotOpen => Self::NotOpen,
            Closed::Released => Self::Released,
        }
    }
}

/// The clock follows a reference, for the first time or again after a loss.
pub const SYNC_ACQUIRED: u8 = 0;
/// The reference is gone.
pub const SYNC_LOST: u8 = 1;
/// The program's bound on running without a reference has passed.
pub const HOLDOVER_EXPIRED: u8 = 2;

/// Register a clock the library reads in place of the system clock, after those already
/// registered (the first that can say what time it is answers). The handle it returns is what
/// [`unregister`] takes. [`ClockRefusal::Full`] when the places the runtime limits lend the
/// registry (`CLOCK_SOURCES`) are all taken; [`ClockRefusal::NotOpen`] or
/// [`ClockRefusal::Released`] when there is no registry to register in.
///
/// The library takes the clock whatever it answers: `drop`, if any, runs once, after the last
/// read has returned, when the clock is unregistered or its registry let go of, or before this
/// returns when it is refused. It runs with no lock of the library held.
///
/// # Safety
/// `read` and `drop` must be safe to call with `context` from any thread, and `context` valid,
/// until `drop` has run; without one, until no read runs after the clock was let go of.
pub unsafe fn register(
    read: ClockCall,
    drop: Option<DropFn>,
    context: *mut c_void,
) -> Result<u32, ClockRefusal> {
    // SAFETY: the contract of this function is the closure's.
    let source = unsafe { ReadCallback::new(read, drop, context) };
    // The refused one is let go of here, out of the instruments: its drop may be one that lets
    // go of them, which waits for every door that is in.
    match with_clocks(|clocks| clocks.register(source))? {
        Ok(id) => Ok(id.into_raw()),
        Err(RegistryFull(_refused)) => Err(ClockRefusal::Full),
    }
}

/// Remove a clock registered earlier. [`ClockRefusal::Invalid`] for a handle that is not
/// registered, one of an opening let go among them; [`ClockRefusal::NotOpen`] or
/// [`ClockRefusal::Released`] when there is no registry.
///
/// No read of it begins after this, and none is waited for, so a clock may unregister itself from
/// inside its own: its drop runs before this returns, or as the last read of it returns.
pub fn unregister(handle: u32) -> Result<(), ClockRefusal> {
    // What was removed is let go of here, out of the instruments, as in `register`.
    match with_clocks(|clocks| clocks.unregister(SourceId::from_raw(handle)))? {
        Ok(_let_go) => Ok(()),
        Err(NotRegistered) => Err(ClockRefusal::Invalid),
    }
}

/// Tell the library whether the registered clock follows a reference: one of [`SYNC_ACQUIRED`],
/// [`SYNC_LOST`] and [`HOLDOVER_EXPIRED`]. [`ClockRefusal::Invalid`] for another value;
/// [`ClockRefusal::NotOpen`] or [`ClockRefusal::Released`] when there is no registry, whose
/// standing a next opening starts afresh. Reporting what is already so is not an error.
pub fn report(event: u8) -> Result<(), ClockRefusal> {
    with_clocks(|clocks| reported(clocks.standing(), event))?
}

fn reported(standing: &crate::standing_cell::StandingCell, event: u8) -> Result<(), ClockRefusal> {
    match event {
        SYNC_ACQUIRED => {
            standing.report_sync_acquired();
        }
        SYNC_LOST => {
            standing.report_sync_lost();
        }
        HOLDOVER_EXPIRED => {
            standing.report_holdover_expired();
        }
        _ => return Err(ClockRefusal::Invalid),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::standing_cell::StandingCell;

    unsafe extern "C" fn never_set(_: *mut c_void, _: *mut u64, _: *mut u32) -> i8 {
        -1
    }

    /// With the process's instruments not opened, as no test of this crate opens them, every door
    /// is refused by that name before it judges what it was handed. Turned red by a door that
    /// reaches a registry no opening lent places to.
    #[test]
    fn before_an_opening_every_door_is_refused_as_not_open() {
        unsafe extern "C" fn count(context: *mut c_void) {
            // SAFETY: the test's local, live until its drop has run.
            unsafe { *context.cast::<u32>() += 1 };
        }
        let mut drops = 0u32;
        // SAFETY: a read safe from any thread that reads no context, refused here.
        let registered = unsafe {
            register(
                ClockCall::ContextFirst(never_set),
                Some(count),
                (&raw mut drops).cast(),
            )
        };
        assert_eq!(registered, Err(ClockRefusal::NotOpen));
        assert_eq!(drops, 1, "a refused clock is let go of");
        assert_eq!(unregister(u32::MAX), Err(ClockRefusal::NotOpen));
        assert_eq!(report(SYNC_ACQUIRED), Err(ClockRefusal::NotOpen));
        assert_eq!(report(99), Err(ClockRefusal::NotOpen));
    }

    /// A report is one of the three events; another is invalid and moves nothing. Turned red by
    /// an event read as another.
    #[test]
    fn a_report_is_one_of_the_three_events() {
        let standing = StandingCell::new();
        assert_eq!(reported(&standing, 99), Err(ClockRefusal::Invalid));
        assert_eq!(standing.changes(), 0);
        assert_eq!(reported(&standing, SYNC_ACQUIRED), Ok(()));
        assert!(standing.is_trusted());
        assert_eq!(reported(&standing, SYNC_LOST), Ok(()));
        assert_eq!(reported(&standing, HOLDOVER_EXPIRED), Ok(()));
        assert!(!standing.is_trusted());
    }
}
