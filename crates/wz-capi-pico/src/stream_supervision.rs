// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_stream_supervisor_*`: reception supervision per stream, from C. A receiver gives each
//! periodic stream a deadline of its period times a factor, says when a stream is received, and
//! polls; a stream that stops arriving is told to the program's callback once per loss, with
//! saturating error counts per stream and per node.
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h` (the
//! extension namespace, apart from the drop-in headers), and part of the unstable surface: the
//! `e2e-supervision` capability implies `unstable-api`.
//!
//! What the supervisor does is [`wz_session_core::stream_supervisor`]'s: the start delay from the
//! first poll that has a clock, the condition the program supplies, the re-basing of every stream
//! that can time out when the two gates open, and the senders the program marks absent. This file
//! is the pico ABI's names, result codes, clock and ownership around it.
//!
//! # Storage
//!
//! The table lies in memory of the program's, as many bytes as `zext_stream_supervisor_storage_size`
//! answers: one row per stream and, under the build's `e2e-supervision-notify = last-value`, one
//! cell per row for the last payload. The supervisor writes it when it is made and owns it until it is
//! dropped; the program neither reads nor frees it in between.
//!
//! # Time
//!
//! Milliseconds in 32 bits that wrap, derived from the program's time base given at creation,
//! which the supervisor holds while it lives, or the library's monotonic clock from the creation
//! when it gives none (`crate::door_reads::Clock`).
//!
//! # The poll
//!
//! The program calls `zext_stream_supervisor_poll` on its own cadence, which is how the
//! cooperative engine and a single-threaded program drive it. A build with tasks can instead have
//! the library poll on a task of its own (`zext_stream_supervisor_start_task`).
//!
//! # Threads
//!
//! One supervisor may be called from several threads: each door runs under its lock. The time
//! base and the loss closure run inside that lock, on the thread that polls (the task's, when one
//! runs), so neither may call a door of its own supervisor, but for
//! `zext_stream_supervisor_start_task` and `zext_stream_supervisor_stop_task`, which wait for
//! nothing there (`task_slot`); the payload a loss hands back is valid only during the call.

use alloc::boxed::Box;
use core::alloc::Layout;
use core::ffi::c_void;
#[cfg(feature = "multi-thread")]
use core::sync::atomic::{AtomicUsize, Ordering};
// The lock, the clock and the polling task's thread are the host's (`wz-host-sync`, which both
// libraries that compile the doors link), with `std` or without.
#[cfg(feature = "multi-thread")]
use wz_host_sync::Condvar;
use wz_host_sync::{ThreadsMutex, ThreadsMutexGuard};

use wz_session_core::bounded::heap_box;
use wz_session_core::kept::Shared;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::stream_supervisor::{
    AddRefused, CreateRefused, Loss, Notify, Phase, ReceiveRefused, StreamSlot, StreamSupervisor,
    UnknownSender,
};

use crate::closures::{
    zext_closure_stream_loss_call, zext_closure_stream_loss_drop, zext_closure_stream_loss_loan,
    zext_closure_stream_loss_move, zext_internal_closure_stream_loss_check,
    zext_internal_closure_stream_loss_null, zext_moved_closure_stream_loss_t,
    zext_owned_closure_stream_loss_t,
};
use crate::door_reads::{Clock, TimeBaseLoan};
use crate::ffi::{guard_val, guarded, size_into};
use crate::lent::Lent;
#[cfg(feature = "multi-thread")]
use crate::result::Z_ERR_GENERIC;
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_NULL, Z_ERR_OVERFLOW, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
};

/// One loss, as the callback reads it: 40 bytes on a 64-bit target, 24 on a 32-bit one. Sized by
/// its first field: `struct_size` states the bytes the library filled, and a later build appends
/// its fields at the end, so a program built against a later struct reads a field only when it
/// ends at or under `struct_size`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_stream_loss_t {
    /// The bytes of this struct the library filled: its size.
    pub struct_size: usize,
    /// The number `zext_stream_supervisor_add` gave the stream.
    pub stream: u32,
    /// The sender the stream was added with.
    pub sender: u32,
    /// The stream's error count, this loss included; it stops at 255.
    pub errors: u8,
    /// The node's error count, this loss included; it stops at 255.
    pub node_errors: u8,
    /// Zero: `value` lies at a whole word on every target.
    pub reserved: [u8; core::mem::size_of::<usize>() - 2],
    /// Under `last-value`, the payload the stream last carried, valid only during the call; null
    /// under `status-only` and when no payload was kept.
    pub value: *const u8,
    /// The length of `value`; 0 when it is null.
    pub value_len: usize,
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_stream_loss_t, stream) == W);
    assert!(offset_of!(zext_stream_loss_t, sender) == W + 4);
    assert!(offset_of!(zext_stream_loss_t, errors) == W + 8);
    assert!(offset_of!(zext_stream_loss_t, node_errors) == W + 9);
    assert!(offset_of!(zext_stream_loss_t, reserved) == W + 10);
    assert!(offset_of!(zext_stream_loss_t, value) == 2 * W + 8);
    assert!(offset_of!(zext_stream_loss_t, value_len) == 3 * W + 8);
    assert!(size_of::<zext_stream_loss_t>() == 4 * W + 8);
};

impl zext_stream_loss_t {
    fn of(loss: &Loss<'_>) -> Self {
        let (value, value_len) = match loss.value {
            Some(value) => (value.as_ptr(), value.len()),
            None => (core::ptr::null(), 0),
        };
        Self {
            struct_size: core::mem::size_of::<Self>(),
            // A stream's number is below the table's length, which `new` holds to 32 bits.
            stream: loss.stream as u32,
            sender: loss.sender,
            errors: loss.errors,
            node_errors: loss.node_errors,
            reserved: [0; core::mem::size_of::<usize>() - 2],
            value,
            value_len,
        }
    }
}

/// Where a supervisor's two gates stand.
pub type zext_stream_phase_t = u8;
/// No poll has had a clock yet.
pub const ZEXT_STREAM_UNCLOCKED: zext_stream_phase_t = 0;
/// The start delay runs.
pub const ZEXT_STREAM_DELAYING: zext_stream_phase_t = 1;
/// The delay has passed and the condition does not hold: nothing is judged.
pub const ZEXT_STREAM_INACTIVE: zext_stream_phase_t = 2;
/// The delay has passed and the condition holds: every poll judges the streams.
pub const ZEXT_STREAM_ACTIVE: zext_stream_phase_t = 3;
/// What `zext_stream_supervisor_get_phase` answers for a null supervisor or the gravestone.
pub const ZEXT_STREAM_NO_SUPERVISOR: zext_stream_phase_t = 255;

/// What a loss carries: the build's `e2e-supervision-notify` policy.
pub type zext_stream_notify_t = u8;
/// A loss tells the stream and its counts.
pub const ZEXT_STREAM_NOTIFY_STATUS_ONLY: zext_stream_notify_t = 0;
/// A loss also hands back the stream's last payload.
pub const ZEXT_STREAM_NOTIFY_LAST_VALUE: zext_stream_notify_t = 1;
/// What `zext_stream_supervisor_get_notify` answers for a null supervisor or the gravestone.
pub const ZEXT_STREAM_NOTIFY_NO_SUPERVISOR: zext_stream_notify_t = 255;

/// An owned supervisor: the handle in its one word, null for the gravestone.
#[repr(C)]
pub struct zext_owned_stream_supervisor_t {
    pub(crate) handle: *mut c_void,
}

/// A loaned supervisor: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct zext_loaned_stream_supervisor_t {
    pub(crate) handle: *mut c_void,
}

/// A moved supervisor (pico's `z_moved_*_t` shape).
#[repr(C)]
pub struct zext_moved_stream_supervisor_t {
    pub(crate) _this: zext_owned_stream_supervisor_t,
}

impl zext_owned_stream_supervisor_t {
    fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
        }
    }
}

/// The program's loss closure, held while it is set: its drop runs once, when it is replaced or
/// cleared, or when the supervisor goes.
struct LossClosure(zext_owned_closure_stream_loss_t);

// SAFETY: the program hands the closure over to be called, and dropped, on the thread that polls.
unsafe impl Send for LossClosure {}

impl LossClosure {
    /// Take the program's moved closure and leave it null: `None` for a null pointer or a closure
    /// of no call, whose drop, when it has one, has run by then.
    ///
    /// # Safety
    /// `moved` is null or a moved closure of the program's.
    unsafe fn take(moved: *mut zext_moved_closure_stream_loss_t) -> Option<Self> {
        if moved.is_null() {
            return None;
        }
        let taken = Self(core::ptr::addr_of!((*moved)._this).read());
        zext_internal_closure_stream_loss_null(core::ptr::addr_of_mut!((*moved)._this));
        zext_internal_closure_stream_loss_check(&taken.0).then_some(taken)
    }

    /// Tell the program of `loss`.
    fn call(&self, loss: &zext_stream_loss_t) {
        let event = core::ptr::from_ref(loss).cast();
        // SAFETY: the closure the program handed over, and a loss that outlives the call.
        unsafe { zext_closure_stream_loss_call(zext_closure_stream_loss_loan(&self.0), event) };
    }
}

impl Drop for LossClosure {
    fn drop(&mut self) {
        // SAFETY: the closure this supervisor holds, ended once.
        unsafe { zext_closure_stream_loss_drop(zext_closure_stream_loss_move(&mut self.0)) };
    }
}

struct State {
    supervisor: StreamSupervisor<'static>,
    clock: Clock,
    callback: Option<LossClosure>,
}

/// The polling task's thread: the host's own, its record in a block of the heap its last end gives
/// back (`wz_host_sync::spawn_fn`), not in the supervisor's storage: a drop that cannot wait for
/// the task (one made from the task's own callback, which the drop's contract forbids) lets the
/// supervisor go while the task runs on.
#[cfg(feature = "multi-thread")]
type TaskThread = wz_host_sync::Thread;

/// Start the polling task's thread running `body`, or why there is none.
#[cfg(feature = "multi-thread")]
fn spawn_task(
    body: impl FnOnce() + Send + 'static,
) -> Result<TaskThread, wz_host_sync::ThreadRefused> {
    static POLLING: wz_host_sync::ThreadRole = wz_host_sync::ThreadRole::new("zext-stream");
    wz_host_sync::spawn_as(&POLLING, body)
}

/// The code a start of the polling task answers for a thread that was not started, as the read
/// task's start answers each.
#[cfg(feature = "multi-thread")]
fn refusal_code(refused: wz_host_sync::ThreadRefused) -> ZResult {
    match refused {
        wz_host_sync::ThreadRefused::NoRoom => crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY,
        wz_host_sync::ThreadRefused::NoThread => crate::os::answers::NO_THREAD,
    }
}

/// Wait for the task's thread to end.
#[cfg(feature = "multi-thread")]
fn join_task(thread: TaskThread) {
    thread.join();
}

/// Wait out one period, or less when told to stop: the stop flag after the wait.
#[cfg(feature = "multi-thread")]
fn wait_period(stopped: &ThreadsMutex<bool>, wake: &Condvar, period: core::time::Duration) -> bool {
    let (guard, _) = wake.wait_timeout_while(locked(stopped), period, |stop| !*stop);
    *guard
}

/// The state behind its lock, which knows its holder: the program's time base and closure run while
/// the lock is held, and a door they call has to tell that thread from any other. The lock's own
/// word says that a thread holds it, not which one.
struct Supervised {
    state: ThreadsMutex<State>,
    /// The holder's [`wz_host_sync::current_thread`], 0 while no thread holds the state. A thread
    /// reads it only to find itself, and it is itself that writes and clears its number, so no
    /// order with another thread's reads is asked of it.
    #[cfg(feature = "multi-thread")]
    holder: AtomicUsize,
    /// Whether the polling task is told to end, and its wake. They lie here, where the task holds
    /// them with the state it polls, so a start asks the heap for its thread's record alone. One
    /// pair serves every start: a task is started only after the one before it was joined
    /// ([`stop_task`]).
    #[cfg(feature = "multi-thread")]
    stopped: ThreadsMutex<bool>,
    #[cfg(feature = "multi-thread")]
    wake: Condvar,
}

impl Supervised {
    fn new(state: State) -> Self {
        Self {
            state: ThreadsMutex::for_threads(state),
            #[cfg(feature = "multi-thread")]
            holder: AtomicUsize::new(0),
            #[cfg(feature = "multi-thread")]
            stopped: ThreadsMutex::for_threads(false),
            #[cfg(feature = "multi-thread")]
            wake: Condvar::new(),
        }
    }

    fn hold(&self) -> Held<'_> {
        let state = locked(&self.state);
        #[cfg(feature = "multi-thread")]
        self.holder
            .store(wz_host_sync::current_thread(), Ordering::Relaxed);
        Held {
            #[cfg(feature = "multi-thread")]
            holder: &self.holder,
            state,
        }
    }

    /// Whether the calling thread holds the state: it is inside the time base or the closure.
    #[cfg(feature = "multi-thread")]
    fn held_here(&self) -> bool {
        self.holder.load(Ordering::Relaxed) == wz_host_sync::current_thread()
    }
}

/// A hold of the state ([`Supervised::hold`]), until it drops.
struct Held<'a> {
    #[cfg(feature = "multi-thread")]
    holder: &'a AtomicUsize,
    state: ThreadsMutexGuard<'a, State>,
}

impl core::ops::Deref for Held<'_> {
    type Target = State;

    fn deref(&self) -> &State {
        &self.state
    }
}

impl core::ops::DerefMut for Held<'_> {
    fn deref_mut(&mut self) -> &mut State {
        &mut self.state
    }
}

#[cfg(feature = "multi-thread")]
impl Drop for Held<'_> {
    fn drop(&mut self) {
        // The lock is still held: its guard drops after this body.
        self.holder.store(0, Ordering::Relaxed);
    }
}

struct Handle {
    state: Shared<Supervised>,
    #[cfg(feature = "multi-thread")]
    task: ThreadsMutex<Option<TaskThread>>,
}

/// The lock, taken as a panic left it: a panic inside a call was caught at the door, and the
/// table is written a row at a time.
fn locked<T>(lock: &ThreadsMutex<T>) -> ThreadsMutexGuard<'_, T> {
    lock.lock()
}

/// The policies a supervisor is made under: the one place its creator decides them. The build
/// defaults, until the process is handed a run-time document.
fn resolve_policy() -> SessionPolicy {
    SessionPolicy::defaults()
}

/// What a supervisor of `slot_count` streams lays in the program's storage under `notify`: a row per
/// stream and, under `last-value`, a cell of `value_cell` bytes behind them for each. `None` for a
/// size past what an object may take, `Z_EINVAL` for a count or a cell no supervisor is made with.
fn table_of(
    slot_count: usize,
    value_cell: usize,
    notify: Notify,
) -> Result<Option<Table>, ZResult> {
    // Both are numbers of 32 bits in the table.
    let counts = |number: usize| number != 0 && u32::try_from(number).is_ok();
    let cell = match notify {
        Notify::StatusOnly => 0,
        Notify::LastValue if counts(value_cell) => value_cell,
        Notify::LastValue => return Err(Z_EINVAL),
    };
    if !counts(slot_count) {
        return Err(Z_EINVAL);
    }
    let laid = || {
        let values = slot_count.checked_mul(cell)?;
        let rows = Layout::array::<StreamSlot>(slot_count).ok()?;
        let (whole, _) = rows.extend(Layout::array::<u8>(values).ok()?).ok()?;
        Some(Table { values, whole })
    };
    Ok(laid())
}

/// The table [`table_of`] answers.
struct Table {
    /// The bytes of its cells.
    values: usize,
    /// The whole of it.
    whole: Layout,
}

/// Poll the supervisor at its clock's time and tell the callback each loss. Returns how many.
fn poll_state(state: &Supervised) -> usize {
    let mut state = state.hold();
    let now = state.clock.now();
    let State {
        supervisor,
        callback,
        ..
    } = &mut *state;
    supervisor.poll(now, |loss| {
        if let Some(callback) = callback.as_ref() {
            callback.call(&zext_stream_loss_t::of(&loss));
        }
    })
}

/// The supervisor behind a loaned handle; `None` for a null pointer or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned supervisor of this library.
unsafe fn handle_of<'a>(this_: *const zext_loaned_stream_supervisor_t) -> Option<&'a Handle> {
    if this_.is_null() {
        return None;
    }
    let handle = (*this_).handle;
    if handle.is_null() {
        return None;
    }
    Some(&*handle.cast::<Handle>())
}

/// The code of a refusal to make a supervisor.
fn create_code(refusal: CreateRefused) -> ZResult {
    match refusal {
        CreateRefused::TooManySlots => Z_ERR_OVERFLOW,
        CreateRefused::DelayOutOfRange
        | CreateRefused::NoValueCell
        | CreateRefused::ValueCellTooLarge
        | CreateRefused::ValueStorageShort => Z_EINVAL,
    }
}

/// How many bytes of storage a supervisor of `slot_count` streams takes, wherever the storage begins,
/// written to `out`, which is 0 on every error: its rows and, under the build's `last-value`,
/// `slot_count` cells of `value_cell` bytes (not read under `status-only`).
///
/// Returns `Z_OK`; `Z_ERR_NULL` for a null `out`; `Z_EINVAL` for a `slot_count` of 0 or past
/// 2^32 - 1, and under `last-value` for such a `value_cell`; `Z_ERR_SYSTEM_OUT_OF_MEMORY` for a size
/// past what an object may take.
///
/// # Safety
/// `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_stream_supervisor_storage_size(
    slot_count: usize,
    value_cell: usize,
    out: *mut usize,
) -> ZResult {
    guarded(|| {
        let notify = resolve_policy().e2e_supervision_notify();
        let table = table_of(slot_count, value_cell, notify);
        size_into(
            out,
            table.map(|table| table.map(|table| Lent::told(table.whole))),
        )
    })
}

