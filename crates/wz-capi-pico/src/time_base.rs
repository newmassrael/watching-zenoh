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
use core::mem::ManuallyDrop;

use wz_node_time::time_base::TimeBaseHold;

use crate::abi::z_loaned_config_t;
use crate::config::ConfigState;
use crate::ffi::{guard_val, guarded};
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_OK};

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

/// The bytes of a time base's storage, which the program gives `zext_time_base_new`.
pub const ZEXT_TIME_BASE_STORAGE_SIZE: usize = wz_node_time::time_base::TIME_BASE_STORAGE_BYTES;

/// Where a time base lies: the program's, all zero when first given, and never freed while the
/// program runs; once the time base's `drop(context)` ran it may be given to `zext_time_base_new`
/// again, and to nothing else.
pub type zext_time_base_storage_t = wz_node_time::time_base::TimeBaseStorage;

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

/// The hold behind a loan, lent, or `None` for a null loan or a gravestone.
///
/// # Safety
/// `this_` is null or a loan of a live owned time base.
unsafe fn hold_of(this_: *const zext_loaned_time_base_t) -> Option<ManuallyDrop<TimeBaseHold>> {
    if this_.is_null() || (*this_).handle.is_null() {
        return None;
    }
    Some(TimeBaseHold::lent((*this_).handle))
}

/// A time base over the program's calls in `time_base`, which are copied no further than its
/// `struct_size` (`crate::sized_in::read_in`), lying in `storage`. `this_` holds the gravestone on
/// every error.
///
/// Z_OK; Z_ERR_NULL for a NULL `this_`, `storage` or `time_base`, or a NULL `now_ns`; Z_EINVAL
/// for a `struct_size` short of `now_ns`, or a `storage` whose time base a hold still has;
/// ZEXT_ERR_UNSUPPORTED for one past this build's table with a call set this build does not have.
///
/// # Safety
/// `this_` is writable; `storage` is null or a storage of the program's as
/// `zext_time_base_storage_t` states; `time_base` is null or holds `struct_size` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_time_base_new(
    this_: *mut zext_owned_time_base_t,
    storage: *mut zext_time_base_storage_t,
    time_base: *const zext_time_base_t,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        *this_ = zext_owned_time_base_t::null_value();
        if storage.is_null() {
            return Z_ERR_NULL;
        }
        let calls = match crate::sized_in::read_in(time_base) {
            Ok(calls) => calls,
            Err(code) => return code,
        };
        let Some(now_ns) = calls.now_ns else {
            return Z_ERR_NULL;
        };
        // The program's drop runs when the last hold goes: the program's, a config's or a
        // session's.
        let Some(hold) =
            wz_node_time::time_base::over_calls(&*storage, calls.context, now_ns, calls.drop)
        else {
            return Z_EINVAL;
        };
        *this_ = zext_owned_time_base_t {
            handle: hold.into_raw(),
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
        state.time_base = Some(TimeBaseHold::clone(&hold));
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
    crate::abi::owned_row!(drop zext_owned_time_base_t, zext_time_base_drop);
    crate::abi::obj_drop(this_.cast(), <zext_owned_time_base_t>::facts());
}

/// Let go of the time base a live handle holds.
///
/// # Safety
/// `handle` is a live handle of the type, let go of once.
unsafe fn free_time_base(handle: *mut c_void) {
    drop(TimeBaseHold::from_raw(handle));
}

