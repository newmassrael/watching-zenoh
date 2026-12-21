// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_supervision_*`: the node's supervisor, driven from C (the deadline the application
//! feeds, an instrument of the observation plane).
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h` (the
//! extension namespace, apart from the drop-in headers), and part of the unstable surface: a
//! build without `unstable-api` carries none of it.
//!
//! A program that must keep making progress starts a checkpoint with a timeout and feeds it on every
//! pass. It calls `zext_supervision_check` on its own cadence, which finds the checkpoints whose
//! deadline has passed and runs the program's hook once for each. The supervisor is healthy only
//! while every checkpoint that is supervised has been fed in time, so a node that feeds a hardware
//! watchdog feeds it from `zext_supervision_get_healthy` and from nowhere else.
//!
//! The library holds no thread and no timer: `check` is the program's to call, from its main loop
//! or from a task of its own. Time is milliseconds on the monotonic clock since the first call,
//! counted in 32 bits that wrap, which the comparison of the supervisor is written to survive.
//!
//! The hook is a closure the library owns once it is set. It runs on the thread that called `check`,
//! as one of the program's callbacks, with no lock of the library held, so it may call any of these
//! doors. `zext_supervision_stop` on the checkpoint whose hook is running is refused until the hook
//! returns.
//!
//! What the supervisor does is [`wz_node_time::observation::supervision`]'s, which the zenoh-c
//! ABI's doors act on too; this file is the pico ABI's names and result codes for it.

use core::ffi::c_void;

use wz_node_time::observation::supervision as supervisor;
use wz_node_time::observation::Refusal;
use wz_platform::os::{StaticCondvar, StaticMutex};

use crate::closures::{zext_closure_supervision_callback_t, zext_moved_closure_supervision_t};
use crate::ffi::{CClosure, InCallback};
use crate::result::{ZResult, Z_EINVAL, Z_ERR_GENERIC, Z_OK};

/// The state of a checkpoint, one of the `ZEXT_SUPERVISION_*` below.
#[allow(non_camel_case_types)]
pub type zext_supervision_state_t = u8;

/// A checkpoint that is not supervised.
pub const ZEXT_SUPERVISION_DISARMED: zext_supervision_state_t = supervisor::STATE_DISARMED;
/// A checkpoint that is supervised and was fed in time.
pub const ZEXT_SUPERVISION_ARMED: zext_supervision_state_t = supervisor::STATE_ARMED;
/// A checkpoint whose expiry hook is running.
pub const ZEXT_SUPERVISION_EXPIRING: zext_supervision_state_t = supervisor::STATE_EXPIRING;
/// A checkpoint whose hook has run.
pub const ZEXT_SUPERVISION_EXPIRED: zext_supervision_state_t = supervisor::STATE_EXPIRED;
/// What `zext_supervision_get_state` answers for a checkpoint there is none of.
pub const ZEXT_SUPERVISION_NO_SUCH_CHECKPOINT: zext_supervision_state_t =
    supervisor::STATE_NO_SUCH_CHECKPOINT;

/// A checkpoint that missed its deadline, lent to the hook for the call only: 16 bytes on a
/// 64-bit target, 12 on a 32-bit one. `struct_size` is the bytes the library filled; a later
/// build appends its fields at the end, so a hook reads a field only when it ends at or under
/// `struct_size`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_supervision_expiry_t {
    /// The bytes of this struct the library filled: its size.
    pub struct_size: usize,
    /// The checkpoint's number.
    pub checkpoint: u8,
    /// Zero.
    pub reserved: [u8; 7],
}

impl zext_supervision_expiry_t {
    fn of(checkpoint: u8) -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            checkpoint,
            reserved: [0; 7],
        }
    }
}

type Hook = CClosure<zext_closure_supervision_callback_t>;

/// The hook the program set, and the one it replaced while that one was still being called.
struct Hooks {
    current: Option<Hook>,
    /// Moves on each replacement, so a call that ends tells whether it was the current hook's.
    generation: u32,
    /// The calls of `current` in flight.
    calls: usize,
    /// The hook replaced while it was being called: dropped by the last of its calls to return.
    retired: Option<Hook>,
    /// The calls of `retired` in flight.
    retired_calls: usize,
}

static HOOKS: StaticMutex<Hooks> = StaticMutex::new(Hooks {
    current: None,
    generation: 0,
    calls: 0,
    retired: None,
    retired_calls: 0,
});
/// Notified when the last call of the retired hook has returned.
static RETIRED_DONE: StaticCondvar = StaticCondvar::new();

/// The hook the supervisor runs for every checkpoint that expires: the program's closure, read
/// under the lock and called with none held, so the closure may set the hook again.
unsafe extern "C" fn run_hook(_context: *mut c_void, checkpoint: u8) {
    let (call, context, generation) = {
        let mut hooks = HOOKS.get().lock();
        let Some(hook) = hooks.current.as_ref() else {
            return;
        };
        let taken = (hook.call, hook.context.0, hooks.generation);
        hooks.calls = hooks.calls.saturating_add(1);
        taken
    };
    if let Some(call) = call {
        let expiry = zext_supervision_expiry_t::of(checkpoint);
        let event = (&expiry as *const zext_supervision_expiry_t).cast();
        InCallback::run(&mut || {
            // SAFETY: the program's closure, called with its context while it is held here.
            let _ = crate::ffi::catch(|| unsafe { call(event, context) });
        });
    }
    let spent = {
        let mut hooks = HOOKS.get().lock();
        if hooks.generation == generation {
            hooks.calls = hooks.calls.saturating_sub(1);
            None
        } else {
            hooks.retired_calls = hooks.retired_calls.saturating_sub(1);
            if hooks.retired_calls == 0 {
                RETIRED_DONE.get().notify_all();
                hooks.retired.take()
            } else {
                None
            }
        }
    };
    drop(spent);
}

/// The hooks a replacement let go of, dropped once no lock is held.
type LetGo = (Option<Hook>, Option<Hook>);

/// Make `hook` the current one, or clear it with `None` or a closure with no call. Refused, with
/// `hook` handed back, from inside a callback while a hook replaced earlier still runs.
fn replace(hook: Option<Hook>) -> Result<LetGo, Option<Hook>> {
    let mut hooks = HOOKS.get().lock();
    while hooks.retired.is_some() {
        if InCallback::here() {
            return Err(hook);
        }
        hooks = RETIRED_DONE.get().wait(hooks);
    }
    let (set, idle) = match hook {
        Some(hook) if hook.call.is_some() => (Some(hook), None),
        other => (None, other),
    };
    let held = set.is_some();
    let old = core::mem::replace(&mut hooks.current, set);
    hooks.generation = hooks.generation.wrapping_add(1);
    let running = core::mem::take(&mut hooks.calls);
    let old = if running == 0 {
        old
    } else {
        hooks.retired = old;
        hooks.retired_calls = running;
        None
    };
    let run: Option<supervisor::HookFn> = if held { Some(run_hook) } else { None };
    // SAFETY: `run_hook` reads its closure from `HOOKS` alone and may run on any thread.
    unsafe { supervisor::set_hook(run, core::ptr::null_mut()) };
    Ok((old, idle))
}

/// The pico code of a refusal of the supervision doors.
fn code(refusal: Refusal) -> ZResult {
    match refusal {
        Refusal::Invalid => Z_EINVAL,
        Refusal::Full | Refusal::Unavailable => Z_ERR_GENERIC,
    }
}

/// Set the hook `zext_supervision_check` calls for a checkpoint that missed its deadline from a
/// moved closure, or clear it with a null `hook`. The closure is taken on every path. With none
/// set, an expired checkpoint is still marked expired and makes the supervisor unhealthy.
///
/// The hook it replaces is dropped once, after its last call. A call made outside the program's
/// callbacks waits until a hook replaced earlier has returned; one made from inside a callback
/// while such a hook still runs answers `Z_ERR_GENERIC`, the closure dropped and the hook left as
/// it was.
///
/// # Safety
/// `hook` is null or a valid moved closure whose call is safe from the thread that calls
/// `zext_supervision_check` for as long as it is set.
#[no_mangle]
pub unsafe extern "C" fn zext_supervision_set_hook(
    hook: *mut zext_moved_closure_supervision_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let adopted = hook.as_mut().map(|moved| {
            let owned = &mut moved._this;
            let closure = CClosure::uncounted(owned.context, owned.call, owned.drop);
            owned.context = core::ptr::null_mut();
            owned.call = None;
            owned.drop = None;
            closure
        });
        match replace(adopted) {
            Ok(let_go) => {
                drop(let_go);
                Z_OK
            }
            Err(refused) => {
                drop(refused);
                Z_ERR_GENERIC
            }
        }
    })
}

/// Begin supervising `checkpoint`, with a deadline `timeout_ms` after now and after each feed.
/// `Z_EINVAL` for a checkpoint the process does not watch (`SUPERVISION_CHECKPOINTS`), or a
/// timeout of 0 or past 2147483647 ms. A checkpoint that is already supervised is left as it is.
#[no_mangle]
pub extern "C" fn zext_supervision_start(checkpoint: u8, timeout_ms: u32) -> ZResult {
    crate::ffi::guarded(|| match supervisor::start(checkpoint, timeout_ms) {
        Ok(()) => Z_OK,
        Err(refusal) => code(refusal),
    })
}

/// The program made progress: start `checkpoint`'s deadline again. A checkpoint that is not
/// armed ignores it. `Z_EINVAL` for a checkpoint the process does not watch.
#[no_mangle]
pub extern "C" fn zext_supervision_feed(checkpoint: u8) -> ZResult {
    crate::ffi::guarded(|| match supervisor::feed(checkpoint) {
        Ok(()) => Z_OK,
        Err(refusal) => code(refusal),
    })
}

/// Stop supervising `checkpoint`. `Z_ERR_GENERIC` when its expiry hook is running: it does not
/// stop until the hook returns. `Z_EINVAL` for a checkpoint the process does not watch.
#[no_mangle]
pub extern "C" fn zext_supervision_stop(checkpoint: u8) -> ZResult {
    crate::ffi::guarded(|| match supervisor::stop(checkpoint) {
        Ok(()) => Z_OK,
        Err(refusal) => code(refusal),
    })
}

/// Compare the time with every deadline and run the program's hook once for each checkpoint that
/// has missed it. The expiry is written to the node's event log first, in a build that has the
/// log, so it is in the log whatever the hook does.
#[no_mangle]
pub extern "C" fn zext_supervision_check() -> ZResult {
    crate::ffi::guarded(|| {
        supervisor::check();
        Z_OK
    })
}

/// Whether the node is healthy: at least one checkpoint is supervised and every supervised one is
/// armed. A node that feeds a hardware watchdog feeds it when this is true.
#[no_mangle]
pub extern "C" fn zext_supervision_get_healthy() -> bool {
    supervisor::healthy()
}

/// The state of `checkpoint`: `ZEXT_SUPERVISION_DISARMED`, `_ARMED`, `_EXPIRING` or `_EXPIRED`,
/// or `ZEXT_SUPERVISION_NO_SUCH_CHECKPOINT`.
#[no_mangle]
pub extern "C" fn zext_supervision_get_state(checkpoint: u8) -> zext_supervision_state_t {
    supervisor::state(checkpoint)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::closures::{
        zext_closure_supervision, zext_closure_supervision_move, zext_owned_closure_supervision_t,
        zext_supervision_expiry_t as Lent,
    };
    use core::cell::Cell;
    use core::mem::{offset_of, size_of};
    use core::ptr::null_mut;

    /// The tests share the process's one hook.
    static SERIAL: StaticMutex<()> = StaticMutex::new(());

    #[derive(Default)]
    struct Tally {
        calls: Cell<usize>,
        last: Cell<Option<zext_supervision_expiry_t>>,
        drops: Cell<usize>,
        /// What the call does to the hook from inside it: the codes of the doors it called.
        inside: Cell<Option<(ZResult, ZResult)>>,
        replace_from_inside: Cell<bool>,
        /// The tally of the closures set from inside the call.
        then: Cell<Option<core::ptr::NonNull<Tally>>>,
    }

    unsafe extern "C" fn on_expiry(event: *const Lent, context: *mut c_void) {
        let tally = &*context.cast::<Tally>();
        tally.calls.set(tally.calls.get() + 1);
        tally
            .last
            .set(Some(*event.cast::<zext_supervision_expiry_t>()));
        if tally.replace_from_inside.get() {
            let next = tally
                .then
                .get()
                .expect("the tally to set from inside")
                .as_ref();
            let mut first = closure(next);
            let mut second = closure(next);
            let codes = (
                zext_supervision_set_hook(zext_closure_supervision_move(&mut first)),
                zext_supervision_set_hook(zext_closure_supervision_move(&mut second)),
            );
            tally.inside.set(Some(codes));
        }
    }

    unsafe extern "C" fn on_drop(context: *mut c_void) {
        let tally = &*context.cast::<Tally>();
        tally.drops.set(tally.drops.get() + 1);
    }

    fn closure(tally: &Tally) -> zext_owned_closure_supervision_t {
        let mut owned = zext_owned_closure_supervision_t {
            context: null_mut(),
            call: None,
            drop: None,
        };
        let context = tally as *const Tally as *mut c_void;
        // SAFETY: a local closure the constructor fills.
        let rc = unsafe {
            zext_closure_supervision(&mut owned, Some(on_expiry), Some(on_drop), context)
        };
        assert_eq!(rc, Z_OK);
        owned
    }

    fn set(owned: &mut zext_owned_closure_supervision_t) -> ZResult {
        // SAFETY: a closure built above, moved once.
        unsafe { zext_supervision_set_hook(zext_closure_supervision_move(owned)) }
    }

    fn clear() -> ZResult {
        // SAFETY: a null hook clears.
        unsafe { zext_supervision_set_hook(null_mut()) }
    }

    fn expire(checkpoint: u8) {
        // SAFETY: the hook the supervisor runs, run as it runs it.
        unsafe { run_hook(null_mut(), checkpoint) };
    }

    #[test]
    fn the_expiry_has_the_layout_the_header_declares() {
        let word = size_of::<usize>();
        assert_eq!(offset_of!(zext_supervision_expiry_t, struct_size), 0);
        assert_eq!(offset_of!(zext_supervision_expiry_t, checkpoint), word);
        assert_eq!(offset_of!(zext_supervision_expiry_t, reserved), word + 1);
        assert_eq!(size_of::<zext_supervision_expiry_t>(), word + 8);
    }

    /// The hook set is called with the checkpoint and the bytes filled; the closure is taken, and
    /// a replacement while no call runs drops the old one at once, as a clear drops the last.
    #[test]
    fn a_hook_replaced_while_idle_is_dropped_at_once_and_null_clears() {
        let _serial = SERIAL.get().lock();
        let (first, second) = (Tally::default(), Tally::default());
        let mut owned = closure(&first);
        assert_eq!(set(&mut owned), Z_OK);
        assert!(
            owned.call.is_none() && owned.drop.is_none(),
            "the closure is taken"
        );
        expire(3);
        assert_eq!(first.calls.get(), 1);
        assert_eq!(
            first.last.get(),
            Some(zext_supervision_expiry_t {
                struct_size: size_of::<zext_supervision_expiry_t>(),
                checkpoint: 3,
                reserved: [0; 7],
            })
        );
        assert_eq!(set(&mut closure(&second)), Z_OK);
        assert_eq!(first.drops.get(), 1, "the replaced hook is dropped at once");
        expire(4);
        assert_eq!((first.calls.get(), second.calls.get()), (1, 1));
        assert_eq!(clear(), Z_OK);
        assert_eq!(second.drops.get(), 1, "a clear drops the hook");
        expire(5);
        assert_eq!(second.calls.get(), 1, "no hook runs once it is cleared");
        assert_eq!(clear(), Z_OK, "clearing no hook is not an error");
    }

    /// A closure with no call clears the hook, and its drop runs at once.
    #[test]
    fn a_closure_with_no_call_clears_the_hook_and_is_dropped() {
        let _serial = SERIAL.get().lock();
        let (set_first, empty) = (Tally::default(), Tally::default());
        assert_eq!(set(&mut closure(&set_first)), Z_OK);
        let mut owned = closure(&empty);
        owned.call = None;
        assert_eq!(set(&mut owned), Z_OK);
        assert_eq!((set_first.drops.get(), empty.drops.get()), (1, 1));
        expire(1);
        assert_eq!((set_first.calls.get(), empty.calls.get()), (0, 0));
    }

    /// From inside its own call a hook may replace itself, and is dropped when the call returns,
    /// not before; a second replacement in the same call, while that hook still runs, is refused,
    /// its closure dropped and the hook left as the first replacement set it.
    #[test]
    fn a_hook_replaced_from_its_own_call_is_dropped_after_it_and_a_second_is_refused() {
        let _serial = SERIAL.get().lock();
        let (outer, next) = (Tally::default(), Tally::default());
        outer.replace_from_inside.set(true);
        outer.then.set(Some(core::ptr::NonNull::from(&next)));
        assert_eq!(set(&mut closure(&outer)), Z_OK);
        expire(2);
        assert_eq!(outer.inside.get(), Some((Z_OK, Z_ERR_GENERIC)));
        assert_eq!(outer.drops.get(), 1, "dropped once its call returned");
        assert_eq!(next.drops.get(), 1, "the refused closure is dropped");
        expire(6);
        assert_eq!(next.calls.get(), 1, "the first replacement is the hook");
        assert_eq!(outer.calls.get(), 1);
        assert_eq!(clear(), Z_OK);
        assert_eq!(next.drops.get(), 2);
    }
}