/// Make a supervisor of no stream yet, for `slot_count` streams, in the `len` bytes at `storage`: its
/// rows and, under the build's `last-value` policy, a cell of `value_cell` bytes for each. It judges
/// nothing until `start_delay_ms` after its first poll, and the condition holds until the program says
/// otherwise. It reads the time of `time_base`, which it holds until it is dropped, or the
/// library's monotonic clock when `time_base` is null.
///
/// `this_` holds the gravestone on every error. Returns `Z_ERR_NULL` for a null `this_` or
/// `storage`, or the gravestone of a time base; `ZEXT_ERR_UNSUPPORTED` for a time base in a build
/// without the time base's doors; `Z_EINVAL` for a `slot_count` or a `value_cell`
/// `zext_stream_supervisor_storage_size` refuses, a `len` short of what it answers, or a start delay
/// past 2147483647; `Z_ERR_OVERFLOW` for a `slot_count` past the streams the process's
/// `E2E_SUPERVISED_STREAMS` lends one supervisor; `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no
/// room for the supervisor; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is writable; `storage` is null or writable for `len` bytes, left to the supervisor until
/// it is dropped; `time_base` is null or a loan of a live time base.
#[no_mangle]
pub unsafe extern "C" fn zext_stream_supervisor_new_in(
    this_: *mut zext_owned_stream_supervisor_t,
    storage: *mut c_void,
    len: usize,
    slot_count: usize,
    value_cell: usize,
    start_delay_ms: u32,
    time_base: TimeBaseLoan,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        *this_ = zext_owned_stream_supervisor_t::null_value();
        let Some(mut storage) = Lent::new(storage, len) else {
            return Z_ERR_NULL;
        };
        let notify = resolve_policy().e2e_supervision_notify();
        let table = match table_of(slot_count, value_cell, notify) {
            Ok(table) => table,
            Err(code) => return code,
        };
        let clock = match Clock::of(time_base) {
            Ok(clock) => clock,
            Err(code) => return code,
        };
        let streams = match crate::door_reads::runtime_facts() {
            Ok(facts) => facts.e2e_supervised_streams,
            Err(code) => return code,
        };
        // A size past what an object may take is more than any storage has.
        let need = (table.as_ref()).map_or(usize::MAX, |table| Lent::told(table.whole));
        let parts = || {
            let table = table.filter(|table| storage.lay(table.whole).is_some())?;
            let rows = storage.carve(slot_count, || StreamSlot::EMPTY)?;
            Some((rows, storage.carve(table.values, || 0u8)?))
        };
        let Some((table, value_area)) = parts() else {
            return crate::ffi::short_storage(need, len);
        };
        let supervisor = match StreamSupervisor::new(
            table,
            value_area,
            value_cell,
            start_delay_ms,
            notify,
            streams,
        ) {
            Ok(supervisor) => supervisor,
            Err(refusal) => return create_code(refusal),
        };
        let state = State {
            supervisor,
            clock,
            callback: None,
        };
        let Ok(state) = Shared::try_boxed(Supervised::new(state)) else {
            return Z_ERR_SYSTEM_OUT_OF_MEMORY;
        };
        let handle = heap_box(|| Handle {
            state,
            #[cfg(feature = "multi-thread")]
            task: ThreadsMutex::for_threads(None),
        });
        match handle {
            Ok(handle) => {
                (*this_).handle = Box::into_raw(handle).cast::<c_void>();
                Z_OK
            }
            Err(_) => Z_ERR_SYSTEM_OUT_OF_MEMORY,
        }
    })
}