crate::abi::impl_type_facts!(
    zext_owned_time_base_t,
    Some(free_time_base as unsafe fn(*mut c_void))
);

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_time_base_null(this_: *mut zext_owned_time_base_t) {
    crate::abi::owned_row!(null zext_owned_time_base_t, zext_internal_time_base_null);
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
    crate::abi::owned_row!(check zext_owned_time_base_t, zext_internal_time_base_check);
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
    feature = "replay-cache",
    feature = "transfer-endpoint"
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
        handle: TimeBaseHold::clone(&hold).into_raw(),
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
    feature = "replay-cache",
    feature = "transfer-endpoint"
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

/// The time of `time_base` in whole milliseconds kept in 64 bits, written to `out`: the extension
/// interface's `zext_interface_time_base_now_ms64`, derived here as the 32-bit reading is.
///
/// # Safety
/// `time_base` is null or a loan of a live time base; `out` is null or writable.
#[cfg(feature = "transfer-endpoint")]
pub(crate) unsafe fn now_ms64_into(
    time_base: *const zext_loaned_time_base_t,
    out: *mut u64,
) -> ZResult {
    if out.is_null() {
        return Z_ERR_NULL;
    }
    let Some(hold) = hold_of(time_base) else {
        return Z_ERR_NULL;
    };
    *out = hold.now_ns() / 1_000_000;
    Z_OK
}

/// The clock a session of the cooperative engine runs on: the host's, or the time base the
/// program supplies (`wz_capi_coop::time_base`, which every C ABI over the engine shares).
pub(crate) type SessionClock = wz_capi_coop::time_base::TimeBaseClock<crate::coop_host::Clock>;

/// The clock of a cooperative session the config gave `time_base`, or the host's when it gave
/// none.
///
/// # Safety
///
/// As `TimeBaseClock::of`.
pub(crate) unsafe fn session_clock(time_base: Option<&TimeBaseHold>) -> SessionClock {
    // SAFETY: the caller's.
    unsafe { SessionClock::of(time_base, crate::coop_host::clock()) }
}

/// What tells a read of a cooperative session on a time base that its clock moved on.
pub(crate) use wz_capi_coop::time_base::clock_moves;

/// The clock the links over the program's transport of a cooperative session on a time base count
/// their waits on: the engine's, which every C ABI over it opens such a session with.
#[cfg(feature = "app-transport")]
pub(crate) use wz_capi_coop::time_base::link_clock;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prelude::Box;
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

    /// Storage of the test's own, which no other test gives.
    fn storage() -> *mut zext_time_base_storage_t {
        Box::leak(Box::new(zext_time_base_storage_t::new()))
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
        // Each time base made is dropped before the next is, so one storage serves them in turn.
        let storage = storage();
        crate::sized_in::the_size_rule_holds(&calls(&program), Z_OK, |at| {
            let mut time_base = null_time_base();
            // SAFETY: `time_base` is writable, `storage` the test's own and `at` holds its
            // `struct_size` bytes.
            let code = unsafe { zext_time_base_new(&mut time_base, storage, at) };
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

    /// A storage whose time base a hold still has is refused with `Z_EINVAL`, the slot left the
    /// gravestone and nothing of the refused program's called; once the program's drop ran the
    /// storage takes the next, and the storage's size is the one the header states. Turned red by
    /// a door that lays a time base over one still held.
    #[test]
    fn a_storage_a_hold_still_has_is_refused_until_the_programs_drop_ran() {
        assert!(
            include_str!("../../wz-capi-core/include/zext/handles.h").contains(&format!(
                "#define ZEXT_TIME_BASE_STORAGE_SIZE {ZEXT_TIME_BASE_STORAGE_SIZE}\n"
            )),
            "the header states the storage's size"
        );
        let (first, next) = (Program::default(), Program::default());
        let storage = storage();
        unsafe {
            let mut held = null_time_base();
            assert_eq!(zext_time_base_new(&mut held, storage, &calls(&first)), Z_OK);
            let mut refused = null_time_base();
            assert_eq!(
                zext_time_base_new(&mut refused, storage, &calls(&next)),
                Z_EINVAL
            );
            assert!(!zext_internal_time_base_check(&refused));
            zext_time_base_drop(zext_time_base_move(&mut held));
            assert_eq!(
                first.drops.load(Ordering::SeqCst),
                1,
                "CONTROL: the first was let go"
            );
            assert_eq!(
                zext_time_base_new(&mut refused, storage, &calls(&next)),
                Z_OK
            );
            zext_time_base_drop(zext_time_base_move(&mut refused));
        }
        assert_eq!(
            next.drops.load(Ordering::SeqCst),
            1,
            "the refused program was called once, at its own drop"
        );
    }

    #[test]
    fn a_null_slot_calls_or_read_is_refused_with_the_gravestone_left() {
        let program = Program::default();
        unsafe {
            assert_eq!(
                zext_time_base_new(core::ptr::null_mut(), storage(), &calls(&program)),
                Z_ERR_NULL
            );
            // A slot that holds something, so that the gravestone is seen to be written.
            let mut time_base = zext_owned_time_base_t {
                handle: core::ptr::NonNull::dangling().as_ptr(),
            };
            assert_eq!(
                zext_time_base_new(&mut time_base, storage(), core::ptr::null()),
                Z_ERR_NULL
            );
            assert!(!zext_internal_time_base_check(&time_base));
            assert_eq!(
                zext_time_base_new(&mut time_base, core::ptr::null_mut(), &calls(&program)),
                Z_ERR_NULL
            );
            assert!(!zext_internal_time_base_check(&time_base));
            let no_read = zext_time_base_t {
                struct_size: core::mem::size_of::<zext_time_base_t>(),
                now_ns: None,
                ..calls(&program)
            };
            assert_eq!(
                zext_time_base_new(&mut time_base, storage(), &no_read),
                Z_ERR_NULL
            );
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
            assert_eq!(
                zext_time_base_new(&mut time_base, storage(), &calls(&program)),
                Z_OK
            );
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
    #[cfg(feature = "link-tcp")]
    unsafe fn listening(
        time_base: Option<&zext_owned_time_base_t>,
    ) -> crate::session::z_owned_session_t {
        use crate::config::{zp_config_insert, Z_CONFIG_LISTEN_KEY};
        let port = wz_host_test_support::free_port();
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
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_session_opened_on_a_time_base_runs_on_the_programs_time() {
        let program = Program::default();
        program.now_ns.store(5_000_000_000, Ordering::SeqCst);
        unsafe {
            let mut time_base = null_time_base();
            assert_eq!(
                zext_time_base_new(&mut time_base, storage(), &calls(&program)),
                Z_OK
            );
            let session = listening(Some(&time_base));
            let engine = engine_of(&session);
            let opened =
                wz_capi_port::SessionApi::now_ms(crate::session::EngineHold::as_ref(&engine));
            std::thread::sleep(std::time::Duration::from_millis(100));
            assert_eq!(
                wz_capi_port::SessionApi::now_ms(crate::session::EngineHold::as_ref(&engine)),
                opened,
                "the wall clock moved the session's time"
            );
            program.now_ns.fetch_add(1_500_000_000, Ordering::SeqCst);
            assert_eq!(
                zext_time_base_advanced(zext_time_base_loan(&time_base)),
                Z_OK
            );
            assert_eq!(
                wz_capi_port::SessionApi::now_ms(crate::session::EngineHold::as_ref(&engine)),
                opened + 1_500
            );
            drop(engine);
            close(session);
            zext_time_base_drop(zext_time_base_move(&mut time_base));
        }
    }

    /// One time base times as many sessions as the program opens on it, one more than the pools the
    /// library reserves hold (`HELD_SESSIONS`): the host's table of engines takes its rows as they
    /// are opened, and a time base is bound by nothing sooner. Each runs on the program's time.
    /// Turned red by a time base that holds its waits and watches in a table of a fixed length.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_time_base_times_one_more_session_than_the_build_holds() {
        let program = Program::default();
        program.now_ns.store(5_000_000_000, Ordering::SeqCst);
        // SAFETY: `program` outlives the time base and every session on it, each closed here.
        unsafe {
            let mut time_base = null_time_base();
            assert_eq!(
                zext_time_base_new(&mut time_base, storage(), &calls(&program)),
                Z_OK
            );
            let count = wz_session_core::caps::HELD_SESSIONS + 1;
            let sessions: Vec<_> = (0..count).map(|_| listening(Some(&time_base))).collect();
            let now = |session| {
                let engine = engine_of(session);
                wz_capi_port::SessionApi::now_ms(crate::session::EngineHold::as_ref(&engine))
            };
            let opened: Vec<_> = sessions.iter().map(now).collect();
            program.now_ns.fetch_add(1_500_000_000, Ordering::SeqCst);
            assert_eq!(
                zext_time_base_advanced(zext_time_base_loan(&time_base)),
                Z_OK
            );
            for (session, opened) in sessions.iter().zip(opened) {
                assert_eq!(now(session), opened + 1_500);
            }
            for session in sessions {
                close(session);
            }
            zext_time_base_drop(zext_time_base_move(&mut time_base));
        }
        assert_eq!(program.drops.load(Ordering::SeqCst), 1);
    }

    /// The CONTROL: a session given no time base runs on the system's clock, which the wall clock
    /// moves.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_session_given_no_time_base_runs_on_the_systems_clock() {
        unsafe {
            let session = listening(None);
            let engine = engine_of(&session);
            let opened =
                wz_capi_port::SessionApi::now_ms(crate::session::EngineHold::as_ref(&engine));
            std::thread::sleep(std::time::Duration::from_millis(100));
            assert!(
                wz_capi_port::SessionApi::now_ms(crate::session::EngineHold::as_ref(&engine))
                    >= opened + 100,
                "the system's clock did not move with the wall clock"
            );
            drop(engine);
            close(session);
        }
    }

    /// The clock a session on a time base gives its links reads the program's time, and the waker it
    /// watches with is woken at each of the program's words that its time moved, the last named in
    /// place of an earlier, until the clock goes; no word of the program's after the open takes
    /// memory, as none of a session's opens does. CONTROL: a sleep of the time base made for an open
    /// takes memory. Turned red by a clock that reads another, or a watch kept for a waker named
    /// before.
    #[cfg(feature = "app-transport")]
    #[test]
    fn the_clock_of_a_sessions_links_is_its_time_base() {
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
        let time_base = unsafe {
            wz_node_time::time_base::over_calls(
                crate::prelude::Box::leak(crate::prelude::Box::new(
                    wz_node_time::time_base::TimeBaseStorage::new(),
                )),
                context,
                read,
                None,
            )
        }
        .expect("a storage of its own");
        let clock =
            link_clock(Some(&time_base)).expect("a session on a time base counts its waits on it");
        program.now_ns.store(7 * STEP_NS, Ordering::SeqCst);
        assert_eq!(
            clock.now_ns(),
            7 * STEP_NS,
            "the clock reads the program's time"
        );

        let first = std::sync::Arc::new(Woken(AtomicUsize::new(0)));
        let second = std::sync::Arc::new(Woken(AtomicUsize::new(0)));
        clock.watch_moves(core::task::Waker::from(first.clone()));
        program.now_ns.fetch_add(STEP_NS, Ordering::SeqCst);
        time_base.advanced();
        assert_eq!(first.0.load(Ordering::SeqCst), 1, "a move wakes the watch");

        clock.watch_moves(core::task::Waker::from(second.clone()));
        let made = crate::test_heap::allocations(|| {
            program.now_ns.fetch_add(STEP_NS, Ordering::SeqCst);
            time_base.advanced();
        });
        assert_eq!(made, 0, "a word after the open took memory");
        assert_eq!(
            (
                first.0.load(Ordering::SeqCst),
                second.0.load(Ordering::SeqCst)
            ),
            (1, 1),
            "the waker named last is the one woken"
        );

        let boxed = crate::test_heap::allocations(|| {
            let waker = core::task::Waker::from(second.clone());
            let mut cx = core::task::Context::from_waker(&waker);
            // SAFETY: the sleep is polled and dropped here, while `time_base` stands.
            let mut sleep = Box::pin(unsafe { time_base.time() }.sleep_until(u64::MAX));
            assert!(core::future::Future::poll(sleep.as_mut(), &mut cx).is_pending());
        });
        assert!(boxed > 0, "CONTROL: a sleep made for an open takes memory");

        drop(clock);
        program.now_ns.fetch_add(STEP_NS, Ordering::SeqCst);
        time_base.advanced();
        assert_eq!(
            second.0.load(Ordering::SeqCst),
            1,
            "a clock gone wakes nothing more"
        );
    }
}
