// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_clock_source_register`, `zext_clock_source_unregister` and `zext_clock_report`: the
//! clock a program registers, and what it tells the library about whether that clock is
//! synchronised (the clock of the observation plane); and `zext_clock_get_time`, the time that
//! clock reads, with no session.
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h` (the
//! extension namespace, apart from the drop-in headers), and part of the unstable surface: a
//! build without `unstable-api` carries none of it.
//!
//! A device often has a better clock than the system's, a disciplined hardware clock or a time
//! master on its bus. A program registers it as a read callback, and `z_timestamp_new` then stamps
//! with it. What the registry does is [`wz_node_time::observation::clock`]'s, which the zenoh-c
//! ABI's doors act on too; this file is the pico ABI's names and result codes for it. The registry
//! is the process's instruments', laid in the block the first object reserves: before it, and
//! after `zext_object_pool_release` until a next first object, every door is refused by name.
//!
//! The library cannot know whether the registered clock follows a reference. The program can, so it
//! reports it (`zext_clock_report`), and a build whose `clock-quality-stamping` policy is
//! `trusted-only` stamps no data until it has said so: an advanced publisher, every sample of which
//! carries a time, refuses its put and delete until then (`Z_ERR_TIMESTAMP_GENERATION_FAILED`,
//! nothing sent). The policy is the stamper's: a program that reads the clock (`z_timestamp_new`)
//! is given its time whatever its standing.

use core::ffi::c_void;

use wz_node_time::observation::clock::{self, ClockCall, ClockRefusal};
use wz_session_core::epoch::{EpochSource, SinceEpoch};

use crate::pubsub::z_closure_drop_callback_t;
use crate::result::{
    ZResult, ZEXT_ERR_PROCESS_NOT_OPEN, ZEXT_ERR_PROCESS_RELEASED, Z_EINVAL, Z_ERR_NULL,
    Z_ERR_OVERFLOW, Z_ERR_TIMESTAMP_GENERATION_FAILED, Z_OK,
};

/// What a registered clock is read through: the time since the Unix epoch, as whole seconds and
/// the nanoseconds within the second, then the context it was registered with.
///
/// Returns `Z_OK` with both outputs written, or any other code when the clock cannot say what
/// time it is (not set, not yet synchronised, its bus silent). It is called from whichever thread
/// stamps, possibly several at once and with no lock of the library held, and must be safe to call
/// that way.
#[allow(non_camel_case_types)]
pub type zext_clock_read_fn = clock::ReadContextLastFn;

/// The event `zext_clock_report` carries.
#[allow(non_camel_case_types)]
pub type zext_clock_event_t = u8;

/// The clock follows a reference, for the first time or again after a loss.
pub const ZEXT_CLOCK_SYNC_ACQUIRED: zext_clock_event_t = clock::SYNC_ACQUIRED;
/// The reference is gone.
pub const ZEXT_CLOCK_SYNC_LOST: zext_clock_event_t = clock::SYNC_LOST;
/// The program's bound on running without a reference has passed.
pub const ZEXT_CLOCK_HOLDOVER_EXPIRED: zext_clock_event_t = clock::HOLDOVER_EXPIRED;

/// The pico code of a refusal of the clock doors.
fn code(refusal: ClockRefusal) -> ZResult {
    match refusal {
        ClockRefusal::Full => Z_ERR_OVERFLOW,
        ClockRefusal::Invalid => Z_EINVAL,
        ClockRefusal::NotOpen => ZEXT_ERR_PROCESS_NOT_OPEN,
        ClockRefusal::Released => ZEXT_ERR_PROCESS_RELEASED,
    }
}

/// Register a clock the library reads in place of the system clock, after those already
/// registered (the first that can say what time it is answers). `out_handle` receives the handle
/// `zext_clock_source_unregister` takes; it may be null.
///
/// `Z_ERR_NULL` for a null `read`; `Z_ERR_OVERFLOW` when the places the runtime limits lend the
/// registry (`CLOCK_SOURCES`) are all taken; `ZEXT_ERR_PROCESS_NOT_OPEN` before the first object,
/// `ZEXT_ERR_PROCESS_RELEASED` after the release.
///
/// The library takes `read`, `drop` and `context` as one closure, whatever it answers: `drop`,
/// which may be null, runs once with `context`, after the last read has returned. It runs when the
/// clock is unregistered, when `zext_object_pool_release` lets go of the registry, or before this
/// returns when the clock is refused, with no lock of the library held.
///
/// # Safety
/// `read` and `drop` must be safe to call with `context` from any thread, and `context` valid,
/// until `drop` has run. `out_handle` must be null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_clock_source_register(
    out_handle: *mut u32,
    read: Option<zext_clock_read_fn>,
    drop: z_closure_drop_callback_t,
    context: *mut c_void,
) -> ZResult {
    crate::ffi::guarded(|| {
        let Some(read) = read else {
            if let Some(drop) = drop {
                // SAFETY: the caller's: the closure is the library's, which lets go of it.
                unsafe { drop(context) };
            }
            return Z_ERR_NULL;
        };
        match clock::register(ClockCall::ContextLast(read), drop, context) {
            Ok(handle) => {
                if !out_handle.is_null() {
                    *out_handle = handle;
                }
                Z_OK
            }
            Err(refusal) => code(refusal),
        }
    })
}

/// Remove a clock registered earlier. `Z_EINVAL` for a handle that is not registered;
/// `ZEXT_ERR_PROCESS_NOT_OPEN` or `ZEXT_ERR_PROCESS_RELEASED` when there is no registry.
///
/// No read of it begins after this, and none is waited for: its drop runs before this returns, or,
/// where a read of it runs still, as the last of them returns. A clock may unregister itself from
/// inside its read. With no clock left registered, `z_timestamp_new` reads the system clock again; a session's stamps still
/// never go back, so while the system clock is behind the last stamp a session gave (to a program
/// or to a sample of its advanced publisher), its stamps go on from that one.
#[no_mangle]
pub extern "C" fn zext_clock_source_unregister(handle: u32) -> ZResult {
    crate::ffi::guarded(|| match clock::unregister(handle) {
        Ok(()) => Z_OK,
        Err(refusal) => code(refusal),
    })
}

/// Tell the library whether the registered clock follows a reference: one of
/// `ZEXT_CLOCK_SYNC_ACQUIRED`, `ZEXT_CLOCK_SYNC_LOST` and `ZEXT_CLOCK_HOLDOVER_EXPIRED`.
/// `Z_EINVAL` for another value; `ZEXT_ERR_PROCESS_NOT_OPEN` or `ZEXT_ERR_PROCESS_RELEASED` when
/// there is no registry. Reporting what is already so is not an error.
#[no_mangle]
pub extern "C" fn zext_clock_report(event: zext_clock_event_t) -> ZResult {
    crate::ffi::guarded(|| match clock::report(event) {
        Ok(()) => Z_OK,
        Err(refusal) => code(refusal),
    })
}

/// The time since the Unix epoch, from the clock `z_timestamp_new` reads, with no session: the
/// first registered source that can say what time it is, and the system clock when none is
/// registered (`RegisteredOrSystem`). zenoh-pico reads this time only inside its library
/// (`_z_get_time_since_epoch`) and hands it to a program only as a session's timestamp.
///
/// `Z_OK` with both written; `Z_ERR_NULL` for a null output; `Z_ERR_TIMESTAMP_GENERATION_FAILED`,
/// both left as they were, when sources are registered and none can say what time it is: the system
/// clock does not stand in for a clock the program chose. No session's last time given is applied,
/// so two reads may answer the same time, and no stamping policy, as `z_timestamp_new` applies none
/// to a program that asks for the time.
///
/// # Safety
/// `secs` and `nanos` are null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_clock_get_time(secs: *mut u64, nanos: *mut u32) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe { write_time(wz_node_time::instruments::epoch(), secs, nanos) }
    })
}

/// What `zext_clock_get_time` answers for a clock that reads as `source` does, written to `secs`
/// and `nanos` when it reads a time.
///
/// # Safety
/// As `zext_clock_get_time`.
unsafe fn write_time(source: impl EpochSource, secs: *mut u64, nanos: *mut u32) -> ZResult {
    if secs.is_null() || nanos.is_null() {
        return Z_ERR_NULL;
    }
    match source.try_since_epoch() {
        Ok(SinceEpoch {
            secs: whole,
            nanos: within,
        }) => {
            // SAFETY: the caller's: both are writable.
            unsafe {
                secs.write(whole);
                nanos.write(within);
            }
            Z_OK
        }
        Err(_) => Z_ERR_TIMESTAMP_GENERATION_FAILED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_node_time::clock_registry::RegisteredOrSystem;

    #[test]
    fn a_null_callback_is_refused() {
        unsafe extern "C" fn count_a_drop(context: *mut c_void) {
            // SAFETY: the test's local.
            unsafe { *context.cast::<u32>() += 1 };
        }
        let mut drops = 0u32;
        // SAFETY: a refused registration, whose drop counts itself in the local.
        unsafe {
            assert_eq!(
                zext_clock_source_register(
                    core::ptr::null_mut(),
                    None,
                    Some(count_a_drop),
                    (&raw mut drops).cast()
                ),
                Z_ERR_NULL
            );
        }
        assert_eq!(drops, 1, "the closure is taken, and let go of");
    }

    /// Each refusal of the registry has its code, the two states of no registry each its own
    /// name in the instruments' band. Turned red by a state answered as a handle not registered,
    /// or the two answered alike.
    #[test]
    fn each_refusal_of_the_registry_has_its_code() {
        assert_eq!(code(ClockRefusal::Full), Z_ERR_OVERFLOW);
        assert_eq!(code(ClockRefusal::Invalid), Z_EINVAL);
        assert_eq!(code(ClockRefusal::NotOpen), ZEXT_ERR_PROCESS_NOT_OPEN);
        assert_eq!(code(ClockRefusal::Released), ZEXT_ERR_PROCESS_RELEASED);
    }

    use wz_node_time::clock_registry::{ClockRegistry, ClockSlot, ReadCallback};

    unsafe extern "C" fn reads_a_set_time(
        secs: *mut u64,
        nanos: *mut u32,
        _: *mut c_void,
    ) -> ZResult {
        // SAFETY: the registry hands its own locals.
        unsafe {
            secs.write(1_800_000_000);
            nanos.write(250);
        }
        Z_OK
    }

    unsafe extern "C" fn cannot_say(_: *mut u64, _: *mut u32, _: *mut c_void) -> ZResult {
        Z_EINVAL
    }

    /// A registry of the test's own, so the process's (which other tests register into) is left
    /// alone, with `read` registered in it.
    fn registry(read: zext_clock_read_fn) -> RegisteredOrSystem {
        let slots: &'static mut [ClockSlot] =
            Box::leak(Box::new([ClockSlot::new(), ClockSlot::new()]));
        let held: &'static ClockRegistry<'static> = Box::leak(Box::new(ClockRegistry::over(slots)));
        // SAFETY: both callbacks are safe from any thread and take no context.
        let source =
            unsafe { ReadCallback::new(ClockCall::ContextLast(read), None, core::ptr::null_mut()) };
        held.register(source).expect("room for one");
        RegisteredOrSystem::over(held)
    }

    /// A registered source answers in place of the system clock (that nothing registered leaves
    /// the system's is `wz_node_time::clock_registry`'s own test). Turned red by a door that reads
    /// the system clock whatever is registered.
    #[test]
    fn a_registered_source_is_the_time() {
        let (mut secs, mut nanos) = (0u64, 0u32);
        // SAFETY: live locals.
        let code = unsafe { write_time(registry(reads_a_set_time), &mut secs, &mut nanos) };
        assert_eq!((code, secs, nanos), (Z_OK, 1_800_000_000, 250));
    }

    /// Registered sources that cannot say what time it is give no time, and the system clock does
    /// not stand in; the outputs are left as they were. Turned red by a door that falls back to the
    /// system clock, or that writes the outputs before it has a time.
    #[test]
    fn registered_sources_that_cannot_say_give_no_time() {
        let (mut secs, mut nanos) = (7u64, 9u32);
        // SAFETY: live locals.
        let code = unsafe { write_time(registry(cannot_say), &mut secs, &mut nanos) };
        assert_eq!(
            (code, secs, nanos),
            (Z_ERR_TIMESTAMP_GENERATION_FAILED, 7, 9)
        );
    }

    /// A null output is refused before any clock is read.
    #[test]
    fn a_null_output_is_refused() {
        let (mut secs, mut nanos) = (0u64, 0u32);
        // SAFETY: null or live locals.
        unsafe {
            assert_eq!(
                zext_clock_get_time(core::ptr::null_mut(), &mut nanos),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_clock_get_time(&mut secs, core::ptr::null_mut()),
                Z_ERR_NULL
            );
        }
    }
}