/// Supervise a stream of `period_ms` that may miss `factor` periods, sent by `sender` (an opaque
/// number of the program's, which `zext_stream_supervisor_set_sender_present` names), and write
/// its number to `out_stream` (which may be null). An `awaited` stream can time out before its
/// first reception; one that is not is supervised from its first. A stream of a sender marked
/// absent is absent with it.
///
/// Returns `Z_ERR_NULL` for a null supervisor or the gravestone; `Z_EINVAL` for a period or a
/// factor of 0, or a deadline past 2147483646 ms; `Z_ERR_OVERFLOW` when every row of
/// the table has its stream; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a mutably loaned supervisor; `out_stream` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_stream_supervisor_add(
    this_: *mut zext_loaned_stream_supervisor_t,
    period_ms: u32,
    factor: u16,
    sender: u32,
    awaited: bool,
    out_stream: *mut u32,
) -> ZResult {
    guarded(|| {
        let Some(handle) = handle_of(this_) else {
            return Z_ERR_NULL;
        };
        let added = handle
            .state
            .hold()
            .supervisor
            .add(period_ms, factor, sender, awaited);
        match added {
            Ok(stream) => {
                if !out_stream.is_null() {
                    // Below the table's length, which `new` holds to 32 bits.
                    *out_stream = stream as u32;
                }
                Z_OK
            }
            Err(AddRefused::DeadlineOutOfRange) => Z_EINVAL,
            Err(AddRefused::Full) => Z_ERR_OVERFLOW,
        }
    })
}

