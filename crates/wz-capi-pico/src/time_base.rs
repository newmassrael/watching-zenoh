// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_time_base_*` and `zext_config_set_time_base`: a time base the program supplies, which
//! the timers of a session opened from a config naming it run on in place of the system's
//! monotonic clock.
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h`, and part
//! of the unstable surface: the `time-base` capability implies `unstable-api`.
//!
//! A program that runs its sessions on a time of its own (a network simulator's, paused, or
//! faster or slower than the wall clock) hands the library a read of that time. A session opened
//! from a config given the time base times its lease, its keep-alive, its handshake and its other
//! deadlines by it, so a deadline passes when the program's time passes it, however long the wall
//! clock has run. The time base is `wz_node_time::time_base`'s, the same for either engine; this
//! file is the pico ABI's names, result codes and ownership around it.
//!
//! # Telling the library the time moved
//!
//! The cooperative engine reads the time at each step the program has it take (`zp_read`,
//! `zp_spin_once`, a pass of the read task), so a deadline the program's time has passed is acted
//! on at the next step. The tokio engine waits for its deadlines on threads of its own, and such a
//! wait ends only when the program says its time has moved (`zext_time_base_advanced`). A
//! program calls it each time its time moves on, whichever engine the build has.
//!
//! # Who owns the time base
//!
//! As with a transport the program supplies: the program makes it (`zext_time_base_new`) and
//! holds it, a config given it holds a reference, and so does a session opened from that config,
//! for as long as it runs. The program's `drop(context)` runs once, when the last of them goes.

use core::ffi::c_void;

use wz_node_time::time_base::TimeBaseHold;

use crate::abi::z_loaned_config_t;
use crate::config::ConfigState;
use crate::ffi::{guard_val, guarded};
use crate::prelude::Box;
use crate::result::{ZResult, Z_ERR_NULL, Z_OK};

/// The program's read of its time: nanoseconds since an epoch of its choosing.
pub type zext_time_base_now_fn = wz_node_time::time_base::NowFn;

/// The program's `drop(context)`, run once when the time base is gone.
pub type zext_time_base_drop_fn = wz_node_time::time_base::DropFn;

/// The calls the program supplies. `now_ns` is required; `drop` may be NULL. `struct_size` is the
/// program's `sizeof` of the struct (`crate::sized`): a call added later lies past the base, and a
/// program's table that ends before it has it as NULL.
#[repr(C)]
pub struct zext_time_base_t {
    pub struct_size: usize,
    pub context: *mut c_void,
    pub now_ns: Option<zext_time_base_now_fn>,
    pub drop: Option<zext_time_base_drop_fn>,
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and every field's zero is its absent value (a null
// context, a NULL call).
unsafe impl crate::sized_in::SizedIn for zext_time_base_t {
    /// The table up to its required call, `now_ns`: `drop` may be absent.
    const BASE: usize = core::mem::offset_of!(zext_time_base_t, drop);
}

/// An owned time base: the handle in its one word, null for the gravestone.
#[repr(C)]
pub struct zext_owned_time_base_t {
    pub(crate) handle: *mut c_void,
}

/// A loaned time base: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct zext_loaned_time_base_t {
    pub(crate) handle: *mut c_void,
}

/// A moved time base (pico's `z_moved_*_t` shape).
#[repr(C)]
pub struct zext_moved_time_base_t {
    pub(crate) _this: zext_owned_time_base_t,
}

impl zext_owned_time_base_t {
    fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
        }
    }
}

/// The hold behind a loan, or `None` for a null loan or a gravestone.
///
/// # Safety
/// `this_` is null or a loan of a live owned time base.
unsafe fn hold_of<'a>(this_: *const zext_loaned_time_base_t) -> Option<&'a TimeBaseHold> {
    if this_.is_null() || (*this_).handle.is_null() {
        return None;
    }
    Some(&*((*this_).handle as *const TimeBaseHold))
}

/// A time base over the program's calls in `time_base`, which are copied no further than its
/// `struct_size` (`crate::sized_in::read_in`). `this_` holds the gravestone on every error.
///
/// Z_OK; Z_ERR_NULL for a NULL `this_` or `time_base`, or a NULL `now_ns`; Z_EINVAL for a
/// `struct_size` short of `now_ns`; ZEXT_ERR_UNSUPPORTED for one past this build's table with a
/// call set this build does not have.
///
/// # Safety
/// `this_` is writable; `time_base` is null or holds `struct_size` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_time_base_new(
    this_: *mut zext_owned_time_base_t,
    time_base: *const zext_time_base_t,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        *this_ = zext_owned_time_base_t::null_value();
        let calls = match crate::sized_in::read_in(time_base) {
            Ok(calls) => calls,
            Err(code) => return code,
        };
        let Some(now_ns) = calls.now_ns else {
            return Z_ERR_NULL;
        };
        // The program's drop runs when the last hold goes: the program's, a config's or a
        // session's.
        let hold = Box::new(wz_node_time::time_base::over_calls(
            calls.context,
            now_ns,
            calls.drop,
        ));
        *this_ = zext_owned_time_base_t {
            handle: Box::into_raw(hold) as *mut c_void,
        };
        Z_OK
    })
}

/// The session opened from `config` times its deadlines by `time_base`. A second call replaces
/// the first. The config holds a reference: the program may drop its own time base after this.
///
/// Z_OK; Z_ERR_NULL for a NULL config, a NULL time base or a gravestone.
///
/// # Safety
/// `config` is null or a loaned config; `time_base` is null or a loan of a live time base.
#[no_mangle]
pub unsafe extern "C" fn zext_config_set_time_base(
    config: *mut z_loaned_config_t,
    time_base: *const zext_loaned_time_base_t,
) -> ZResult {
    guarded(|| {
        if config.is_null() || (*config).handle.is_null() {
            return Z_ERR_NULL;
        }
        let Some(hold) = hold_of(time_base) else {
            return Z_ERR_NULL;
        };
        let state = &mut *((*config).handle as *mut ConfigState);
        state.time_base = Some(hold.clone());
        Z_OK
    })
}

/// The program's time has moved on: every wait of a session on `time_base` whose time has come by
/// the program's reading now ends.
///
/// Z_OK; Z_ERR_NULL for a NULL time base or a gravestone.
///
/// # Safety
/// `time_base` is null or a loan of a live time base.
#[no_mangle]
pub unsafe extern "C" fn zext_time_base_advanced(
    time_base: *const zext_loaned_time_base_t,
) -> ZResult {
    guarded(|| {
        let Some(hold) = hold_of(time_base) else {
            return Z_ERR_NULL;
        };
        hold.advanced();
        Z_OK
    })
}

/// The loan of a time base: a cast.
///
/// # Safety
/// `this_` is null or an owned time base.
#[no_mangle]
pub unsafe extern "C" fn zext_time_base_loan(
    this_: *const zext_owned_time_base_t,
) -> *const zext_loaned_time_base_t {
    this_.cast::<zext_loaned_time_base_t>()
}

/// The moved form of a time base, for `zext_time_base_drop`: a cast, which nulls nothing.
///
/// # Safety
/// `this_` is null or an owned time base.
#[no_mangle]
pub unsafe extern "C" fn zext_time_base_move(
    this_: *mut zext_owned_time_base_t,
) -> *mut zext_moved_time_base_t {
    this_.cast::<zext_moved_time_base_t>()
}

/// Release the program's reference and leave the gravestone. The configs and sessions that hold
/// the time base keep it; the program's `drop(context)` runs when the last of them goes. A second
/// drop, and a drop of the gravestone, do nothing.
///
/// # Safety
/// `this_` is null or a moved time base.
#[no_mangle]
pub unsafe extern "C" fn zext_time_base_drop(this_: *mut zext_moved_time_base_t) {
    let _ = guarded(|| {
        if this_.is_null() {
            return Z_OK;
        }
        let handle = (*this_)._this.handle;
        (*this_)._this = zext_owned_time_base_t::null_value();
        if !handle.is_null() {
            drop(Box::from_raw(handle as *mut TimeBaseHold));
        }
        Z_OK
    });
}

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_time_base_null(this_: *mut zext_owned_time_base_t) {
    if !this_.is_null() {
        *this_ = zext_owned_time_base_t::null_value();
    }
}

/// Whether the slot holds a time base.
///
/// # Safety
/// `this_` is null or an owned time base.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_time_base_check(
    this_: *const zext_owned_time_base_t,
) -> bool {
    guard_val(|| !this_.is_null() && !(*this_).handle.is_null())
}

/// Another hold of the time base `time_base` lends, written to `out`: the extension interface's
/// `zext_interface_time_base_hold`, for a door of the additional features that reads the time
/// for as long as it lives. `out` holds the gravestone on every error.
///
/// # Safety
/// `time_base` is null or a loan of a live time base; `out` is null or writable.
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "e2e-supervision",
    feature = "instance-key",
    feature = "message-catalog",
    feature = "replay-cache"
))]
pub(crate) unsafe fn hold_into(
    time_base: *const zext_loaned_time_base_t,
    out: *mut zext_owned_time_base_t,
) -> ZResult {
    if out.is_null() {
        return Z_ERR_NULL;
    }
    *out = zext_owned_time_base_t::null_value();
    let Some(hold) = hold_of(time_base) else {
        return Z_ERR_NULL;
    };
    *out = zext_owned_time_base_t {
        handle: Box::into_raw(Box::new(hold.clone())) as *mut c_void,
    };
    Z_OK
}

/// The time of `time_base` in wrapping 32-bit milliseconds, written to `out`: the extension
/// interface's `zext_interface_time_base_now_ms32`, the form a door that keeps its deadlines in
/// 32 bits reads, derived here so that every reader of one time base judges one time.
///
/// # Safety
/// `time_base` is null or a loan of a live time base; `out` is null or writable.
#[cfg(any(
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "e2e-supervision",
    feature = "instance-key",
    feature = "message-catalog",
    feature = "replay-cache"
))]
pub(crate) unsafe fn now_ms32_into(
    time_base: *const zext_loaned_time_base_t,
    out: *mut u32,
) -> ZResult {
    if out.is_null() {
        return Z_ERR_NULL;
    }
    let Some(hold) = hold_of(time_base) else {
        return Z_ERR_NULL;
    };
    *out = hold.now_ms32();
    Z_OK
}

/// The clock a session of the cooperative engine runs on: the host's, or the time base the
/// program supplies. Every timer of the engine reads it (its runtime's timer queue, its sessions'
/// deadlines, its own handshake, redial and get deadlines).
///
/// A copy, holding no time base: every generic body of the engine copies and drops its clock,
/// and a hold's count and its last drop would be linked into each of them. A session on a time
/// base holds it through the room its word is watched from ([`clock_moves`]), which its engine
/// keeps for as long as it runs; the clock reads past every deadline once no hold remains.
#[cfg(not(feature = "engine-tokio"))]
#[derive(Clone, Copy)]
pub(crate) enum SessionClock {
    Host(crate::coop_host::Clock),
    Program(wz_node_time::time_base::TimeBaseRef),
}

#[cfg(not(feature = "engine-tokio"))]
impl wz_capi_coop::ClockSource for SessionClock {
    // One body for every read: inlined, the match is linked into each timer of the engine.
    #[inline(never)]
    fn now_us(&self) -> u64 {
        match self {
            Self::Host(clock) => wz_capi_coop::ClockSource::now_us(clock),
            Self::Program(time_base) => time_base.now_ns() / 1_000,
        }
    }
}

/// The clock of a cooperative session the config gave `time_base`, or the host's when it gave
/// none. It reads the time base while a hold of it remains ([`SessionClock`]).
#[cfg(not(feature = "engine-tokio"))]
pub(crate) fn session_clock(time_base: Option<&TimeBaseHold>) -> SessionClock {
    match time_base {
        Some(time_base) => SessionClock::Program(time_base.time()),
        None => SessionClock::Host(crate::coop_host::clock()),
    }
}

/// The program's word, as the cooperative engine's reads wait on it: the room the session set
/// aside in its time base when it opened, and the one watch of it that wakes the wake the session's
/// reads wait on beside their links.
#[cfg(not(feature = "engine-tokio"))]
struct TimeBaseMoves {
    watch: wz_platform::sync::Lock<Option<wz_node_time::time_base::MoveWatch>>,
    /// The slot of the watch, and the session's hold of its time base, which its clock reads.
    room: wz_node_time::time_base::TimeBaseRoom,
}

#[cfg(not(feature = "engine-tokio"))]
impl wz_capi_coop::ClockMoves for TimeBaseMoves {
    fn watch(&self, waker: core::task::Waker) {
        // The watch this takes the place of goes first, so the room's one slot is free for this
        // one, and after the lock: its drop takes the time base's.
        let earlier = self.watch.with(Option::take);
        drop(earlier);
        // A watch the room has no slot for is counted by the time base; the session's reads then
        // end at their bound and read the clock again, as on a clock that moves by itself.
        let watch = self.room.watch(waker).ok();
        let displaced = self.watch.with(|held| core::mem::replace(held, watch));
        drop(displaced);
    }
}

/// The sleep of its time base that the opens of a cooperative session over the program's
/// transport wait on: one wait, in the slot the session set aside in the time base when it opened,
/// armed again in this one place by each open, so an open after the session's (a dial again, a
/// group joined again) takes no memory.
#[cfg(all(feature = "app-transport", not(feature = "engine-tokio")))]
struct TimeBaseOpenSleep {
    /// The armed wait, none between two opens. Declared before `room`, so that it leaves the time
    /// base before the room gives its slot back.
    sleep: wz_platform::sync::Lock<Option<wz_node_time::time_base::ProgramSleep>>,
    room: wz_node_time::time_base::TimeBaseRoom,
    time: wz_node_time::time_base::TimeBaseRef,
}

#[cfg(all(feature = "app-transport", not(feature = "engine-tokio")))]
impl wz_capi_coop::app_link::OpenSleep for TimeBaseOpenSleep {
    fn arm(&self, ms: u64) {
        let deadline_ns = self
            .time
            .now_ns()
            .saturating_add(ms.saturating_mul(1_000_000));
        let armed = self.room.sleep_until(deadline_ns);
        // The wait this takes the place of goes after the lock: its drop takes the time base's.
        let earlier = self.sleep.with(|sleep| sleep.replace(armed));
        drop(earlier);
    }

    fn poll_armed(&self, cx: &mut core::task::Context<'_>) -> core::task::Poll<()> {
        // Polled out of its place and put back, so that the time base's lock, which a poll takes,
        // is never taken under this one.
        let Some(mut sleep) = self.sleep.with(Option::take) else {
            return core::task::Poll::Ready(());
        };
        let polled = core::future::Future::poll(core::pin::Pin::new(&mut sleep), cx);
        let displaced = self.sleep.with(|place| place.replace(sleep));
        drop(displaced);
        polled
    }

    fn disarm(&self) {
        let armed = self.sleep.with(Option::take);
        drop(armed);
    }
}

/// What bounds an open over the program's transport for a cooperative session on `time_base`: the
/// one sleep of it its opens arm, for a session on one; none for one on the host's clock, whose
/// open waits the wall clock's bound.
///
/// The slot of that sleep is set aside in the time base here, at the open, as the watch of
/// [`clock_moves`] is; `NoMemory` when the heap refuses it, which refuses the open.
#[cfg(all(feature = "app-transport", not(feature = "engine-tokio")))]
pub(crate) fn open_bound(
    time_base: Option<&TimeBaseHold>,
) -> Result<Option<wz_capi_coop::app_link::OpenBound>, wz_node_time::time_base::RoomRefused> {
    let Some(time_base) = time_base else {
        return Ok(None);
    };
    let bound: wz_capi_coop::app_link::OpenBound = alloc::sync::Arc::new(TimeBaseOpenSleep {
        sleep: wz_platform::sync::Lock::new(None),
        room: time_base.reserve(1, 0)?,
        time: time_base.time(),
    });
    Ok(Some(bound))
}

/// What tells a read of a cooperative session on `time_base` that its clock moved on: the
/// program's word, for a session on a time base; none for one on the host's clock, which moves by
/// itself. The room the word is watched from is the session's hold of its time base.
///
/// The one watch the open makes of it (`wz_capi_coop::ClockMoves::watch`) is set aside in the
/// time base here, at the open, so no word of the program's after it takes memory; `NoMemory` when
/// the heap refuses that room, which refuses the open.
#[cfg(not(feature = "engine-tokio"))]
pub(crate) fn clock_moves(
    time_base: Option<&TimeBaseHold>,
) -> Result<
    Option<alloc::sync::Arc<dyn wz_capi_coop::ClockMoves>>,
    wz_node_time::time_base::RoomRefused,
> {
    let Some(time_base) = time_base else {
        return Ok(None);
    };
    let moves: alloc::sync::Arc<dyn wz_capi_coop::ClockMoves> =
        alloc::sync::Arc::new(TimeBaseMoves {
            watch: wz_platform::sync::Lock::new(None),
            room: time_base.reserve(0, 1)?,
        });
    Ok(Some(moves))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    use crate::abi::z_owned_config_t;
    use crate::config::{z_config_default, z_config_drop, z_config_loan_mut, z_config_move};

    /// The program's time and how often its drop ran: the context the test's calls read.
    #[derive(Default)]
    struct Program {
        now_ns: AtomicU64,
        drops: AtomicUsize,
    }

    unsafe extern "C" fn read(context: *mut c_void) -> u64 {
        (*(context as *const Program)).now_ns.load(Ordering::SeqCst)
    }

    unsafe extern "C" fn dropped(context: *mut c_void) {
        (*(context as *const Program))
            .drops
            .fetch_add(1, Ordering::SeqCst);
    }

    fn calls(program: &Program) -> zext_time_base_t {
        zext_time_base_t {
            struct_size: core::mem::size_of::<zext_time_base_t>(),
            context: program as *const Program as *mut c_void,
            now_ns: Some(read),
            drop: Some(dropped),
        }
    }

    fn null_time_base() -> zext_owned_time_base_t {
        zext_owned_time_base_t::null_value()
    }

    /// The program's table is read no further than its `struct_size`: this build's table whole, a
    /// table that ends after `now_ns` in a buffer exactly that long (its `drop` then absent, so
    /// not run), a table longer than this build's with its tail zero, each made a time base; a
    /// size short of `now_ns` and 0 refused with `Z_EINVAL`, a longer table with a byte set past
    /// this build's refused with `ZEXT_ERR_UNSUPPORTED`, each leaving the gravestone. Turned red
    /// by a door that reads the whole table whatever its size, or skips the tail's check.
    #[test]
    fn the_table_is_read_no_further_than_its_size() {
        let program = Program::default();
        let mut made = 0;
        crate::sized_in::the_size_rule_holds(&calls(&program), Z_OK, |at| {
            let mut time_base = null_time_base();
            // SAFETY: `time_base` is writable and `at` holds its `struct_size` bytes.
            let code = unsafe { zext_time_base_new(&mut time_base, at) };
            // SAFETY: `time_base` is a live slot.
            let live = unsafe { zext_internal_time_base_check(&time_base) };
            assert_eq!(live, code == Z_OK);
            if live {
                made += 1;
                // SAFETY: a live time base, dropped once.
                unsafe { zext_time_base_drop(zext_time_base_move(&mut time_base)) };
            }
            code
        });
        assert_eq!(made, 3, "the whole, the base and the zero-tailed tables");
        assert_eq!(
            program.drops.load(Ordering::SeqCst),
            2,
            "a table of the base has no drop to run"
        );
    }

    #[test]
    fn a_null_slot_calls_or_read_is_refused_with_the_gravestone_left() {
        let program = Program::default();
        unsafe {
            assert_eq!(
                zext_time_base_new(core::ptr::null_mut(), &calls(&program)),
                Z_ERR_NULL
            );
            // A slot that holds something, so that the gravestone is seen to be written.
            let mut time_base = zext_owned_time_base_t {
                handle: core::ptr::NonNull::dangling().as_ptr(),
            };
            assert_eq!(
                zext_time_base_new(&mut time_base, core::ptr::null()),
                Z_ERR_NULL
            );
            assert!(!zext_internal_time_base_check(&time_base));
            let no_read = zext_time_base_t {
                struct_size: core::mem::size_of::<zext_time_base_t>(),
                now_ns: None,
                ..calls(&program)
            };
            assert_eq!(zext_time_base_new(&mut time_base, &no_read), Z_ERR_NULL);
            assert!(!zext_internal_time_base_check(&time_base));
        }
        assert_eq!(program.drops.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_config_and_an_advance_refuse_a_null_or_a_gravestone() {
        let gravestone = null_time_base();
        unsafe {
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_eq!(
                zext_config_set_time_base(z_config_loan_mut(&mut config), core::ptr::null()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_config_set_time_base(
                    z_config_loan_mut(&mut config),
                    zext_time_base_loan(&gravestone)
                ),
                Z_ERR_NULL
            );
            assert!((*(config.handle as *const ConfigState)).time_base.is_none());
            z_config_drop(z_config_move(&mut config));
            assert_eq!(zext_time_base_advanced(core::ptr::null()), Z_ERR_NULL);
            assert_eq!(
                zext_time_base_advanced(zext_time_base_loan(&gravestone)),
                Z_ERR_NULL
            );
        }
    }

    #[test]
    fn the_programs_drop_runs_once_when_the_last_holder_goes() {
        let program = Program::default();
        unsafe {
            let mut time_base = null_time_base();
            assert_eq!(zext_time_base_new(&mut time_base, &calls(&program)), Z_OK);
            assert!(zext_internal_time_base_check(&time_base));
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_eq!(
                zext_config_set_time_base(
                    z_config_loan_mut(&mut config),
                    zext_time_base_loan(&time_base)
                ),
                Z_OK
            );
            program.now_ns.store(42, Ordering::SeqCst);
            let held = (*(config.handle as *const ConfigState))
                .time_base
                .as_ref()
                .expect("the config holds the time base");
            assert_eq!(
                held.now_ns(),
                42,
                "the config's reference reads the program"
            );

            zext_time_base_drop(zext_time_base_move(&mut time_base));
            assert!(!zext_internal_time_base_check(&time_base));
            assert_eq!(
                program.drops.load(Ordering::SeqCst),
                0,
                "the config still holds it"
            );
            zext_time_base_drop(zext_time_base_move(&mut time_base));

            z_config_drop(z_config_move(&mut config));
            assert_eq!(program.drops.load(Ordering::SeqCst), 1);
        }
    }

    /// A session that listens on a port of the loopback, opened from a config given `time_base`
    /// when there is one: it opens without a peer, so the test needs no other node.
    #[cfg(feature = "peer")]
    unsafe fn listening(
        time_base: Option<&zext_owned_time_base_t>,
    ) -> crate::session::z_owned_session_t {
        use crate::config::{zp_config_insert, Z_CONFIG_LISTEN_KEY};
        let port = wz_runtime_tokio_test_support::free_port();
        let listen = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).expect("a locator");
        let mut config: z_owned_config_t = core::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut config),
                Z_CONFIG_LISTEN_KEY,
                listen.as_ptr()
            ),
            Z_OK
        );
        if let Some(time_base) = time_base {
            assert_eq!(
                zext_config_set_time_base(
                    z_config_loan_mut(&mut config),
                    zext_time_base_loan(time_base)
                ),
                Z_OK
            );
        }
        let mut session: crate::session::z_owned_session_t = core::mem::zeroed();
        assert_eq!(
            crate::session::z_open(&mut session, z_config_move(&mut config), core::ptr::null()),
            Z_OK
        );
        session
    }

    /// The engine behind `session`, whichever the build has.
    #[cfg(feature = "peer")]
    unsafe fn engine_of(session: &crate::session::z_owned_session_t) -> crate::session::EngineHold {
        let handle = crate::session::session_handle(crate::session::z_session_loan(session))
            .expect("an open session");
        crate::session::engine_held(handle).clone()
    }

    #[cfg(feature = "peer")]
    unsafe fn close(mut session: crate::session::z_owned_session_t) {
        use crate::session::{z_close, z_session_drop, z_session_loan_mut, z_session_move};
        z_close(z_session_loan_mut(&mut session), core::ptr::null());
        z_session_drop(z_session_move(&mut session));
    }

    /// A session opened from a config given a time base runs on the program's time, whichever
    /// engine the build has: the engine's clock stands still while the wall clock runs, and moves
    /// exactly as far as the program's time does.
    #[cfg(feature = "peer")]
    #[test]
    fn a_session_opened_on_a_time_base_runs_on_the_programs_time() {
        let program = Program::default();
        program.now_ns.store(5_000_000_000, Ordering::SeqCst);
        unsafe {
            let mut time_base = null_time_base();
            assert_eq!(zext_time_base_new(&mut time_base, &calls(&program)), Z_OK);
            let session = listening(Some(&time_base));
            let engine = engine_of(&session);
            let opened =
                wz_capi_port::SessionEngine::now_ms(crate::session::EngineHold::as_ref(&engine));
            std::thread::sleep(std::time::Duration::from_millis(100));
            assert_eq!(
                wz_capi_port::SessionEngine::now_ms(crate::session::EngineHold::as_ref(&engine)),
                opened,
                "the wall clock moved the session's time"
            );
            program.now_ns.fetch_add(1_500_000_000, Ordering::SeqCst);
            assert_eq!(
                zext_time_base_advanced(zext_time_base_loan(&time_base)),
                Z_OK
            );
            assert_eq!(
                wz_capi_port::SessionEngine::now_ms(crate::session::EngineHold::as_ref(&engine)),
                opened + 1_500
            );
            drop(engine);
            close(session);
            zext_time_base_drop(zext_time_base_move(&mut time_base));
        }
    }

    /// The CONTROL: a session given no time base runs on the system's clock, which the wall clock
    /// moves.
    #[cfg(feature = "peer")]
    #[test]
    fn a_session_given_no_time_base_runs_on_the_systems_clock() {
        unsafe {
            let session = listening(None);
            let engine = engine_of(&session);
            let opened =
                wz_capi_port::SessionEngine::now_ms(crate::session::EngineHold::as_ref(&engine));
            std::thread::sleep(std::time::Duration::from_millis(100));
            assert!(
                wz_capi_port::SessionEngine::now_ms(crate::session::EngineHold::as_ref(&engine))
                    >= opened + 100,
                "the system's clock did not move with the wall clock"
            );
            drop(engine);
            close(session);
        }
    }

    /// The cooperative engine's clock reads the program's time, in microseconds, with a time base,
    /// and the host's without one.
    #[cfg(not(feature = "engine-tokio"))]
    #[test]
    fn the_cooperative_sessions_clock_is_the_programs_when_it_has_a_time_base() {
        use wz_capi_coop::ClockSource;
        let program = Program::default();
        program.now_ns.store(7_000_000, Ordering::SeqCst);
        let context = &program as *const Program as *mut c_void;
        // SAFETY: `program` outlives the clock and every hold of its time base.
        let time_base = unsafe { wz_node_time::time_base::over_calls(context, read, None) };
        let clock = session_clock(Some(&time_base));
        assert_eq!(clock.now_us(), 7_000);
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(clock.now_us(), 7_000, "the wall clock moved it");
        assert!(
            matches!(clock_moves(Some(&time_base)), Ok(Some(_))),
            "a session on a time base waits for the program's word"
        );

        let host = session_clock(None);
        assert!(
            matches!(clock_moves(None), Ok(None)),
            "the host's clock moves by itself"
        );
        let before = host.now_us();
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(
            host.now_us() >= before + 20_000,
            "CONTROL: without a time base the host's clock runs"
        );
    }

    /// A cooperative session's clock holds no time base: the room its word is watched from is the
    /// session's hold of it, so the clock reads the program's time after every other hold is gone,
    /// and past every deadline once that room goes too, when the program's drop runs. CONTROL: the
    /// clock reads the program's time while the program's own hold stands. Turned red by a word
    /// whose room holds no time base, or a clock that holds one itself.
    #[cfg(not(feature = "engine-tokio"))]
    #[test]
    fn the_word_of_a_session_on_a_time_base_is_its_hold_of_it() {
        use wz_capi_coop::ClockSource;
        let program = Program::default();
        program.now_ns.store(3_000_000, Ordering::SeqCst);
        let context = &program as *const Program as *mut c_void;
        // SAFETY: `program` outlives the clock and every hold of its time base.
        let time_base =
            unsafe { wz_node_time::time_base::over_calls(context, read, Some(dropped)) };
        let clock = session_clock(Some(&time_base));
        let moves = clock_moves(Some(&time_base))
            .expect("the heap gives the room of the word")
            .expect("a session on a time base has the program's word");
        assert_eq!(clock.now_us(), 3_000, "CONTROL: the program's hold stands");

        drop(time_base);
        assert_eq!(
            clock.now_us(),
            3_000,
            "the session's word holds its time base"
        );
        assert_eq!(program.drops.load(Ordering::SeqCst), 0);

        drop(moves);
        assert_eq!(
            program.drops.load(Ordering::SeqCst),
            1,
            "the word's room was the last hold"
        );
        assert_eq!(
            clock.now_us(),
            u64::MAX / 1_000,
            "a clock no hold keeps reads past every deadline"
        );
    }

    /// The opens of a cooperative session on a time base wait on the one sleep its open set aside:
    /// armed, armed again in place of an earlier, waited out and let go of again and again, as a
    /// session that dials again does, it takes no memory and is never refused a slot. CONTROL: a
    /// sleep of the time base made for an open, as an open bound that made one each time would,
    /// takes memory. Turned red by an open bound that makes its sleep when armed, or whose sleep
    /// lies in no slot the open set aside.
    #[cfg(all(feature = "app-transport", not(feature = "engine-tokio")))]
    #[test]
    fn the_opens_of_a_session_on_a_time_base_wait_on_one_sleep_with_no_memory_taken() {
        const OPENS: usize = 16;
        const STEP_NS: u64 = 1_000_000;
        struct Woken(AtomicUsize);
        impl std::task::Wake for Woken {
            fn wake(self: std::sync::Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let program = Program::default();
        let context = &program as *const Program as *mut c_void;
        // SAFETY: `program` outlives the clock and every hold of its time base.
        let time_base = unsafe { wz_node_time::time_base::over_calls(context, read, None) };
        let bound = open_bound(Some(&time_base))
            .expect("the heap gives the slot of the sleep")
            .expect("a session on a time base bounds its opens by it");
        let woken = std::sync::Arc::new(Woken(AtomicUsize::new(0)));
        let waker = core::task::Waker::from(woken.clone());
        let mut cx = core::task::Context::from_waker(&waker);

        // One open's wait on its bound, as a dial over the program's transport waits.
        let mut one_open = || {
            bound.arm(1);
            assert!(bound.poll_armed(&mut cx).is_pending());
            // An open given up and made again before its sleep ended: armed in its place.
            bound.arm(1);
            assert!(
                bound.poll_armed(&mut cx).is_pending(),
                "the sleep waits while the program's time stands"
            );
            program.now_ns.fetch_add(STEP_NS, Ordering::SeqCst);
            time_base.advanced();
            assert!(
                bound.poll_armed(&mut cx).is_ready(),
                "the program's word ends the sleep"
            );
            bound.disarm();
        };
        // Once before counting, so what a first call makes of the thread's own is not counted.
        one_open();
        let made = crate::test_heap::allocations(|| {
            for _ in 0..OPENS {
                one_open();
            }
        });
        assert_eq!(
            made, 0,
            "an open's sleep after the session's open took memory"
        );
        assert_eq!(
            time_base.refused(),
            0,
            "the one slot the open set aside held each sleep"
        );
        assert_eq!(
            woken.0.load(Ordering::SeqCst),
            OPENS + 1,
            "each word woke the open waiting, once"
        );
        assert!(
            bound.poll_armed(&mut cx).is_ready(),
            "a sleep let go of bounds nothing"
        );

        let time = time_base.time();
        let boxed = crate::test_heap::allocations(|| {
            let mut sleep = Box::pin(time.sleep_until(u64::MAX));
            assert!(core::future::Future::poll(sleep.as_mut(), &mut cx).is_pending());
        });
        assert!(boxed > 0, "CONTROL: a sleep made for an open takes memory");
    }

    /// The word of a cooperative session on a time base wakes the one waker its engine watches
    /// with, at each word; a later watch takes the place of an earlier, which is woken no more, in
    /// the one slot the session set aside. CONTROL: before the word no waker is woken. Turned red
    /// by a word that wakes no watch, two watches kept for one session, or a later watch made
    /// before the earlier is let go, which the room refuses.
    #[cfg(not(feature = "engine-tokio"))]
    #[test]
    fn the_word_wakes_the_one_watch_a_session_on_a_time_base_keeps() {
        struct Counts(AtomicUsize);
        impl std::task::Wake for Counts {
            fn wake(self: std::sync::Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let counted = || {
            let counts = std::sync::Arc::new(Counts(AtomicUsize::new(0)));
            (counts.clone(), core::task::Waker::from(counts))
        };
        let program = Program::default();
        let context = &program as *const Program as *mut c_void;
        // SAFETY: `program` outlives the clock and every hold of its time base.
        let time_base = unsafe { wz_node_time::time_base::over_calls(context, read, None) };
        let moves = clock_moves(Some(&time_base))
            .expect("the heap gives the room of the word")
            .expect("a session on a time base has the program's word");
        let (first, first_waker) = counted();
        moves.watch(first_waker);
        assert_eq!(first.0.load(Ordering::SeqCst), 0, "CONTROL: no word yet");
        time_base.advanced();
        assert_eq!(first.0.load(Ordering::SeqCst), 1, "the word woke the watch");

        let (second, second_waker) = counted();
        moves.watch(second_waker);
        time_base.advanced();
        assert_eq!(
            first.0.load(Ordering::SeqCst),
            1,
            "the watch taken the place of was woken"
        );
        assert_eq!(second.0.load(Ordering::SeqCst), 1);
        assert_eq!(
            time_base.refused(),
            0,
            "the later watch took the slot the earlier gave back"
        );
    }
}
