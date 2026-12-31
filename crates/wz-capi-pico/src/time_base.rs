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
//! As with a transport the program supplies: the program makes it (`zext_time_base_new_in`) and
//! holds it, a config given it holds a reference, and so does a session opened from that config,
//! for as long as it runs. The program's `drop(context)` runs once, when the last of them goes.

use core::ffi::c_void;
use core::mem::ManuallyDrop;

use wz_node_time::time_base::{over_calls_at, TimeBaseHold, TIME_BASE_LAYOUT};

use crate::abi::z_loaned_config_t;
use crate::config::stating;
use crate::ffi::{guard_val, guarded, size_into};
use crate::lent::Lent;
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

/// The bytes of storage a time base takes, written to `out`: as many wherever the storage starts.
///
/// Z_OK; Z_ERR_NULL for a NULL `out`.
///
/// # Safety
/// `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_time_base_storage_size(out: *mut usize) -> ZResult {
    // SAFETY: the caller's.
    guarded(|| unsafe { size_into(out, Ok(Some(Lent::told(TIME_BASE_LAYOUT)))) })
}

/// A time base over the program's calls in `time_base`, which are copied no further than its
/// `struct_size` (`crate::sized_in::read_in`), lying in the `len` bytes at `storage`. `this_` holds
/// the gravestone on every error, and the storage is then untouched.
///
/// Z_OK; Z_ERR_NULL for a NULL `this_`, `storage` or `time_base`, or a NULL `now_ns`; Z_EINVAL
/// for a `struct_size` short of `now_ns`, or a `len` short of what `zext_time_base_storage_size`
/// says; ZEXT_ERR_UNSUPPORTED for a `struct_size` past this build's table with a call set this build
/// does not have.
///
/// # Safety
/// `this_` is writable; `storage` is null or writable for `len` bytes, and stays where it is and is
/// used for nothing else until the time base's `drop(context)` ran; `time_base` is null or holds
/// `struct_size` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_time_base_new_in(
    this_: *mut zext_owned_time_base_t,
    storage: *mut c_void,
    len: usize,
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
        let Some(at) = Lent::lay_in(storage, len, TIME_BASE_LAYOUT) else {
            return crate::ffi::short_storage(Lent::told(TIME_BASE_LAYOUT), len);
        };
        let hold = over_calls_at(at, calls.context, now_ns, calls.drop);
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
    stating(config, |state| {
        let hold = hold_of(time_base).ok_or(Z_ERR_NULL)?;
        state.time_base = Some(TimeBaseHold::clone(&hold));
        Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::short_storage::lies_in_what_it_was_told;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use wz_host_test_support::program_storage::ProgramStorage;

    use crate::abi::z_owned_config_t;
    use crate::config::{
        z_config_default, z_config_drop, z_config_loan_mut, z_config_move, ConfigState,
    };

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
    fn storage() -> &'static ProgramStorage {
        ProgramStorage::leaked(zext_time_base_storage_size)
    }

    /// The program's time base over `calls` in a storage of its own, or the refusal's code.
    fn made(time_base: *mut zext_owned_time_base_t, calls: *const zext_time_base_t) -> ZResult {
        let storage = storage();
        // SAFETY: a slot of the test's or null, a storage nothing else is given, and a table that
        // holds its `struct_size` bytes or null.
        unsafe { zext_time_base_new_in(time_base, storage.at(), storage.bytes(), calls) }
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
        let mut taken = 0;
        crate::sized_in::the_size_rule_holds(&calls(&program), Z_OK, |at| {
            let mut time_base = null_time_base();
            let code = made(&mut time_base, at);
            // SAFETY: `time_base` is a live slot.
            let live = unsafe { zext_internal_time_base_check(&time_base) };
            assert_eq!(live, code == Z_OK);
            if live {
                taken += 1;
                // SAFETY: a live time base, dropped once.
                unsafe { zext_time_base_drop(zext_time_base_move(&mut time_base)) };
            }
            code
        });
        assert_eq!(taken, 3, "the whole, the base and the zero-tailed tables");
        assert_eq!(
            program.drops.load(Ordering::SeqCst),
            2,
            "a table of the base has no drop to run"
        );
    }

    /// A time base lies in as many bytes as the size call says wherever they start, and in one fewer
    /// from nowhere: `Z_EINVAL`, the slot left the gravestone, nothing written of the storage and
    /// nothing of the program's called. Turned red by a size that leaves out what the alignment may
    /// skip, by a door that reads what the storage held, or by one that calls the program's drop for
    /// a time base it did not make.
    #[test]
    fn a_time_base_lies_in_the_storage_it_was_told_wherever_it_starts() {
        let program = Program::default();
        let mut taken = 0;
        let lay = |at: *mut c_void, len: usize| {
            let mut time_base = zext_owned_time_base_t {
                handle: core::ptr::NonNull::dangling().as_ptr(),
            };
            // SAFETY: a slot of the test's, a storage of `len` bytes and a whole table.
            unsafe {
                let code = zext_time_base_new_in(&mut time_base, at, len, &calls(&program));
                assert_eq!(zext_internal_time_base_check(&time_base), code == Z_OK);
                if code == Z_OK {
                    program.now_ns.store(7, Ordering::SeqCst);
                    let hold = hold_of(zext_time_base_loan(&time_base)).expect("a live time base");
                    assert_eq!(hold.now_ns(), 7);
                    taken += 1;
                }
                assert_eq!(
                    program.drops.load(Ordering::SeqCst),
                    taken - usize::from(code == Z_OK)
                );
                zext_time_base_drop(zext_time_base_move(&mut time_base));
                assert_eq!(program.drops.load(Ordering::SeqCst), taken);
                code
            }
        };
        // SAFETY: `lay` dropped the one hold of the time base it made.
        unsafe { lies_in_what_it_was_told(zext_time_base_storage_size, lay) };
        assert_ne!(taken, 0, "CONTROL: a time base was made");
        // SAFETY: a null count is refused.
        assert_eq!(
            unsafe { zext_time_base_storage_size(core::ptr::null_mut()) },
            Z_ERR_NULL
        );
    }

    #[test]
    fn a_null_slot_calls_or_read_is_refused_with_the_gravestone_left() {
        let program = Program::default();
        unsafe {
            assert_eq!(made(core::ptr::null_mut(), &calls(&program)), Z_ERR_NULL);
            // A slot that holds something, so that the gravestone is seen to be written.
            let mut time_base = zext_owned_time_base_t {
                handle: core::ptr::NonNull::dangling().as_ptr(),
            };
            assert_eq!(made(&mut time_base, core::ptr::null()), Z_ERR_NULL);
            assert!(!zext_internal_time_base_check(&time_base));
            assert_eq!(
                zext_time_base_new_in(
                    &mut time_base,
                    core::ptr::null_mut(),
                    usize::MAX,
                    &calls(&program)
                ),
                Z_ERR_NULL
            );
            assert!(!zext_internal_time_base_check(&time_base));
            let no_read = zext_time_base_t {
                struct_size: core::mem::size_of::<zext_time_base_t>(),
                now_ns: None,
                ..calls(&program)
            };
            assert_eq!(made(&mut time_base, &no_read), Z_ERR_NULL);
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
            assert_eq!(made(&mut time_base, &calls(&program)), Z_OK);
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

    /// A session that listens on a port of the loopback the kernel chose, opened from a config given
    /// `time_base` when there is one: it opens without a peer, so the test needs no other node.
    #[cfg(all(feature = "peer", feature = "link-tcp", feature = "config-policy"))]
    unsafe fn listening(
        time_base: Option<&zext_owned_time_base_t>,
    ) -> crate::session::z_owned_session_t {
        let config = listener(c"tcp/127.0.0.1:0", time_base);
        opened(config).expect("a session that listens on the loopback")
    }

    /// The session `config` opens, or what the open answered.
    #[cfg(all(feature = "peer", feature = "link-tcp", feature = "config-policy"))]
    unsafe fn opened(
        mut config: z_owned_config_t,
    ) -> Result<crate::session::z_owned_session_t, ZResult> {
        let mut session: crate::session::z_owned_session_t = core::mem::zeroed();
        let code =
            crate::session::z_open(&mut session, z_config_move(&mut config), core::ptr::null());
        if code == Z_OK {
            Ok(session)
        } else {
            Err(code)
        }
    }

    /// A config that listens at `locator`, given `time_base` when there is one.
    #[cfg(all(feature = "peer", feature = "link-tcp", feature = "config-policy"))]
    unsafe fn listener(
        locator: &core::ffi::CStr,
        time_base: Option<&zext_owned_time_base_t>,
    ) -> z_owned_config_t {
        use crate::config::{zp_config_insert, Z_CONFIG_LISTEN_KEY};
        let mut config: z_owned_config_t = core::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        assert_eq!(
            crate::config_policy::zext_config_set_policy(
                z_config_loan_mut(&mut config),
                c"listen-port-zero".as_ptr(),
                c"on".as_ptr()
            ),
            Z_OK
        );
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut config),
                Z_CONFIG_LISTEN_KEY,
                locator.as_ptr()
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
        config
    }

    /// The engine behind `session`, whichever the build has.
    #[cfg(all(feature = "peer", feature = "link-tcp", feature = "config-policy"))]
    unsafe fn engine_of(session: &crate::session::z_owned_session_t) -> crate::session::EngineHold {
        let handle = crate::session::session_handle(crate::session::z_session_loan(session))
            .expect("an open session");
        crate::session::engine_held(handle).clone()
    }

    #[cfg(all(feature = "peer", feature = "link-tcp", feature = "config-policy"))]
    unsafe fn close(mut session: crate::session::z_owned_session_t) {
        use crate::session::{z_close, z_session_drop, z_session_loan_mut, z_session_move};
        z_close(z_session_loan_mut(&mut session), core::ptr::null());
        z_session_drop(z_session_move(&mut session));
    }

    /// A session opened from a config given a time base runs on the program's time, whichever
    /// engine the build has: the engine's clock moves exactly as far as the program's time does.
    #[cfg(all(feature = "peer", feature = "link-tcp", feature = "config-policy"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a port of the host's loopback, which isolation keeps from \
                  the interpreter"
    )]
    fn a_session_opened_on_a_time_base_runs_on_the_programs_time() {
        let program = Program::default();
        program.now_ns.store(5_000_000_000, Ordering::SeqCst);
        unsafe {
            let mut time_base = null_time_base();
            assert_eq!(made(&mut time_base, &calls(&program)), Z_OK);
            let session = listening(Some(&time_base));
            let engine = engine_of(&session);
            let opened =
                wz_capi_port::SessionApi::now_ms(crate::session::EngineHold::as_ref(&engine));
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
    #[cfg(all(feature = "peer", feature = "link-tcp", feature = "config-policy"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a port of the host's loopback, which isolation keeps from \
                  the interpreter"
    )]
    fn a_time_base_times_one_more_session_than_the_build_holds() {
        let program = Program::default();
        program.now_ns.store(5_000_000_000, Ordering::SeqCst);
        // SAFETY: `program` outlives the time base and every session on it, each closed here.
        unsafe {
            let mut time_base = null_time_base();
            assert_eq!(made(&mut time_base, &calls(&program)), Z_OK);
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

    /// The memory a time base lies in is the program's from its drop on, whatever ran on it: two
    /// sessions, which let go of it as they close, and an open the network refused. The program
    /// closes the pages as its drop is called, so a session's thread, or a clock a session left
    /// behind, that read the time after it would end the process. Turned red by a session whose
    /// state lets go of its hold before a part that reads the time, or by a time base that writes
    /// its own words after the program's drop.
    #[cfg(all(feature = "peer", feature = "link-tcp", feature = "config-policy"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a port of the host's loopback, which isolation keeps from \
                  the interpreter"
    )]
    fn the_storage_is_the_programs_once_its_drop_ran() {
        struct Closing {
            program: Program,
            storage: ProgramStorage,
        }
        unsafe extern "C" fn read_closing(context: *mut c_void) -> u64 {
            let closing = &*context.cast::<Closing>();
            closing.program.now_ns.load(Ordering::SeqCst)
        }
        unsafe extern "C" fn close_storage(context: *mut c_void) {
            let closing = &*context.cast::<Closing>();
            closing.storage.take_back();
            closing.program.drops.fetch_add(1, Ordering::SeqCst);
        }
        for refused in [false, true] {
            let closing = Closing {
                program: Program::default(),
                storage: ProgramStorage::closed_when_taken_back(zext_time_base_storage_size),
            };
            let drops = || closing.program.drops.load(Ordering::SeqCst);
            closing
                .program
                .now_ns
                .store(5_000_000_000, Ordering::SeqCst);
            let calls = zext_time_base_t {
                struct_size: core::mem::size_of::<zext_time_base_t>(),
                context: core::ptr::from_ref(&closing).cast_mut().cast(),
                now_ns: Some(read_closing),
                drop: Some(close_storage),
            };
            // SAFETY: `closing` outlives every hold of the time base, each let go of here.
            unsafe {
                let mut time_base = null_time_base();
                let (at, len) = (closing.storage.at(), closing.storage.bytes());
                assert_eq!(zext_time_base_new_in(&mut time_base, at, len, &calls), Z_OK);
                if refused {
                    // An address no interface of the host has (RFC 5737), so no listener binds it.
                    let config = listener(c"tcp/192.0.2.1:7447", Some(&time_base));
                    zext_time_base_drop(zext_time_base_move(&mut time_base));
                    assert_eq!(drops(), 0, "CONTROL: the config holds it");
                    assert!(opened(config).is_err(), "CONTROL: the open is refused");
                } else {
                    let sessions = [listening(Some(&time_base)), listening(Some(&time_base))];
                    zext_time_base_drop(zext_time_base_move(&mut time_base));
                    for session in sessions {
                        assert_eq!(drops(), 0, "a session holds it");
                        close(session);
                    }
                }
            }
            assert_eq!(drops(), 1, "refused: {refused}");
        }
    }

    /// The CONTROL: a session given no time base runs on the system's clock, which the wall clock
    /// moves.
    #[cfg(all(feature = "peer", feature = "link-tcp", feature = "config-policy"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a port of the host's loopback, which isolation keeps from \
                  the interpreter"
    )]
    fn a_session_given_no_time_base_runs_on_the_systems_clock() {
        unsafe {
            let session = listening(None);
            let engine = engine_of(&session);
            let opened =
                wz_capi_port::SessionApi::now_ms(crate::session::EngineHold::as_ref(&engine));
            wz_host_test_support::stall::until("the session's time to move by itself", || {
                wz_capi_port::SessionApi::now_ms(crate::session::EngineHold::as_ref(&engine))
                    > opened
            });
            drop(engine);
            close(session);
        }
    }

    /// The clock a session on a time base gives its links reads the program's time, takes no memory
    /// and holds none of the time base: the program's drop runs when the last hold goes, and the
    /// clock then reads past every bound. CONTROL: a sleep of the time base made for an open takes
    /// memory. Turned red by a clock that reads another, one made in an allocation of its own, or
    /// one that holds the time base.
    #[cfg(feature = "app-transport")]
    #[test]
    fn the_clock_of_a_sessions_links_is_its_time_base() {
        const STEP_NS: u64 = 1_000_000;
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
                Some(dropped),
            )
        }
        .expect("a storage of its own");
        let mut clock = None;
        let made = crate::test_heap::allocations(|| {
            // SAFETY: the clock is read on this thread alone, while `time_base` stands and after
            // its drop returned.
            clock = unsafe { wz_capi_coop::time_base::TimeBaseClock::of(Some(&time_base), ()) }
                .link_clock();
        });
        assert_eq!(made, 0, "the links' clock took memory");
        let clock = clock.expect("a session on a time base counts its waits on it");
        program.now_ns.store(7 * STEP_NS, Ordering::SeqCst);
        assert_eq!(
            clock.now_ns(),
            7 * STEP_NS,
            "the clock reads the program's time"
        );

        let boxed = crate::test_heap::allocations(|| {
            let waker = core::task::Waker::noop();
            let mut cx = core::task::Context::from_waker(waker);
            // SAFETY: the sleep is polled and dropped here, while `time_base` stands.
            let mut sleep =
                crate::prelude::Box::pin(unsafe { time_base.time() }.sleep_until(u64::MAX));
            assert!(core::future::Future::poll(sleep.as_mut(), &mut cx).is_pending());
        });
        assert!(boxed > 0, "CONTROL: a sleep made for an open takes memory");

        drop(time_base);
        assert_eq!(
            program.drops.load(Ordering::SeqCst),
            1,
            "the clock holds none of the time base"
        );
        assert_eq!(
            clock.now_ns(),
            u64::MAX,
            "a clock no hold keeps reads past every bound"
        );
    }
}