/// Stream `stream` was received now, carrying `payload` (`len` bytes; null with 0 for none), which
/// is kept under `last-value` and not read otherwise. A loss the stream was in is over.
///
/// Returns `Z_ERR_NULL` for a null supervisor, the gravestone or a null payload with a length;
/// `Z_EINVAL` for a stream there is none of; `Z_ERR_OVERFLOW` under `last-value` for a
/// payload longer than the value cell, the reception recorded and no value kept; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a loaned supervisor; `payload` is readable for `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_stream_supervisor_received(
    this_: *const zext_loaned_stream_supervisor_t,
    stream: u32,
    payload: *const u8,
    len: usize,
) -> ZResult {
    guarded(|| {
        let Some(handle) = handle_of(this_) else {
            return Z_ERR_NULL;
        };
        if payload.is_null() && len != 0 {
            return Z_ERR_NULL;
        }
        let payload: &[u8] = if len == 0 {
            &[]
        } else {
            core::slice::from_raw_parts(payload, len)
        };
        let mut state = handle.state.hold();
        let now = state.clock.now();
        match state.supervisor.received(stream as usize, now, payload) {
            Ok(()) => Z_OK,
            Err(ReceiveRefused::NoSuchStream) => Z_EINVAL,
            Err(ReceiveRefused::ValueTooLong) => Z_ERR_OVERFLOW,
        }
    })
}

/// Whether the program's condition holds (the supply is in range, the bus is up). Every poll reads
/// it; the streams are re-based each time it comes to hold after the start delay. It holds until
/// the program says otherwise. Returns `Z_ERR_NULL` for a null supervisor or the gravestone.
///
/// # Safety
/// `this_` is null or a mutably loaned supervisor.
#[no_mangle]
pub unsafe extern "C" fn zext_stream_supervisor_set_condition(
    this_: *mut zext_loaned_stream_supervisor_t,
    holds: bool,
) -> ZResult {
    guarded(|| {
        let Some(handle) = handle_of(this_) else {
            return Z_ERR_NULL;
        };
        handle.state.hold().supervisor.set_condition(holds);
        Z_OK
    })
}

/// Mark `sender` present or absent. Its streams are not judged while it is absent, and a loss one
/// of them was in is withdrawn without being told; once present again, their deadlines count from
/// now. The error counts are left as they are.
///
/// Returns `Z_ERR_NULL` for a null supervisor or the gravestone; `Z_EINVAL` when no stream was
/// added with that sender; `Z_OK` otherwise, also when the sender already was what it is marked.
///
/// # Safety
/// `this_` is null or a mutably loaned supervisor.
#[no_mangle]
pub unsafe extern "C" fn zext_stream_supervisor_set_sender_present(
    this_: *mut zext_loaned_stream_supervisor_t,
    sender: u32,
    present: bool,
) -> ZResult {
    guarded(|| {
        let Some(handle) = handle_of(this_) else {
            return Z_ERR_NULL;
        };
        let mut state = handle.state.hold();
        let now = state.clock.now();
        match state.supervisor.set_sender_present(sender, present, now) {
            Ok(()) => Z_OK,
            Err(UnknownSender) => Z_EINVAL,
        }
    })
}

/// Set the closure each loss is told to, or clear it with a null one (a null `callback`, or a
/// closure of no call). With none set a loss is still counted. The closure is taken on every path
/// and left null: the one it replaces is dropped once this door has let go of the supervisor's
/// lock, and on a refusal the closure handed over is dropped before this returns. Returns
/// `Z_ERR_NULL` for a null supervisor or the gravestone.
///
/// # Safety
/// `this_` is null or a mutably loaned supervisor; `callback` is null or a moved closure, safe to
/// call from any thread that polls for as long as it is set.
#[no_mangle]
pub unsafe extern "C" fn zext_stream_supervisor_set_callback(
    this_: *mut zext_loaned_stream_supervisor_t,
    callback: *mut zext_moved_closure_stream_loss_t,
) -> ZResult {
    guarded(|| {
        let callback = LossClosure::take(callback);
        let Some(handle) = handle_of(this_) else {
            return Z_ERR_NULL;
        };
        let replaced = core::mem::replace(&mut handle.state.hold().callback, callback);
        drop(replaced);
        Z_OK
    })
}

/// Look at every stream now and tell the callback once for each whose deadline has newly passed;
/// `out_told`, which may be null, receives how many. Returns `Z_ERR_NULL` for a null supervisor or
/// the gravestone, and `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a loaned supervisor; `out_told` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_stream_supervisor_poll(
    this_: *const zext_loaned_stream_supervisor_t,
    out_told: *mut usize,
) -> ZResult {
    guarded(|| {
        let Some(handle) = handle_of(this_) else {
            return Z_ERR_NULL;
        };
        let told = poll_state(&handle.state);
        if !out_told.is_null() {
            *out_told = told;
        }
        Z_OK
    })
}

/// Write the error count of stream `stream` to `out`. Returns `Z_ERR_NULL` for a null supervisor,
/// the gravestone or a null `out`; `Z_EINVAL` for a stream there is none of; `Z_OK`
/// otherwise.
///
/// # Safety
/// `this_` is null or a loaned supervisor; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_stream_supervisor_get_stream_errors(
    this_: *const zext_loaned_stream_supervisor_t,
    stream: u32,
    out: *mut u8,
) -> ZResult {
    guarded(|| {
        let Some(handle) = handle_of(this_) else {
            return Z_ERR_NULL;
        };
        if out.is_null() {
            return Z_ERR_NULL;
        }
        match handle
            .state
            .hold()
            .supervisor
            .stream_errors(stream as usize)
        {
            Some(errors) => {
                *out = errors;
                Z_OK
            }
            None => Z_EINVAL,
        }
    })
}

/// The node's error count: every loss told since the last activation, stopping at 255. 0 for a
/// null supervisor or the gravestone.
///
/// # Safety
/// `this_` is null or a loaned supervisor.
#[no_mangle]
pub unsafe extern "C" fn zext_stream_supervisor_get_node_errors(
    this_: *const zext_loaned_stream_supervisor_t,
) -> u8 {
    guard_val(|| match handle_of(this_) {
        Some(handle) => handle.state.hold().supervisor.node_errors(),
        None => 0,
    })
}

/// Where the two gates stand: `ZEXT_STREAM_UNCLOCKED`, `_DELAYING`, `_INACTIVE` or `_ACTIVE`, or
/// `ZEXT_STREAM_NO_SUPERVISOR`.
///
/// # Safety
/// `this_` is null or a loaned supervisor.
#[no_mangle]
pub unsafe extern "C" fn zext_stream_supervisor_get_phase(
    this_: *const zext_loaned_stream_supervisor_t,
) -> zext_stream_phase_t {
    guard_val(|| {
        let Some(handle) = handle_of(this_) else {
            return ZEXT_STREAM_NO_SUPERVISOR;
        };
        match handle.state.hold().supervisor.phase() {
            Phase::Unclocked => ZEXT_STREAM_UNCLOCKED,
            Phase::Delaying => ZEXT_STREAM_DELAYING,
            Phase::Inactive => ZEXT_STREAM_INACTIVE,
            Phase::Active => ZEXT_STREAM_ACTIVE,
        }
    })
}

/// What a loss of this supervisor carries: `ZEXT_STREAM_NOTIFY_STATUS_ONLY` or
/// `_LAST_VALUE`, the build's `e2e-supervision-notify` policy when it was made, or
/// `ZEXT_STREAM_NOTIFY_NO_SUPERVISOR`.
///
/// # Safety
/// `this_` is null or a loaned supervisor.
#[no_mangle]
pub unsafe extern "C" fn zext_stream_supervisor_get_notify(
    this_: *const zext_loaned_stream_supervisor_t,
) -> zext_stream_notify_t {
    guard_val(|| {
        let Some(handle) = handle_of(this_) else {
            return ZEXT_STREAM_NOTIFY_NO_SUPERVISOR;
        };
        match handle.state.hold().supervisor.notify() {
            Notify::StatusOnly => ZEXT_STREAM_NOTIFY_STATUS_ONLY,
            Notify::LastValue => ZEXT_STREAM_NOTIFY_LAST_VALUE,
        }
    })
}

/// Have the library poll every `period_ms` on a task of its own, for a program that does not poll
/// on its own cadence. The callback then runs on that task. It runs until
/// `zext_stream_supervisor_stop_task` or the drop.
///
/// Returns `Z_ERR_NULL` for a null supervisor or the gravestone; `Z_EINVAL` for a period of 0
/// or when a task already polls this supervisor; `Z_ERR_SYSTEM_TASK_FAILED` when the host gave no
/// thread, as `z_task_init` answers; `Z_ERR_SYSTEM_OUT_OF_MEMORY` when the heap has no room for the
/// thread's record; `Z_ERR_GENERIC` from the callback or the time base while another thread starts
/// or stops the task, which is not waited for there; `Z_OK` otherwise.
///
/// # Safety
/// `this_` is null or a loaned supervisor.
#[cfg(feature = "multi-thread")]
#[no_mangle]
pub unsafe extern "C" fn zext_stream_supervisor_start_task(
    this_: *const zext_loaned_stream_supervisor_t,
    period_ms: u32,
) -> ZResult {
    guarded(|| {
        let Some(handle) = handle_of(this_) else {
            return Z_ERR_NULL;
        };
        if period_ms == 0 {
            return Z_EINVAL;
        }
        let Some(mut task) = task_slot(handle) else {
            return Z_ERR_GENERIC;
        };
        if task.is_some() {
            return Z_EINVAL;
        }
        *locked(&handle.state.stopped) = false;
        let state = handle.state.clone();
        let period = core::time::Duration::from_millis(u64::from(period_ms));
        let spawned = spawn_task(move || {
            while !wait_period(&state.stopped, &state.wake, period) {
                poll_state(&state);
            }
        });
        match spawned {
            Ok(thread) => {
                *task = Some(thread);
                Z_OK
            }
            Err(refused) => refusal_code(refused),
        }
    })
}

/// Stop the task that polls: `Z_OK` says the task has ended, and no poll of it runs after, to each
/// thread that stops it, however many do at once, and also when none runs. Returns
/// `Z_ERR_NULL` for a null supervisor or the gravestone; `Z_ERR_GENERIC` when a task runs and the
/// call comes from the callback or the time base, whichever thread they run on: the task may be that
/// thread, or be waiting for it. The refusal stops nothing.
///
/// # Safety
/// `this_` is null or a loaned supervisor.
#[cfg(feature = "multi-thread")]
#[no_mangle]
pub unsafe extern "C" fn zext_stream_supervisor_stop_task(
    this_: *const zext_loaned_stream_supervisor_t,
) -> ZResult {
    guarded(|| {
        let Some(handle) = handle_of(this_) else {
            return Z_ERR_NULL;
        };
        stop_task(handle)
    })
}

/// The task's slot of `handle`, which a stop holds until the task has ended. `None` inside the time
/// base or the closure while another thread holds it: that thread may wait for a task which is this
/// thread or waits for it, so nothing is waited for there.
#[cfg(feature = "multi-thread")]
fn task_slot(handle: &Handle) -> Option<ThreadsMutexGuard<'_, Option<TaskThread>>> {
    if handle.state.held_here() {
        handle.task.try_lock()
    } else {
        Some(locked(&handle.task))
    }
}

/// Stop and join the task of `handle`, when one runs. The task's slot is held until the task has
/// ended, so a second thread's stop waits there for the same end, and its release is the wake.
#[cfg(feature = "multi-thread")]
fn stop_task(handle: &Handle) -> ZResult {
    let Some(mut slot) = task_slot(handle) else {
        return Z_ERR_GENERIC;
    };
    if slot.is_some() && handle.state.held_here() {
        return Z_ERR_GENERIC;
    }
    if let Some(thread) = slot.take() {
        *locked(&handle.state.stopped) = true;
        handle.state.wake.notify_all();
        join_task(thread);
    }
    Z_OK
}

/// Borrow a supervisor. The loaned form has the owned layout, so this is a pointer cast.
///
/// # Safety
/// `this_` is null or an owned supervisor.
#[no_mangle]
pub unsafe extern "C" fn zext_stream_supervisor_loan(
    this_: *const zext_owned_stream_supervisor_t,
) -> *const zext_loaned_stream_supervisor_t {
    this_.cast::<zext_loaned_stream_supervisor_t>()
}

/// Borrow a supervisor mutably, for a door that changes what the program set (an add, a setter).
/// A pointer cast, as the loan is.
///
/// # Safety
/// `this_` is null or an owned supervisor.
#[no_mangle]
pub unsafe extern "C" fn zext_stream_supervisor_loan_mut(
    this_: *mut zext_owned_stream_supervisor_t,
) -> *mut zext_loaned_stream_supervisor_t {
    this_.cast::<zext_loaned_stream_supervisor_t>()
}

/// The moved form of a supervisor, for `zext_stream_supervisor_drop`: a cast, which nulls
/// nothing.
///
/// # Safety
/// `this_` is null or an owned supervisor.
#[no_mangle]
pub unsafe extern "C" fn zext_stream_supervisor_move(
    this_: *mut zext_owned_stream_supervisor_t,
) -> *mut zext_moved_stream_supervisor_t {
    this_.cast::<zext_moved_stream_supervisor_t>()
}

/// Release a supervisor and leave the gravestone: its task, when one runs, is stopped first, and
/// the program's storage is its own again once this returns, as is the time base's hold, and the
/// loss closure's drop has run. A second drop, and a drop of the gravestone, do nothing. Not from
/// the loss closure or the time base.
///
/// # Safety
/// `this_` is null or a moved supervisor.
#[no_mangle]
pub unsafe extern "C" fn zext_stream_supervisor_drop(this_: *mut zext_moved_stream_supervisor_t) {
    crate::abi::owned_row!(drop zext_owned_stream_supervisor_t, zext_stream_supervisor_drop);
    crate::abi::obj_drop(this_.cast(), <zext_owned_stream_supervisor_t>::facts());
}

/// Let go of the supervisor a live handle holds, its task stopped first.
///
/// # Safety
/// `handle` is a live handle of the type, let go of once.
unsafe fn free_supervisor(handle: *mut c_void) {
    let handle = Box::from_raw(handle.cast::<Handle>());
    #[cfg(feature = "multi-thread")]
    let _ = stop_task(&handle);
    drop(handle);
}

crate::abi::impl_type_facts!(
    zext_owned_stream_supervisor_t,
    Some(free_supervisor as unsafe fn(*mut c_void))
);

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_stream_supervisor_null(
    this_: *mut zext_owned_stream_supervisor_t,
) {
    crate::abi::owned_row!(
        null zext_owned_stream_supervisor_t,
        zext_internal_stream_supervisor_null,
    );
    if !this_.is_null() {
        *this_ = zext_owned_stream_supervisor_t::null_value();
    }
}

/// Whether the slot holds a supervisor.
///
/// # Safety
/// `this_` is null or an owned supervisor.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_stream_supervisor_check(
    this_: *const zext_owned_stream_supervisor_t,
) -> bool {
    crate::abi::owned_row!(
        check zext_owned_stream_supervisor_t,
        zext_internal_stream_supervisor_check,
    );
    guard_val(|| !this_.is_null() && !(*this_).handle.is_null())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "multi-thread")]
    use alloc::sync::Arc;
    use wz_host_test_support::program_storage::ProgramStorage;

    /// As much storage as a supervisor of `slots` streams and cells of `cell` bytes takes, from an odd
    /// address on.
    fn storage(slots: usize, cell: usize) -> ProgramStorage {
        let mut bytes = 0;
        // SAFETY: a writable count.
        let code = unsafe { zext_stream_supervisor_storage_size(slots, cell, &mut bytes) };
        assert_eq!(code, Z_OK);
        ProgramStorage::holding(bytes, 1)
    }

    /// The storage told is the rows, 20 bytes each on an alignment of 4, and under `last-value` their
    /// cells, with what the alignment may skip; a count or a cell of 0 or past 32 bits is none, and a
    /// size past the address space is no size. Turned red by a cell counted under `status-only` or
    /// left out under `last-value`, or a number the table cannot hold taken.
    #[test]
    fn a_table_is_its_rows_and_the_cells_the_policy_keeps() {
        let told = |slots, cell, notify| {
            table_of(slots, cell, notify)
                .map(|table| table.map(|table| (table.values, Lent::told(table.whole))))
        };
        assert_eq!(told(3, 8, Notify::StatusOnly), Ok(Some((0, 63))));
        assert_eq!(told(3, 0, Notify::StatusOnly), Ok(Some((0, 63))));
        assert_eq!(told(3, 8, Notify::LastValue), Ok(Some((24, 87))));
        assert_eq!(told(3, 0, Notify::LastValue), Err(Z_EINVAL));
        assert_eq!(told(0, 8, Notify::StatusOnly), Err(Z_EINVAL));
        #[cfg(target_pointer_width = "64")]
        {
            let past = u32::MAX as usize + 1;
            assert_eq!(told(past, 8, Notify::StatusOnly), Err(Z_EINVAL));
            assert_eq!(told(3, past, Notify::LastValue), Err(Z_EINVAL));
        }
        let most = u32::MAX as usize;
        assert_eq!(told(most, most, Notify::LastValue), Ok(None));
    }

    /// The polling task runs on a thread of `wz-host-sync`'s, in a build with `std` as without
    /// it: the body reads itself as the task's thread, and the caller does not. Turned red by a
    /// task started on `std`'s threads, whose number the host's call does not answer.
    #[cfg(feature = "multi-thread")]
    #[test]
    fn the_polling_task_is_a_thread_of_the_host() {
        let seen = Arc::new(ThreadsMutex::for_threads(None::<usize>));
        let thread = {
            let seen = Arc::clone(&seen);
            spawn_task(move || *seen.lock() = Some(wz_host_sync::current_thread()))
                .expect("a host gives a thread")
        };
        let id = thread.id();
        assert_ne!(
            id,
            wz_host_sync::current_thread(),
            "the caller is not the task"
        );
        join_task(thread);
        assert_eq!(
            *seen.lock(),
            Some(id),
            "the body ran on the task's own thread"
        );
    }

    /// A start whose thread the host did not give and one whose record the heap has no room for are
    /// two answers, by zenoh-pico's own numbers. Turned red by either answered as the other or as a
    /// generic failure.
    #[cfg(feature = "multi-thread")]
    #[test]
    fn each_refusal_of_the_tasks_thread_answers_its_code() {
        use wz_host_sync::ThreadRefused;
        assert_eq!(refusal_code(ThreadRefused::NoThread), -79);
        assert_eq!(refusal_code(ThreadRefused::NoRoom), -78);
    }

    /// Each allocation a start of the task asks for, refused alone, is answered as the header says a
    /// full heap is: the code, no task that holds the supervisor's state, and a start that has room
    /// then runs one. Turned red by an allocation that ends the program when it is refused, one
    /// answered by another code, or a refused start that leaves its task's slot taken.
    #[cfg(feature = "multi-thread")]
    #[test]
    fn a_start_of_the_task_answers_each_allocation_it_is_refused() {
        let storage = storage(1, 8);
        let mut owned = zext_owned_stream_supervisor_t::null_value();
        // SAFETY: the storage and the supervisor outlive every use of them here.
        let handle = unsafe {
            assert_eq!(
                zext_stream_supervisor_new_in(
                    &mut owned,
                    storage.at(),
                    storage.bytes(),
                    1,
                    8,
                    0,
                    core::ptr::null(),
                ),
                Z_OK
            );
            &*owned.handle.cast_const().cast::<Handle>()
        };
        // SAFETY: as above.
        let start = || unsafe {
            zext_stream_supervisor_start_task(zext_stream_supervisor_loan(&owned), 1000)
        };
        let mut refusals = 0;
        loop {
            let (code, reached) = crate::test_heap::refused_at(refusals, start);
            if !reached {
                assert_eq!(code, Z_OK, "every allocation was given");
                assert_eq!(stop_task(handle), Z_OK);
                break;
            }
            assert_eq!(code, -78, "allocation {refusals} refused");
            assert_eq!(Shared::holders(&handle.state), 1, "no task holds it");
            assert_eq!(start(), Z_OK, "there is room again");
            assert_eq!(stop_task(handle), Z_OK);
            refusals += 1;
        }
        assert!(refusals > 0, "the thread's record is the heap's");
        // SAFETY: as above.
        unsafe { zext_stream_supervisor_drop(zext_stream_supervisor_move(&mut owned)) };
    }

    /// While a thread holds the state, as the time base and the closure do on whichever thread calls
    /// them, that thread is refused the stop of the task and another is not; with no task there is
    /// nothing to refuse. Turned red by a hold that does not name its thread, one that keeps the name
    /// past its release, or a refusal that asks for no task.
    #[cfg(feature = "multi-thread")]
    #[test]
    fn a_holder_of_the_state_is_refused_the_stop_of_the_task() {
        let storage = storage(1, 8);
        let mut owned = zext_owned_stream_supervisor_t::null_value();
        // SAFETY: the storage and the supervisor outlive every use of them here.
        let handle = unsafe {
            assert_eq!(
                zext_stream_supervisor_new_in(
                    &mut owned,
                    storage.at(),
                    storage.bytes(),
                    1,
                    8,
                    0,
                    core::ptr::null(),
                ),
                Z_OK
            );
            &*owned.handle.cast_const().cast::<Handle>()
        };
        {
            let _held = handle.state.hold();
            assert_eq!(stop_task(handle), Z_OK, "no task runs");
        }
        let loaned = unsafe { zext_stream_supervisor_loan(&owned) };
        assert_eq!(
            unsafe { zext_stream_supervisor_start_task(loaned, 1) },
            Z_OK
        );
        {
            let _held = handle.state.hold();
            assert_eq!(stop_task(handle), Z_ERR_GENERIC);
            let here = handle.state.holder.swap(usize::MAX, Ordering::Relaxed);
            assert!(!handle.state.held_here(), "another thread's hold");
            handle.state.holder.store(here, Ordering::Relaxed);
        }
        assert_eq!(stop_task(handle), Z_OK, "nothing is held");
        unsafe { zext_stream_supervisor_drop(zext_stream_supervisor_move(&mut owned)) };
    }

    /// The polling task's thread names itself by its role and a count of two hexadecimal digits
    /// where `thread-names` is on, and keeps the name of the thread that started it where it is
    /// off, as zenoh-pico's tasks are started with no name. The count is the role's in the whole
    /// process, which the other tests' tasks move, so only its shape is read. Turned red by a task
    /// started with no role, a role named otherwise, or a thread named in a build without the
    /// feature.
    #[cfg(all(feature = "multi-thread", target_os = "linux"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "a thread the interpreter starts takes no name from the thread that starts it, as one the kernel starts does"
    )]
    fn the_polling_task_is_named_by_its_role_only_where_thread_names_is_on() {
        fn own_name() -> [u8; 16] {
            let mut name = [0u8; 16];
            // SAFETY: the call writes at most 16 bytes, NUL-ended, into the buffer.
            unsafe { libc::prctl(libc::PR_GET_NAME, name.as_mut_ptr()) };
            name
        }
        let seen = Arc::new(ThreadsMutex::for_threads([0u8; 16]));
        let thread = {
            let seen = Arc::clone(&seen);
            spawn_task(move || *seen.lock() = own_name()).expect("a host gives a thread")
        };
        join_task(thread);
        let name = *seen.lock();
        if cfg!(feature = "thread-names") {
            assert_eq!(&name[..12], b"zext-stream-", "{name:?}");
            assert!(
                name[12..14].iter().all(u8::is_ascii_hexdigit) && name[14] == 0,
                "two hexadecimal digits and the NUL: {name:?}"
            );
        } else {
            assert_eq!(name, own_name(), "the maker's name");
        }
    }

    /// Every loss the library hands the callback states its own size, so a program reads each
    /// member of this layout, and none a later header appends past it. Turned red by a loss whose
    /// `struct_size` leaves a member of this layout out, or one that claims more bytes than the
    /// library filled.
    #[test]
    fn a_loss_states_the_bytes_the_library_filled() {
        use core::mem::{offset_of, size_of};
        let value = [1u8, 2, 3];
        let told = zext_stream_loss_t::of(&Loss {
            stream: 2,
            sender: 9,
            errors: 1,
            node_errors: 1,
            value: Some(&value),
        });
        assert_eq!(told.struct_size, size_of::<zext_stream_loss_t>());
        assert!(
            offset_of!(zext_stream_loss_t, value_len) + size_of::<usize>() <= told.struct_size,
            "every member is filled"
        );
        assert_eq!(
            (told.stream, told.value_len, told.reserved),
            (2, 3, [0; core::mem::size_of::<usize>() - 2])
        );
    }

    /// A loss is sized by its first field, a `size_t`, its last
    /// field ending the struct, so a field a later build appends lies past every byte this build
    /// fills. Turned red by a field put before `struct_size`, or a `struct_size` narrower than
    /// a word.
    #[test]
    fn a_loss_has_the_layout_the_header_declares() {
        use core::mem::{offset_of, size_of};
        let word = size_of::<usize>();
        assert_eq!(offset_of!(zext_stream_loss_t, struct_size), 0);
        assert_eq!(offset_of!(zext_stream_loss_t, stream), word);
        assert_eq!(offset_of!(zext_stream_loss_t, sender), word + 4);
        assert_eq!(offset_of!(zext_stream_loss_t, errors), word + 8);
        assert_eq!(offset_of!(zext_stream_loss_t, node_errors), word + 9);
        assert_eq!(offset_of!(zext_stream_loss_t, reserved), word + 10);
        let value = (word + 12).next_multiple_of(word);
        assert_eq!(offset_of!(zext_stream_loss_t, value), value);
        assert_eq!(offset_of!(zext_stream_loss_t, value_len), value + word);
        assert_eq!(size_of::<zext_stream_loss_t>(), value + 2 * word);
    }

    #[test]
    fn a_null_supervisor_and_null_storage_are_refused_by_name() {
        unsafe {
            let storage = storage(1, 8);
            let made = |this_, at, len, slots| {
                zext_stream_supervisor_new_in(this_, at, len, slots, 8, 0, core::ptr::null())
            };
            let mut owned = zext_owned_stream_supervisor_t::null_value();
            let (at, len) = (storage.at(), storage.bytes());
            assert_eq!(made(core::ptr::null_mut(), at, len, 1), Z_ERR_NULL);
            assert_eq!(made(&mut owned, core::ptr::null_mut(), len, 1), Z_ERR_NULL);
            assert_eq!(made(&mut owned, at, len, 0), Z_EINVAL);
            assert_eq!(made(&mut owned, at, len - 1, 1), Z_EINVAL);
            assert_eq!(made(&mut owned, at, len, 2), Z_EINVAL);
            assert!(storage.is_untouched(), "a refused call writes nothing");
            assert!(!zext_internal_stream_supervisor_check(&owned));
            let loaned = zext_stream_supervisor_loan(&owned);
            assert_eq!(
                zext_stream_supervisor_poll(loaned, core::ptr::null_mut()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_stream_supervisor_get_phase(core::ptr::null()),
                ZEXT_STREAM_NO_SUPERVISOR
            );
            assert_eq!(
                zext_stream_supervisor_get_notify(core::ptr::null()),
                ZEXT_STREAM_NOTIFY_NO_SUPERVISOR
            );
            assert_eq!(zext_stream_supervisor_get_node_errors(loaned), 0);
            zext_stream_supervisor_drop(zext_stream_supervisor_move(&mut owned));
        }
    }

    /// How often one closure was called and dropped.
    #[derive(Default)]
    struct Tally {
        calls: core::sync::atomic::AtomicUsize,
        drops: core::sync::atomic::AtomicUsize,
    }

    impl Tally {
        fn read(&self) -> (usize, usize) {
            use core::sync::atomic::Ordering::SeqCst;
            (self.calls.load(SeqCst), self.drops.load(SeqCst))
        }
    }

    unsafe extern "C" fn tally_call(
        _loss: *const crate::closures::zext_stream_loss_t,
        context: *mut c_void,
    ) {
        let tally = &*context.cast_const().cast::<Tally>();
        tally
            .calls
            .fetch_add(1, core::sync::atomic::Ordering::SeqCst);
    }

    unsafe extern "C" fn tally_drop(context: *mut c_void) {
        let tally = &*context.cast_const().cast::<Tally>();
        tally
            .drops
            .fetch_add(1, core::sync::atomic::Ordering::SeqCst);
    }

    /// A loss closure that tells `tally`.
    fn closure_of(tally: &Tally) -> zext_owned_closure_stream_loss_t {
        // SAFETY: all-zero bytes are the null closure, which the door then writes.
        let mut closure: zext_owned_closure_stream_loss_t = unsafe { core::mem::zeroed() };
        let context = core::ptr::from_ref(tally).cast_mut().cast::<c_void>();
        // SAFETY: a local closure, and a tally that outlives every use of it in the test.
        let made = unsafe {
            crate::closures::zext_closure_stream_loss(
                &mut closure,
                Some(tally_call),
                Some(tally_drop),
                context,
            )
        };
        assert_eq!(made, Z_OK);
        closure
    }

    /// A supervisor of two streams on `time_base`, in `storage`.
    fn made(storage: &ProgramStorage, time_base: TimeBaseLoan) -> zext_owned_stream_supervisor_t {
        let mut owned = zext_owned_stream_supervisor_t::null_value();
        // SAFETY: storage the test keeps for the supervisor's life.
        let code = unsafe {
            zext_stream_supervisor_new_in(
                &mut owned,
                storage.at(),
                storage.bytes(),
                2,
                8,
                0,
                time_base,
            )
        };
        assert_eq!(code, Z_OK);
        owned
    }

    /// The loss closure is taken on every path and dropped once: on a refusal before the door
    /// returns, when another replaces it or a null one clears it, and with the supervisor; the
    /// program's closure is left null each time. Turned red by a door that leaves the program's
    /// closure set, drops the replaced one twice or never, or keeps a cleared one.
    #[test]
    fn the_loss_closure_is_taken_on_every_path_and_dropped_once() {
        let (first, second, third) = (Tally::default(), Tally::default(), Tally::default());
        let storage = storage(2, 8);
        unsafe {
            let mut refused = closure_of(&first);
            assert_eq!(
                zext_stream_supervisor_set_callback(
                    core::ptr::null_mut(),
                    zext_closure_stream_loss_move(&mut refused)
                ),
                Z_ERR_NULL
            );
            assert_eq!(first.read(), (0, 1), "a refusal drops the closure");
            assert!(!zext_internal_closure_stream_loss_check(&refused));

            let mut owned = made(&storage, core::ptr::null());
            let this = zext_stream_supervisor_loan_mut(&mut owned);
            assert_eq!(
                this.cast_const(),
                zext_stream_supervisor_loan(&owned),
                "the mutable loan is the loan"
            );
            let mut set = closure_of(&second);
            assert_eq!(
                zext_stream_supervisor_set_callback(this, zext_closure_stream_loss_move(&mut set)),
                Z_OK
            );
            assert!(!zext_internal_closure_stream_loss_check(&set), "taken");
            assert_eq!(second.read(), (0, 0), "held, not dropped");
            let mut next = closure_of(&third);
            assert_eq!(
                zext_stream_supervisor_set_callback(this, zext_closure_stream_loss_move(&mut next)),
                Z_OK
            );
            assert_eq!(second.read(), (0, 1), "the replaced closure is dropped");
            assert_eq!(
                zext_stream_supervisor_set_callback(this, core::ptr::null_mut()),
                Z_OK
            );
            assert_eq!(third.read(), (0, 1), "a null closure clears the set one");
            let mut last = closure_of(&first);
            assert_eq!(
                zext_stream_supervisor_set_callback(this, zext_closure_stream_loss_move(&mut last)),
                Z_OK
            );
            zext_stream_supervisor_drop(zext_stream_supervisor_move(&mut owned));
            assert_eq!(
                first.read(),
                (0, 2),
                "the supervisor's drop drops its closure"
            );
        }
    }

    /// A supervisor reads the program's time base, which it holds until it is dropped: a loss is
    /// told when the program's time passes the deadline, though the program dropped its own
    /// reference first, and the program's drop of the time base runs with the supervisor's.
    /// Turned red by a supervisor that reads another clock, or one that does not hold the time
    /// base it reads.
    #[cfg(feature = "time-base")]
    #[test]
    fn a_supervisor_judges_by_the_time_base_it_holds() {
        use crate::time_base::{
            zext_owned_time_base_t, zext_time_base_drop, zext_time_base_loan, zext_time_base_move,
            zext_time_base_new_in, zext_time_base_storage_size, zext_time_base_t,
        };
        use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst};

        struct Program {
            now_ns: AtomicU64,
            dropped: AtomicUsize,
        }
        unsafe extern "C" fn now_ns(context: *mut c_void) -> u64 {
            (*context.cast_const().cast::<Program>())
                .now_ns
                .load(SeqCst)
        }
        unsafe extern "C" fn dropped(context: *mut c_void) {
            (*context.cast_const().cast::<Program>())
                .dropped
                .fetch_add(1, SeqCst);
        }

        let program = Program {
            now_ns: AtomicU64::new(1_000_000_000),
            dropped: AtomicUsize::new(0),
        };
        let calls = zext_time_base_t {
            struct_size: core::mem::size_of::<zext_time_base_t>(),
            context: core::ptr::from_ref(&program).cast_mut().cast::<c_void>(),
            now_ns: Some(now_ns),
            drop: Some(dropped),
        };
        let tally = Tally::default();
        let storage = storage(2, 8);
        unsafe {
            let hold = ProgramStorage::leaked(zext_time_base_storage_size);
            let mut time_base: zext_owned_time_base_t = core::mem::zeroed();
            assert_eq!(
                zext_time_base_new_in(&mut time_base, hold.at(), hold.bytes(), &calls),
                Z_OK
            );
            let mut owned = made(&storage, zext_time_base_loan(&time_base));
            zext_time_base_drop(zext_time_base_move(&mut time_base));
            assert_eq!(program.dropped.load(SeqCst), 0, "the supervisor holds it");
            let this = zext_stream_supervisor_loan_mut(&mut owned);
            let mut closure = closure_of(&tally);
            assert_eq!(
                zext_stream_supervisor_set_callback(
                    this,
                    zext_closure_stream_loss_move(&mut closure)
                ),
                Z_OK
            );
            // A deadline of 10 ms, from the activation at the program's 1000 ms.
            assert_eq!(
                zext_stream_supervisor_add(this, 10, 1, 4, true, core::ptr::null_mut()),
                Z_OK
            );
            let mut told = usize::MAX;
            assert_eq!(zext_stream_supervisor_poll(this, &mut told), Z_OK);
            assert_eq!(
                (told, zext_stream_supervisor_get_phase(this)),
                (0, ZEXT_STREAM_ACTIVE)
            );
            program.now_ns.store(1_010_000_000, SeqCst);
            assert_eq!(zext_stream_supervisor_poll(this, &mut told), Z_OK);
            assert_eq!(told, 0, "at the deadline, not past it");
            program.now_ns.store(1_011_000_000, SeqCst);
            assert_eq!(zext_stream_supervisor_poll(this, &mut told), Z_OK);
            assert_eq!((told, tally.read()), (1, (1, 0)));
            zext_stream_supervisor_drop(zext_stream_supervisor_move(&mut owned));
            assert_eq!(
                program.dropped.load(SeqCst),
                1,
                "the last hold went with it"
            );
            assert_eq!(tally.read(), (1, 1));
        }
    }

    /// In a build without the time base's doors no program can make a time base, so any pointer
    /// to one is refused by name and the supervisor is not made. Turned red by a door that reads
    /// the pointer, or one that makes a supervisor on another clock in its place.
    #[cfg(not(feature = "time-base"))]
    #[test]
    fn a_time_base_in_a_build_without_one_is_refused() {
        let storage = storage(2, 8);
        let mut owned = zext_owned_stream_supervisor_t::null_value();
        let foreign: TimeBaseLoan = core::ptr::NonNull::<u8>::dangling()
            .as_ptr()
            .cast_const()
            .cast();
        // SAFETY: storage the test keeps; the pointer is refused before it is read.
        let code = unsafe {
            zext_stream_supervisor_new_in(
                &mut owned,
                storage.at(),
                storage.bytes(),
                2,
                8,
                0,
                foreign,
            )
        };
        assert_eq!(code, crate::result::ZEXT_ERR_UNSUPPORTED);
        // SAFETY: a local owned supervisor.
        assert!(!unsafe { zext_internal_stream_supervisor_check(&owned) });
    }

    /// Every door of a supervisor's state answers a null supervisor and the gravestone as its
    /// header says: `Z_ERR_NULL`, 0 for the node's count, `ZEXT_STREAM_NO_SUPERVISOR` and
    /// `ZEXT_STREAM_NOTIFY_NO_SUPERVISOR` for the two codes, and writes nothing through its
    /// out-parameter. Turned red by a door that reads past a handle there is none of, or that
    /// answers another code for it.
    #[test]
    fn every_door_answers_a_null_supervisor_and_the_gravestone() {
        unsafe {
            let mut gravestone = zext_owned_stream_supervisor_t::null_value();
            let mutable: [*mut zext_loaned_stream_supervisor_t; 2] = [
                core::ptr::null_mut(),
                zext_stream_supervisor_loan_mut(&mut gravestone),
            ];
            for this_ in mutable {
                let mut stream = 7u32;
                assert_eq!(
                    zext_stream_supervisor_add(this_, 10, 2, 1, false, &mut stream),
                    Z_ERR_NULL
                );
                assert_eq!(stream, 7, "a refused add writes no number");
                assert_eq!(
                    zext_stream_supervisor_set_condition(this_, true),
                    Z_ERR_NULL
                );
                assert_eq!(
                    zext_stream_supervisor_set_sender_present(this_, 1, true),
                    Z_ERR_NULL
                );
                assert_eq!(
                    zext_stream_supervisor_set_callback(this_, core::ptr::null_mut()),
                    Z_ERR_NULL
                );
            }
            let shared: [*const zext_loaned_stream_supervisor_t; 2] =
                [core::ptr::null(), zext_stream_supervisor_loan(&gravestone)];
            for this_ in shared {
                assert_eq!(
                    zext_stream_supervisor_received(this_, 0, core::ptr::null(), 0),
                    Z_ERR_NULL
                );
                let mut told = 7usize;
                assert_eq!(zext_stream_supervisor_poll(this_, &mut told), Z_ERR_NULL);
                assert_eq!(told, 7, "a refused poll writes no count");
                let mut errors = 7u8;
                assert_eq!(
                    zext_stream_supervisor_get_stream_errors(this_, 0, &mut errors),
                    Z_ERR_NULL
                );
                assert_eq!(errors, 7, "a refused read writes no count");
                assert_eq!(zext_stream_supervisor_get_node_errors(this_), 0);
                assert_eq!(
                    zext_stream_supervisor_get_phase(this_),
                    ZEXT_STREAM_NO_SUPERVISOR
                );
                assert_eq!(
                    zext_stream_supervisor_get_notify(this_),
                    ZEXT_STREAM_NOTIFY_NO_SUPERVISOR
                );
            }
        }
    }
}
