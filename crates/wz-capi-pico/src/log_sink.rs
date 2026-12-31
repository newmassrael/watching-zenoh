// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_log_set_callback` and `zext_log_set_level`: the library's own log handed to the program
//! (section 3 of `docs/design/zext-abi-extensibility.md`).
//!
//! A door wz has and zenoh-pico does not, which prints its log where it was built to: `zext_*`,
//! declared in `zext/node.h`, and part of the unstable surface.
//!
//! The records are the session core's diagnostics (`wz_session_core::diag`), and this module is
//! the one sink the process installs there. A record is formatted where it is written, on the
//! thread that writes it and under whatever that thread holds, into a place of a ring of the
//! process (`Ring`); it is handed to the program's sink later, where the delivering thread holds
//! nothing of the library: the session core's `diag::flush`, which the engine calls at the end of
//! each pass of a read task and the doors call at the end of a step of a session the application
//! drives and, whatever they answer, at the return of those that open, close or scout, plan a config,
//! or read a document or an open table (`crate::ffi::HandsOn`). One thread delivers at a time,
//! and a delivery hands on what the ring held when it began, so a record written from inside the
//! program's `write` waits for the next.
//!
//! The ring, the sink and the marks that let one thread deliver at a time lie in the library's
//! context (`crate::process_pool`), laid with it (`Log`): the process keeps of the log a
//! pointer to it, a count of the threads reaching it (`ATTACHED`) and the level. The context is
//! reserved by the program's first object or by the setting of its first sink, whichever comes
//! first; a release refuses it while a sink is set, and waits for the threads reaching the log
//! before its memory goes (`Attached`). Nothing is
//! allocated once the program set its sink. A full ring drops the newest record and counts it, and
//! the next delivery first hands on one record that says how many; a message longer than
//! `LOG_MESSAGE_BYTES` is cut at its last whole character and marked.

use core::cell::UnsafeCell;
use core::ffi::{c_char, c_void};
use core::fmt::{self, Write as _};
use core::mem::size_of;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU8, AtomicUsize, Ordering};

use wz_session_core::caps::{LOG_MESSAGE_BYTES, LOG_RECORDS_HELD};
use wz_session_core::diag::{self, Level, Logger, Sink};

use crate::ffi::guarded;
use crate::result::{
    ZResult, ZEXT_ERR_LOG_REENTERED, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL,
    Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
};
use crate::sized_in::{read_in, SizedIn};

/// How serious a record is, one of the `ZEXT_LOG_LEVEL_*` values below.
pub type zext_log_level_t = u8;

/// No record: the level that refuses every one.
pub const ZEXT_LOG_LEVEL_OFF: zext_log_level_t = 0;
/// An error.
pub const ZEXT_LOG_LEVEL_ERROR: zext_log_level_t = 1;
/// A warning: what a link's end and an endpoint that came to no link are told at.
pub const ZEXT_LOG_LEVEL_WARN: zext_log_level_t = 2;
/// A note of what the library holds.
pub const ZEXT_LOG_LEVEL_INFO: zext_log_level_t = 3;
/// A debug note.
pub const ZEXT_LOG_LEVEL_DEBUG: zext_log_level_t = 4;
/// The finest records.
pub const ZEXT_LOG_LEVEL_TRACE: zext_log_level_t = 5;

/// The level a process starts at, kept while no sink is set.
const LEVEL_AT_START: zext_log_level_t = ZEXT_LOG_LEVEL_WARN;

/// The module of the record a delivery hands on first when the ring dropped records.
const DROPS_MODULE: &[u8] = b"log\0";

/// The most bytes of a record's module kept, before its NUL: a module is a short word.
const MODULE_BYTES: usize = 63;

/// The bytes of a place's module and of its message, each with its NUL.
const MODULE_PLACE: usize = MODULE_BYTES.saturating_add(1);
const MESSAGE_PLACE: usize = LOG_MESSAGE_BYTES.saturating_add(1);

const _: () = assert!(LOG_RECORDS_HELD >= 1, "the ring holds a record");

/// One record, lent to the program's `write` for its call: its texts are the library's, valid
/// until `write` returns.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_log_record_t {
    /// The bytes the library filled: a member added later lies past them.
    pub struct_size: usize,
    /// `ZEXT_LOG_LEVEL_ERROR` to `ZEXT_LOG_LEVEL_TRACE`.
    pub level: zext_log_level_t,
    /// Whether the message was cut at the build's `LOG_MESSAGE_BYTES`.
    pub truncated: bool,
    /// Zero.
    pub reserved: u16,
    /// How many records the full ring dropped before this one: set on the record a delivery hands
    /// on first when there were any, 0 on every other.
    pub dropped: u32,
    /// The module that wrote it, NUL-terminated.
    pub module: *const c_char,
    /// The message, NUL-terminated.
    pub message: *const c_char,
}

/// The program's `write`: one record, valid for the call.
pub type zext_log_write_fn =
    unsafe extern "C" fn(context: *mut c_void, record: *const zext_log_record_t);

/// The program's `drop`: the sink is no longer the library's.
pub type zext_log_drop_fn = unsafe extern "C" fn(context: *mut c_void);

/// The program's sink, read up to its `struct_size` (`crate::sized_in`): `write` is required,
/// `drop` may be NULL. A table the program keeps no longer than the call: its members are copied.
#[repr(C)]
pub struct zext_log_sink_t {
    /// The program's `sizeof` of the struct.
    pub struct_size: usize,
    /// Handed to `write` and `drop`.
    pub context: *mut c_void,
    /// Called with each record.
    pub write: Option<zext_log_write_fn>,
    /// Called once when the sink is replaced, after its last `write`.
    pub drop: Option<zext_log_drop_fn>,
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and every member's zero is its absent value (a null
// context, a NULL call).
unsafe impl SizedIn for zext_log_sink_t {
    /// The table up to its required call, `write`: `drop` may be absent.
    const BASE: usize = core::mem::offset_of!(zext_log_sink_t, drop);
}

/// The sink the process holds: the program's calls and its context.
#[derive(Clone, Copy)]
struct Held {
    context: *mut c_void,
    write: zext_log_write_fn,
    drop: Option<zext_log_drop_fn>,
}

/// The sink a program's table states, `None` for no table: `Z_ERR_NULL` for a table with no
/// `write`, and the size rule's codes (`crate::sized_in::read_in`).
///
/// # Safety
/// `at` is null or a table of its `struct_size` readable bytes.
unsafe fn sink_of(at: *const zext_log_sink_t) -> Result<Option<Held>, ZResult> {
    if at.is_null() {
        return Ok(None);
    }
    // SAFETY: the caller's.
    let table = unsafe { read_in(at) }?;
    let write = table.write.ok_or(Z_ERR_NULL)?;
    Ok(Some(Held {
        context: table.context,
        write,
        drop: table.drop,
    }))
}

/// One record as its place holds it: its level, its module and its message, each NUL-terminated.
struct Body {
    level: zext_log_level_t,
    truncated: bool,
    module: [u8; MODULE_PLACE],
    message: [u8; MESSAGE_PLACE],
}

impl Body {
    /// An empty place's record, as a ring laid over zeroes holds it.
    #[cfg(test)]
    const fn new() -> Self {
        Self {
            level: 0,
            truncated: false,
            module: [0; MODULE_PLACE],
            message: [0; MESSAGE_PLACE],
        }
    }

    /// Format the record of `level` from `target`, its message `args`, into the place.
    fn fill(&mut self, level: Level, target: &str, args: fmt::Arguments<'_>) {
        self.level = level as zext_log_level_t;
        cut_into(&mut self.module, |out| out.write_str(target));
        self.truncated = cut_into(&mut self.message, |out| out.write_fmt(args));
    }

    /// The record the place holds, its texts the place's.
    fn record(&self) -> zext_log_record_t {
        zext_log_record_t {
            struct_size: size_of::<zext_log_record_t>(),
            level: self.level,
            truncated: self.truncated,
            reserved: 0,
            dropped: 0,
            module: self.module.as_ptr().cast(),
            message: self.message.as_ptr().cast(),
        }
    }
}

/// Write what `text` writes into `into`, NUL-terminated, cut at its last whole character before
/// the NUL's byte: whether it was cut.
fn cut_into(into: &mut [u8], text: impl FnOnce(&mut Cut<'_>) -> fmt::Result) -> bool {
    let bound = into.len().saturating_sub(1);
    let mut out = Cut {
        into,
        bound,
        len: 0,
        truncated: false,
    };
    // A message whose own formatting fails is kept as far as it was written.
    let _ = text(&mut out);
    let Cut {
        into,
        len,
        truncated,
        ..
    } = out;
    if let Some(end) = into.get_mut(len) {
        *end = 0;
    }
    truncated
}

/// Text written into a place up to `bound` bytes, the rest dropped and marked.
struct Cut<'a> {
    into: &'a mut [u8],
    bound: usize,
    len: usize,
    truncated: bool,
}

impl fmt::Write for Cut<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let room = self.bound.saturating_sub(self.len);
        let mut take = s.len().min(room);
        if take < s.len() {
            self.truncated = true;
            while !s.is_char_boundary(take) {
                take = take.saturating_sub(1);
            }
        }
        let end = self.len.saturating_add(take);
        if let (Some(to), Some(from)) = (self.into.get_mut(self.len..end), s.as_bytes().get(..take))
        {
            to.copy_from_slice(from);
            self.len = end;
        }
        Ok(())
    }
}

/// A place of the ring: a record and the turn it stands at.
///
/// The ring is a bounded queue of many writers and one reader whose places each carry a sequence
/// number (Vyukov's): place `i` is free for the writer of position `p` when its number is `p`,
/// holds that writer's record once it is `p + 1`, and is free again for position `p + N` once
/// the reader stored that. A place keeps its number less its index, so every place starts at 0.
pub(crate) struct Place {
    turn: AtomicUsize,
    body: UnsafeCell<Body>,
}

/// The places of the records a ring holds, apart from it: a process that writes no record writes none
/// of their pages, and what it does write of its log lies with the rest of the context's head.
pub(crate) type Places = [Place; LOG_RECORDS_HELD];

/// The records written and not yet handed on, `LOG_RECORDS_HELD` places of a record each.
struct Ring {
    /// The ring's own from its laying on, and valid while it lives.
    places: NonNull<Places>,
    /// The next position a writer claims.
    tail: AtomicUsize,
    /// The next position the reader hands on: written by the thread whose turn it is alone.
    head: AtomicUsize,
    /// The records a full ring dropped since the last delivery.
    dropped: AtomicU32,
}

// SAFETY: a place's body is written by the one writer that claimed its position, until it stores
// the place's next number, and read by the one reader whose turn it is, until it stores the one
// after; the numbers are atomics stored with release and loaded with acquire.
unsafe impl Sync for Ring {}

impl Ring {
    /// A ring that holds no record, over `places`, each of which reads zero.
    const fn over(places: NonNull<Places>) -> Self {
        Self {
            places,
            tail: AtomicUsize::new(0),
            head: AtomicUsize::new(0),
            dropped: AtomicU32::new(0),
        }
    }

    /// The place of `position`, with its index.
    fn place(&self, position: usize) -> Option<(&Place, usize)> {
        let at = position.wrapping_rem(LOG_RECORDS_HELD);
        // SAFETY: the places are the ring's own and valid while it lives ([`Log::lay`]), and each is
        // shared by the ring's rule.
        let places = unsafe { self.places.as_ref() };
        places.get(at).map(|place| (place, at))
    }

    /// Keep the record of `level` from `target`, its message `args`, formatted now; a full ring
    /// drops it and counts it.
    fn push(&self, level: Level, target: &str, args: fmt::Arguments<'_>) {
        let mut position = self.tail.load(Ordering::Relaxed);
        loop {
            let Some((place, at)) = self.place(position) else {
                return;
            };
            let turn = place.turn.load(Ordering::Acquire).wrapping_add(at);
            let ahead = turn.wrapping_sub(position) as isize;
            if ahead == 0 {
                match self.tail.compare_exchange_weak(
                    position,
                    position.wrapping_add(1),
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => {
                        // SAFETY: the position is this writer's: no other writer claims it and
                        // the reader does not read the place until its number says it is written.
                        unsafe { (*place.body.get()).fill(level, target, args) };
                        place
                            .turn
                            .store(position.wrapping_add(1).wrapping_sub(at), Ordering::Release);
                        return;
                    }
                    Err(now) => position = now,
                }
            } else if ahead < 0 {
                // The place still holds a record a lap behind: the ring is full.
                let _ = self
                    .dropped
                    .try_update(Ordering::AcqRel, Ordering::Relaxed, |dropped| {
                        Some(dropped.saturating_add(1))
                    });
                return;
            } else {
                position = self.tail.load(Ordering::Relaxed);
            }
        }
    }

    /// Hand `sink` what the ring holds now: first a record of how many were dropped, if any were,
    /// then the records in the order they were claimed, up to the first not yet written. Called
    /// by the thread whose turn it is alone.
    fn hand_on(&self, sink: Held) {
        let dropped = self.dropped.swap(0, Ordering::AcqRel);
        if dropped > 0 {
            hand_on_drops(sink, dropped);
        }
        let end = self.tail.load(Ordering::Acquire);
        let mut position = self.head.load(Ordering::Relaxed);
        while position != end {
            let Some((place, at)) = self.place(position) else {
                return;
            };
            let next = position.wrapping_add(1);
            if place.turn.load(Ordering::Acquire).wrapping_add(at) != next {
                // Claimed and not yet written: it is handed on by the next delivery.
                return;
            }
            // SAFETY: the place is written and not yet given back, and this turn is the one
            // reader: nothing writes it until the number stored below.
            let record = unsafe { (*place.body.get()).record() };
            // SAFETY: the program's call with its context, the record and its texts valid until it
            // returns.
            unsafe { (sink.write)(sink.context, &record) };
            place.turn.store(
                position.wrapping_add(LOG_RECORDS_HELD).wrapping_sub(at),
                Ordering::Release,
            );
            position = next;
            self.head.store(position, Ordering::Relaxed);
        }
    }
}

/// Hand `sink` the record that says the ring dropped `dropped` records.
fn hand_on_drops(sink: Held, dropped: u32) {
    let mut message = [0u8; 40];
    cut_into(&mut message, |out| {
        write!(out, "{dropped} record(s) dropped")
    });
    let record = zext_log_record_t {
        struct_size: size_of::<zext_log_record_t>(),
        level: ZEXT_LOG_LEVEL_WARN,
        truncated: false,
        reserved: 0,
        dropped,
        module: DROPS_MODULE.as_ptr().cast(),
        message: message.as_ptr().cast(),
    };
    // SAFETY: the program's call with its context, the record and its texts valid until it returns.
    unsafe { (sink.write)(sink.context, &record) };
}

/// What the library's context holds of its log: the ring, the sink the program set, and the marks
/// that let one thread at a time deliver. Laid in place with the context (`crate::process_pool`),
/// and reached by the threads that write and deliver records through [`ATTACHED`], never under
/// the context's lock: a record is written under whatever its thread holds.
pub(crate) struct Log {
    ring: Ring,
    /// The sink the program set, read and written by the thread whose turn it is alone ([`Turn`]).
    sink: UnsafeCell<Option<Held>>,
    /// Whether a thread delivers, or sets the sink or follows the level: one at a time.
    turn: AtomicBool,
    /// The thread calling the program's `write` or `drop` now, `0` for none
    /// (`wz_platform::os::current_word`, never `0`).
    in_sink: AtomicUsize,
}

// SAFETY: the ring is shared by its own rule ([`Ring`]); the sink is reached under the turn alone,
// and the program's context is the program's to share between the threads that deliver.
unsafe impl Sync for Log {}

impl Log {
    /// Lay at `at` a log that holds no record and no sink, its records' places at `places`, over
    /// memory said `zeroed` or not.
    ///
    /// # Safety
    /// `at` is aligned for a log and `places` for the places, the bytes of both writable, used by
    /// nothing else while the log lives, and those of the places zero where `zeroed` says so.
    pub(crate) unsafe fn lay(at: NonNull<Self>, places: NonNull<Places>, zeroed: bool) {
        let at = at.as_ptr();
        // The places are laid by their bytes, as they are too large to be made aside and copied in:
        // each of their fields is an integer, an atomic integer, a bool or an array of bytes, whose
        // zero is its value in an empty place. Memory said zero holds it already, and a host's fresh
        // pages stay untouched until a record is written.
        if !zeroed {
            // SAFETY: the caller's: the places' bytes are writable.
            unsafe { places.as_ptr().write_bytes(0, 1) };
        }
        // SAFETY: the caller's: the fields lie in the log's writable bytes.
        unsafe {
            core::ptr::addr_of_mut!((*at).ring).write(Ring::over(places));
            core::ptr::addr_of_mut!((*at).sink).write(UnsafeCell::new(None));
            core::ptr::addr_of_mut!((*at).turn).write(AtomicBool::new(false));
            core::ptr::addr_of_mut!((*at).in_sink).write(AtomicUsize::new(0));
        }
    }

    /// Whether the calling thread is inside the program's `write` or `drop`.
    fn in_sink(&self) -> bool {
        self.in_sink.load(Ordering::Acquire) == wz_platform::os::current_word()
    }

    /// Set on the log a sink that keeps nothing, or none: a test's, under the log's turn.
    #[cfg(test)]
    pub(crate) fn set_test_sink(&self, set: bool) {
        unsafe extern "C" fn nothing(_context: *mut c_void, _record: *const zext_log_record_t) {}
        let _turn = Turn::take(&self.turn);
        let sink = set.then_some(Held {
            context: core::ptr::null_mut(),
            write: nothing,
            drop: None,
        });
        // SAFETY: the turn is held.
        unsafe { *self.sink.get() = sink };
    }

    /// Whether a sink is set, read under the turn `_turn` of this log.
    fn sink_set(&self, _turn: &Turn<'_>) -> bool {
        // SAFETY: the turn is held.
        unsafe { (*self.sink.get()).is_some() }
    }
}

/// The log a sink was set on, as the threads that write and deliver records reach it: a pointer
/// into the library's context, and the count of the threads reaching it, so the context is not let
/// go of under them.
///
/// A context is let go of as read-copy-update lets go of what it unlinked: the pointer is taken
/// away first ([`Self::take`]), so no thread reaches the log after, and the memory goes once every
/// thread that reached it before has let go ([`Self::wait_for_pins`]), which is never refused
/// for, as each pin is held for a bounded stretch. The pins are counted by two counts, the one of
/// the epoch each read when it began; a wait moves the epoch on twice, waiting each time for the
/// count new pins no longer enter, so the pins that begin after it never lengthen it.
pub(crate) struct Attached {
    log: AtomicPtr<Log>,
    /// Which of the two counts a pin counts itself in, by its lowest bit.
    epoch: AtomicUsize,
    users: [AtomicUsize; 2],
    /// Whether a thread waits for the pins of a log it took away: one at a time, so no two waits
    /// move the epoch under each other.
    #[cfg(any(test, feature = "object-pool"))]
    waiting: AtomicBool,
    /// What a wait does while pins are held: a test's own step in place of a spin.
    #[cfg(test)]
    wait: fn(),
}

impl Attached {
    /// No log reached.
    pub(crate) const fn new() -> Self {
        Self {
            log: AtomicPtr::new(core::ptr::null_mut()),
            epoch: AtomicUsize::new(0),
            users: [const { AtomicUsize::new(0) }; 2],
            #[cfg(any(test, feature = "object-pool"))]
            waiting: AtomicBool::new(false),
            #[cfg(test)]
            wait: core::hint::spin_loop,
        }
    }

    /// [`Self::new`], whose waits call `wait` while pins are held: a test's.
    #[cfg(test)]
    pub(crate) const fn waiting_with(wait: fn()) -> Self {
        Self {
            wait,
            ..Self::new()
        }
    }

    /// The count of the pins that began in `epoch`.
    fn count(&self, epoch: usize) -> &AtomicUsize {
        let [even, odd] = &self.users;
        if epoch & 1 == 0 {
            even
        } else {
            odd
        }
    }

    /// Reach the log, which stays laid while the pin lives.
    pub(crate) fn pin(&self) -> Pin<'_> {
        let epoch = self.epoch.load(Ordering::SeqCst);
        self.count(epoch).fetch_add(1, Ordering::SeqCst);
        Pin {
            attached: self,
            epoch,
        }
    }

    /// Make `log` the one the threads reach: called under the lock of the context it lies in.
    pub(crate) fn publish(&self, log: NonNull<Log>) {
        self.log.store(log.as_ptr(), Ordering::SeqCst);
    }

    /// The log reached now, or `None`.
    #[cfg(any(test, feature = "object-pool"))]
    pub(crate) fn reached(&self) -> Option<NonNull<Log>> {
        NonNull::new(self.log.load(Ordering::SeqCst))
    }

    /// Hold the log reached still while `decide` runs, handed it, or `None` where none is
    /// reached: its turn held, so no sink is set on it meanwhile and no delivery runs. `None`, and
    /// `decide` does not run, while a sink is set on it or the program's sink runs a `write` or a
    /// `drop` under its turn: what a program sees, which keeps the context. A turn held by the
    /// library alone (a level followed, a sink looked for) is held for a bounded stretch and waited
    /// for, not refused for.
    #[cfg(any(test, feature = "object-pool"))]
    pub(crate) fn still<R>(&self, decide: impl FnOnce(Option<NonNull<Log>>) -> R) -> Option<R> {
        let pin = self.pin();
        let Some(log) = pin.log() else {
            return Some(decide(None));
        };
        let turn = loop {
            if let Some(turn) = Turn::try_take(&log.turn) {
                break turn;
            }
            if log.in_sink.load(Ordering::Acquire) != 0 {
                return None;
            }
            self.wait();
        };
        if log.sink_set(&turn) {
            return None;
        }
        Some(decide(Some(NonNull::from(log))))
    }

    /// Take the log reached away, so no thread reaches it after: called under the lock of the
    /// context it lies in, with its turn held ([`Self::still`]).
    #[cfg(any(test, feature = "object-pool"))]
    pub(crate) fn take(&self) -> Option<NonNull<Log>> {
        NonNull::new(self.log.swap(core::ptr::null_mut(), Ordering::SeqCst))
    }

    /// Wait until every thread that reached the log taken away ([`Self::take`]) has let go of it,
    /// holding no lock of the library. A pin counts itself before it reads the log, so one counted
    /// after its count is found empty here reads the log taken away; both counts are found empty
    /// after the take, as a pin that read the epoch long ago may count itself in either. The epoch
    /// is moved on before each, so the count waited for is one new pins no longer enter.
    #[cfg(any(test, feature = "object-pool"))]
    pub(crate) fn wait_for_pins(&self) {
        while self
            .waiting
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            self.wait();
        }
        for _ in 0..2 {
            let before = self.epoch.fetch_add(1, Ordering::SeqCst);
            while self.count(before).load(Ordering::SeqCst) != 0 {
                self.wait();
            }
        }
        self.waiting.store(false, Ordering::Release);
    }

    /// One step of a wait for pins.
    #[cfg(any(test, feature = "object-pool"))]
    fn wait(&self) {
        #[cfg(test)]
        (self.wait)();
        #[cfg(not(test))]
        core::hint::spin_loop();
    }
}

/// A thread reaching the log of [`Attached`]: the context it lies in is not let go of while this
/// lives.
pub(crate) struct Pin<'a> {
    attached: &'a Attached,
    /// The epoch it is counted in.
    epoch: usize,
}

impl Pin<'_> {
    /// Whether the pin reaches a log: a test's.
    #[cfg(test)]
    pub(crate) fn reaches(&self) -> bool {
        self.log().is_some()
    }

    /// The log reached now, or `None`.
    fn log(&self) -> Option<&Log> {
        let log = NonNull::new(self.attached.log.load(Ordering::SeqCst))?;
        // SAFETY: a log reached is laid until its context is let go of, which waits for every pin
        // counted before the log was taken away, as this one was (`Attached::wait_for_pins`).
        Some(unsafe { log.as_ref() })
    }
}

impl Drop for Pin<'_> {
    fn drop(&mut self) {
        self.attached
            .count(self.epoch)
            .fetch_sub(1, Ordering::SeqCst);
    }
}

/// The log of the process's library context a sink was set on.
pub(crate) static ATTACHED: Attached = Attached::new();

/// The level the program set, which the session core's level follows while a sink is set.
static LEVEL: AtomicU8 = AtomicU8::new(LEVEL_AT_START);

/// Whether this module's logger is the process's.
static INSTALLED: AtomicBool = AtomicBool::new(false);

/// A log's turn held: let go of when dropped.
struct Turn<'a>(&'a AtomicBool);

impl<'a> Turn<'a> {
    /// The turn, if no thread holds it.
    fn try_take(turn: &'a AtomicBool) -> Option<Self> {
        turn.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| Self(turn))
    }

    /// The turn, once the thread that holds it let it go: a delivery under way finishes first.
    fn take(turn: &'a AtomicBool) -> Self {
        loop {
            if let Some(taken) = Self::try_take(turn) {
                return taken;
            }
            core::hint::spin_loop();
        }
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// The calling thread marked as inside the program's sink while it lives.
struct Inside<'a>(&'a AtomicUsize);

impl<'a> Inside<'a> {
    fn enter(log: &'a Log) -> Self {
        log.in_sink
            .store(wz_platform::os::current_word(), Ordering::Release);
        Self(&log.in_sink)
    }
}

impl Drop for Inside<'_> {
    fn drop(&mut self) {
        self.0.store(0, Ordering::Release);
    }
}

/// Hand the program's sink what the ring holds: nothing when another thread delivers, from inside
/// the sink, or with no sink set.
fn deliver() {
    let pin = ATTACHED.pin();
    let Some(log) = pin.log() else {
        return;
    };
    let Some(_turn) = Turn::try_take(&log.turn) else {
        return;
    };
    // SAFETY: the turn is held.
    let Some(sink) = (unsafe { *log.sink.get() }) else {
        return;
    };
    let _inside = Inside::enter(log);
    log.ring.hand_on(sink);
}

/// The session core's sink: a record into the ring, a flush a delivery.
struct ToRing;

impl Sink for ToRing {
    fn write(&self, level: Level, target: &str, args: fmt::Arguments<'_>) {
        let pin = ATTACHED.pin();
        if let Some(log) = pin.log() {
            log.ring.push(level, target, args);
        }
    }

    fn flush(&self) {
        deliver();
    }
}

static LOGGER: Logger<ToRing> = Logger::new(ToRing);

/// Make this module's logger the process's, once: false when another logger is.
fn installed() -> bool {
    if INSTALLED.load(Ordering::Acquire) {
        return true;
    }
    let now = diag::install(&LOGGER).is_ok();
    INSTALLED.store(now, Ordering::Release);
    now
}

/// The session core's level of a door's level, `None` for `ZEXT_LOG_LEVEL_OFF`.
fn level_of(level: zext_log_level_t) -> Option<Level> {
    match level {
        ZEXT_LOG_LEVEL_ERROR => Some(Level::Error),
        ZEXT_LOG_LEVEL_WARN => Some(Level::Warn),
        ZEXT_LOG_LEVEL_INFO => Some(Level::Info),
        ZEXT_LOG_LEVEL_DEBUG => Some(Level::Debug),
        ZEXT_LOG_LEVEL_TRACE => Some(Level::Trace),
        _ => None,
    }
}

/// The session core's level, under the log's turn: the program's while a sink is set, none
/// otherwise, so no record is formatted that no sink would take.
fn follow_level(sink_set: bool) {
    diag::set_level(if sink_set {
        level_of(LEVEL.load(Ordering::SeqCst))
    } else {
        None
    });
}

/// Set the sink the library's log is handed to, or none with NULL; its members are copied. The
/// sink it replaces is handed nothing more, and its `drop` runs once before this returns. A call
/// made while another thread hands a record to the sink waits for that delivery to end. A sink
/// reserves the library's context when no object has: a program that hands its block over
/// (`zext_object_pool_place`) does so before it sets a sink.
///
/// `Z_OK`; `Z_ERR_NULL` for a table with no `write`; `Z_EINVAL` for a `struct_size` short of
/// `write`'s end; `ZEXT_ERR_UNSUPPORTED` for a `struct_size` past this library's table whose
/// bytes past it are not all zero, or when the process's log was taken by another logger;
/// `Z_ERR_SYSTEM_OUT_OF_MEMORY` when no context is reserved and its memory has none to give;
/// `ZEXT_ERR_LOG_REENTERED` from inside the sink's `write` or `drop`. Nothing changed on an
/// error but the context's reservation.
///
/// # Safety
/// `sink` is null or a table of its `struct_size` readable bytes, whose `write` and `drop` may be
/// called with its `context` from any thread until its `drop` runs.
#[no_mangle]
pub unsafe extern "C" fn zext_log_set_callback(sink: *const zext_log_sink_t) -> ZResult {
    guarded(|| {
        let pin = ATTACHED.pin();
        if pin.log().is_some_and(Log::in_sink) {
            return ZEXT_ERR_LOG_REENTERED;
        }
        // SAFETY: the caller's.
        let next = match unsafe { sink_of(sink) } {
            Ok(next) => next,
            Err(code) => return code,
        };
        // A release that takes the log away holds its turn while it does, so a log still reached
        // once the turn is held keeps the sink set on it; one taken away meanwhile is asked again.
        let (log, _turn) = loop {
            let log = match pin.log() {
                Some(log) => log,
                // No sink was set on a log reached, so there is none to replace.
                None if next.is_none() => return Z_OK,
                None => {
                    if !crate::process_pool::attach_log() {
                        return Z_ERR_SYSTEM_OUT_OF_MEMORY;
                    }
                    continue;
                }
            };
            let turn = Turn::take(&log.turn);
            if pin.log().is_some_and(|now| core::ptr::eq(now, log)) {
                break (log, turn);
            }
        };
        if next.is_some() && !installed() {
            return ZEXT_ERR_UNSUPPORTED;
        }
        // SAFETY: the turn is held.
        let previous = unsafe { core::mem::replace(&mut *log.sink.get(), next) };
        follow_level(next.is_some());
        if let Some(Held {
            context,
            drop: Some(release),
            ..
        }) = previous
        {
            let _inside = Inside::enter(log);
            // SAFETY: the program's call with its context, once: the sink is no longer held.
            unsafe { release(context) };
        }
        Z_OK
    })
}

/// Hand on records at `level` and more serious ones (`ZEXT_LOG_LEVEL_*`), refusing the others
/// before they are formatted; the process starts at `ZEXT_LOG_LEVEL_WARN`. With no sink set
/// nothing is formatted whatever the level.
///
/// `Z_OK`; `Z_EINVAL` for a level past `ZEXT_LOG_LEVEL_TRACE`; `ZEXT_ERR_LOG_REENTERED` from inside
/// the sink's `write` or `drop`. Nothing changed on an error.
#[no_mangle]
pub extern "C" fn zext_log_set_level(level: zext_log_level_t) -> ZResult {
    guarded(|| {
        let pin = ATTACHED.pin();
        if pin.log().is_some_and(Log::in_sink) {
            return ZEXT_ERR_LOG_REENTERED;
        }
        if level > ZEXT_LOG_LEVEL_TRACE {
            return Z_EINVAL;
        }
        // Stored before the log is looked for, as a sink is set after its log is reached: a sink
        // set meanwhile reads this level, or its log is found here and follows it.
        LEVEL.store(level, Ordering::SeqCst);
        if let Some(log) = pin.log() {
            let turn = Turn::take(&log.turn);
            follow_level(log.sink_set(&turn));
        }
        Z_OK
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::ffi::CStr;

    /// A record as a test's sink copied it out in its call: level, module, message, dropped,
    /// truncated.
    type Copied = (zext_log_level_t, String, String, u32, bool);

    /// What a test's sink was handed, and the ring it writes one record into from inside its first
    /// call, when it is given one.
    #[derive(Default)]
    struct Seen {
        records: RefCell<Vec<Copied>>,
        ring: Cell<Option<*const Ring>>,
    }

    /// The text of a NUL-terminated buffer.
    fn text(bytes: &[u8]) -> String {
        CStr::from_bytes_until_nul(bytes)
            .expect("a NUL ends it")
            .to_str()
            .expect("UTF-8")
            .to_owned()
    }

    /// The test sink's `write`: copy the record out.
    unsafe extern "C" fn keep(context: *mut c_void, record: *const zext_log_record_t) {
        // SAFETY: the context is a `Seen` the test holds, the record the library's for the call.
        let (seen, record) = unsafe { (&*(context as *const Seen), &*record) };
        // SAFETY: both texts are NUL-terminated and valid for the call.
        let (module, message) = unsafe {
            (
                CStr::from_ptr(record.module).to_string_lossy().into_owned(),
                CStr::from_ptr(record.message)
                    .to_string_lossy()
                    .into_owned(),
            )
        };
        seen.records.borrow_mut().push((
            record.level,
            module,
            message,
            record.dropped,
            record.truncated,
        ));
        if let Some(ring) = seen.ring.take() {
            // SAFETY: the test's ring outlives its deliveries.
            unsafe { &*ring }.push(Level::Warn, "wz::test", format_args!("written inside"));
        }
    }

    /// The test sink's `drop`: nothing to let go of.
    unsafe extern "C" fn let_go(_context: *mut c_void) {}

    fn held(seen: &Seen) -> Held {
        Held {
            context: core::ptr::from_ref(seen).cast_mut().cast(),
            write: keep,
            drop: None,
        }
    }

    fn copied(level: zext_log_level_t, module: &str, message: &str, dropped: u32) -> Copied {
        (level, module.into(), message.into(), dropped, false)
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn the_record_and_the_sink_have_the_layout_the_header_declares() {
        use core::mem::offset_of;
        assert_eq!(offset_of!(zext_log_record_t, struct_size), 0);
        assert_eq!(offset_of!(zext_log_record_t, level), 8);
        assert_eq!(offset_of!(zext_log_record_t, truncated), 9);
        assert_eq!(offset_of!(zext_log_record_t, reserved), 10);
        assert_eq!(offset_of!(zext_log_record_t, dropped), 12);
        assert_eq!(offset_of!(zext_log_record_t, module), 16);
        assert_eq!(offset_of!(zext_log_record_t, message), 24);
        assert_eq!(size_of::<zext_log_record_t>(), 32);
        assert_eq!(offset_of!(zext_log_sink_t, struct_size), 0);
        assert_eq!(offset_of!(zext_log_sink_t, context), 8);
        assert_eq!(offset_of!(zext_log_sink_t, write), 16);
        assert_eq!(offset_of!(zext_log_sink_t, drop), 24);
        assert_eq!(size_of::<zext_log_sink_t>(), 32);
    }

    /// A message of the bound is kept whole and unmarked; one past it is cut at the bound and
    /// marked; a character that would straddle the bound is left out whole; a module past its
    /// bound is cut too. Turned red by a cut inside a character, a cut that is not marked, or a
    /// message of the bound marked as cut.
    #[test]
    fn a_message_past_the_bound_is_cut_at_a_whole_character_and_marked() {
        let mut body = Box::new(Body::new());
        let whole = "a".repeat(LOG_MESSAGE_BYTES);
        body.fill(Level::Warn, "wz::test", format_args!("{whole}"));
        assert_eq!(
            (text(&body.message), body.truncated),
            (whole.clone(), false)
        );
        body.fill(Level::Error, "wz::test", format_args!("{whole}b"));
        assert_eq!((text(&body.message), body.truncated), (whole, true));
        assert_eq!(body.level, ZEXT_LOG_LEVEL_ERROR);
        let short = "a".repeat(LOG_MESSAGE_BYTES - 1);
        body.fill(Level::Warn, "wz::test", format_args!("{short}\u{e9}"));
        assert_eq!((text(&body.message), body.truncated), (short, true));
        let module = "m".repeat(MODULE_BYTES + 5);
        body.fill(Level::Warn, &module, format_args!("short"));
        assert_eq!(text(&body.module), "m".repeat(MODULE_BYTES));
        assert_eq!(
            (text(&body.message), body.truncated),
            ("short".into(), false)
        );
    }

    /// A ring of more records than its places keeps the first ones, and the delivery hands on first
    /// one record of how many it dropped, then the kept ones in order; a second delivery hands on
    /// nothing again, and the places are free for the records after. Turned red by a silent drop,
    /// an overwrite of a kept record, or a record handed on twice.
    #[test]
    fn a_full_ring_drops_the_newest_and_says_how_many_first() {
        let ring = Box::new(Ring::over(places(0)));
        for at in 0..LOG_RECORDS_HELD + 2 {
            ring.push(Level::Warn, "wz::test", format_args!("record {at}"));
        }
        let seen = Seen::default();
        ring.hand_on(held(&seen));
        let mut want = vec![copied(ZEXT_LOG_LEVEL_WARN, "log", "2 record(s) dropped", 2)];
        want.extend(
            (0..LOG_RECORDS_HELD)
                .map(|at| copied(ZEXT_LOG_LEVEL_WARN, "wz::test", &format!("record {at}"), 0)),
        );
        assert_eq!(*seen.records.borrow(), want);
        ring.hand_on(held(&seen));
        assert_eq!(seen.records.borrow().len(), want.len(), "nothing twice");
        ring.push(Level::Error, "wz::test", format_args!("after"));
        ring.hand_on(held(&seen));
        assert_eq!(
            seen.records.borrow().last(),
            Some(&copied(ZEXT_LOG_LEVEL_ERROR, "wz::test", "after", 0))
        );
    }

    /// A record written from inside the sink's `write` waits for the next delivery: a delivery
    /// hands on what the ring held when it began. Turned red by a delivery that runs on into what
    /// its own calls write, which a sink that logs would never leave.
    #[test]
    fn a_record_written_inside_the_sink_waits_for_the_next_delivery() {
        let ring = Box::new(Ring::over(places(0)));
        let seen = Seen::default();
        seen.ring.set(Some(core::ptr::from_ref(&*ring)));
        ring.push(Level::Warn, "wz::test", format_args!("first"));
        ring.hand_on(held(&seen));
        assert_eq!(
            *seen.records.borrow(),
            [copied(ZEXT_LOG_LEVEL_WARN, "wz::test", "first", 0)]
        );
        ring.hand_on(held(&seen));
        assert_eq!(
            seen.records.borrow().last(),
            Some(&copied(
                ZEXT_LOG_LEVEL_WARN,
                "wz::test",
                "written inside",
                0
            ))
        );
    }

    /// The sink's table is read by the size rule, and one without `write` is refused. Turned red by
    /// a read of the table past its size, or a sink taken with no call to hand records to.
    #[test]
    fn the_sink_is_read_by_the_size_rule_and_needs_its_write() {
        let full = zext_log_sink_t {
            struct_size: size_of::<zext_log_sink_t>(),
            context: core::ptr::null_mut(),
            write: Some(keep),
            drop: Some(let_go),
        };
        crate::sized_in::the_size_rule_holds(&full, Z_OK, |at| {
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            unsafe { sink_of(at) }.map_or_else(|code| code, |_| Z_OK)
        });
        let without_write = zext_log_sink_t {
            write: None,
            ..full
        };
        // SAFETY: a live table of its size; refused before anything is installed.
        assert_eq!(unsafe { zext_log_set_callback(&without_write) }, Z_ERR_NULL);
        // SAFETY: null is no table.
        assert!(matches!(unsafe { sink_of(core::ptr::null()) }, Ok(None)));
    }

    /// The memory of a ring's places, every byte of it `fill`, leaked so it outlives the ring.
    fn places(fill: u8) -> NonNull<Places> {
        let memory = Box::leak(Box::<Places>::new_uninit());
        // SAFETY: the box's bytes, written whole.
        unsafe { memory.as_mut_ptr().write_bytes(fill, 1) };
        NonNull::from(memory).cast()
    }

    /// A log laid at the head of a box's memory over places of ones and zeros, and the log itself.
    fn laid(memory: &mut Box<core::mem::MaybeUninit<Log>>) -> NonNull<Log> {
        let at = NonNull::new(memory.as_mut_ptr()).expect("a box");
        // SAFETY: the box's memory and the places', aligned for each and no one else's.
        unsafe { Log::lay(at, places(0xA5), false) };
        at
    }

    /// The doors are refused from inside the sink of the log reached, the level stays, and a level
    /// past the last is refused; unsetting a sink where no log is reached reaches none. Turned red
    /// by a sink or a level changed from inside a delivery, an unchecked level, or a log reserved
    /// for no sink.
    #[test]
    fn the_doors_are_refused_from_inside_the_sink() {
        assert_eq!(zext_log_set_level(ZEXT_LOG_LEVEL_TRACE + 1), Z_EINVAL);
        // SAFETY: null is no sink.
        assert_eq!(unsafe { zext_log_set_callback(core::ptr::null()) }, Z_OK);
        assert!(
            ATTACHED.reached().is_none(),
            "unsetting no sink reaches no log"
        );
        let mut memory = Box::new_uninit();
        let at = laid(&mut memory);
        // SAFETY: laid just now.
        let log = unsafe { at.as_ref() };
        ATTACHED.publish(at);
        let inside = Inside::enter(log);
        assert_eq!(
            zext_log_set_level(ZEXT_LOG_LEVEL_DEBUG),
            ZEXT_ERR_LOG_REENTERED
        );
        // SAFETY: null is no sink; refused before it is read.
        assert_eq!(
            unsafe { zext_log_set_callback(core::ptr::null()) },
            ZEXT_ERR_LOG_REENTERED
        );
        assert_eq!(LEVEL.load(Ordering::SeqCst), LEVEL_AT_START);
        drop(inside);
        // Another test's door may reach the log a moment: it is taken away, and its memory goes
        // once none does.
        assert_eq!(ATTACHED.take(), Some(at));
        ATTACHED.wait_for_pins();
        drop(memory);
    }

    /// A log laid over memory not said zero holds no record, no sink, no turn taken and no thread
    /// inside its sink, and takes and hands on a record as a new one does. Turned red by a lay
    /// that leaves the ring's bytes as it found them.
    #[test]
    fn a_log_laid_over_memory_not_zero_is_a_new_one() {
        let mut memory = Box::<Log>::new_uninit();
        // SAFETY: the box's bytes, written whole.
        unsafe {
            memory
                .as_mut_ptr()
                .cast::<u8>()
                .write_bytes(0xA5, size_of::<Log>())
        };
        let at = laid(&mut memory);
        // SAFETY: laid just now.
        let log = unsafe { at.as_ref() };
        let ring = &log.ring;
        assert_eq!(
            (
                ring.tail.load(Ordering::Relaxed),
                ring.head.load(Ordering::Relaxed),
                ring.dropped.load(Ordering::Relaxed)
            ),
            (0, 0, 0)
        );
        // SAFETY: the places laid just now, leaked.
        assert!(unsafe { ring.places.as_ref() }
            .iter()
            .all(|place| place.turn.load(Ordering::Relaxed) == 0));
        assert!(!log.in_sink());
        let turn = Turn::try_take(&log.turn).expect("no turn taken");
        assert!(!log.sink_set(&turn));
        drop(turn);
        ring.push(Level::Warn, "wz::test", format_args!("laid"));
        let seen = Seen::default();
        ring.hand_on(held(&seen));
        assert_eq!(
            *seen.records.borrow(),
            [copied(ZEXT_LOG_LEVEL_WARN, "wz::test", "laid", 0)]
        );
    }

    /// A log held still is handed to the decision with its turn held, and none where none is
    /// reached; it is refused, the decision not run, while a sink is set on it or the sink runs
    /// under its turn, and a writer's pin is no refusal. Turned red by a release that runs under a
    /// sink, while the sink runs, or one refused for a writer that reaches the log.
    #[test]
    fn a_log_held_still_is_refused_only_with_a_sink_or_from_inside_it() {
        let mut memory = Box::new_uninit();
        let at = laid(&mut memory);
        // SAFETY: laid just now.
        let log = unsafe { at.as_ref() };
        let attached = Attached::new();
        assert_eq!(attached.still(|held| held), Some(None), "none reached");
        attached.publish(at);
        let held = attached.still(|held| (held, Turn::try_take(&log.turn).is_none()));
        assert_eq!(held, Some((Some(at), true)), "held with its turn");
        assert!(Turn::try_take(&log.turn).is_some(), "the turn let go after");
        log.set_test_sink(true);
        assert_eq!(attached.still(|_| ()), None, "a sink is set");
        log.set_test_sink(false);
        let turn = Turn::try_take(&log.turn).expect("free");
        let inside = Inside::enter(log);
        assert_eq!(attached.still(|_| ()), None, "the sink runs under its turn");
        drop(inside);
        drop(turn);
        let writer = attached.pin();
        assert_eq!(attached.still(|_| ()), Some(()), "a writer is no refusal");
        drop(writer);
        assert_eq!(attached.take(), Some(at));
        assert!(!attached.pin().reaches(), "reached no more");
    }

    /// A turn the library holds for a moment is waited for, the log then handed to the decision,
    /// and a turn held while the program's sink runs is refused for at once. The holder lets go at
    /// a step of the wait, not at a schedule's. Turned red by a release refused for a turn held a
    /// moment, or one that waits for a sink's call.
    #[test]
    fn a_turn_held_a_moment_is_waited_for_and_one_a_sink_runs_under_refuses() {
        use std::cell::{Cell, RefCell};

        std::thread_local! {
            static TURN: RefCell<Option<Turn<'static>>> = const { RefCell::new(None) };
            static STEPS: Cell<usize> = const { Cell::new(0) };
        }

        /// A step of the wait: the turn is let go at the second.
        fn step() {
            STEPS.set(STEPS.get() + 1);
            if STEPS.get() == 2 {
                TURN.with(|turn| drop(turn.borrow_mut().take()));
            }
            assert!(STEPS.get() < 10, "the turn was not waited for");
        }

        static HELD_STILL: Attached = Attached::waiting_with(step);
        let memory = Box::leak(Box::new(Box::new_uninit()));
        let at = laid(memory);
        // SAFETY: laid just now, in memory leaked.
        let log: &'static Log = unsafe { at.as_ref() };
        HELD_STILL.publish(at);
        TURN.with(|turn| *turn.borrow_mut() = Turn::try_take(&log.turn));
        assert!(TURN.with(|turn| turn.borrow().is_some()), "CONTROL: held");
        assert_eq!(
            HELD_STILL.still(|held| held),
            Some(Some(at)),
            "waited for, not refused for"
        );
        assert_eq!(STEPS.get(), 2, "decided once the turn was let go");
        let turn = Turn::try_take(&log.turn).expect("let go after the decision");
        let inside = Inside::enter(log);
        assert_eq!(HELD_STILL.still(|_| ()), None, "a sink runs under the turn");
        assert_eq!(STEPS.get(), 2, "refused at once");
        drop(inside);
        drop(turn);
    }

    /// A wait for pins ends once the pins counted before it let go, and those that began while
    /// its first count was waited for; a pin that begins after it moved the epoch the second time
    /// does not lengthen it. The pins are placed by the wait's own steps, not left to a schedule.
    /// Turned red by a wait that ends while a pin before it is held, one that waits for one count
    /// alone, or one that waits for the pins begun after its second move.
    #[test]
    fn a_wait_for_pins_ends_once_the_pins_before_it_let_go() {
        use std::cell::{Cell, RefCell};

        std::thread_local! {
            static HELD: RefCell<Vec<Pin<'static>>> = const { RefCell::new(Vec::new()) };
            static STEPS: Cell<usize> = const { Cell::new(0) };
        }

        /// A step of the wait: a pin begins at the first, the pin from before lets go at the
        /// second, and at the third another begins and the one of the first lets go.
        fn step() {
            STEPS.set(STEPS.get() + 1);
            match STEPS.get() {
                1 => HELD.with(|held| held.borrow_mut().push(WAITED.pin())),
                2 => HELD.with(|held| drop(held.borrow_mut().remove(0))),
                3 => HELD.with(|held| {
                    held.borrow_mut().push(WAITED.pin());
                    drop(held.borrow_mut().remove(0));
                }),
                steps => assert!(steps < 10, "the wait outlived the pins before it"),
            }
        }

        static WAITED: Attached = Attached::waiting_with(step);
        HELD.with(|held| held.borrow_mut().push(WAITED.pin()));
        WAITED.wait_for_pins();
        assert_eq!(
            STEPS.get(),
            3,
            "ended at the step the last pin before it let go"
        );
        assert_eq!(
            HELD.with(|held| held.borrow().len()),
            1,
            "the pin begun after its second move is still held"
        );
        HELD.with(|held| held.borrow_mut().clear());
    }

    /// Each level of the door is the session core's of the same name, and off is none. Turned red
    /// by two levels swapped.
    #[test]
    fn each_level_is_the_session_cores_of_its_name() {
        assert_eq!(level_of(ZEXT_LOG_LEVEL_OFF), None);
        for level in [
            Level::Error,
            Level::Warn,
            Level::Info,
            Level::Debug,
            Level::Trace,
        ] {
            assert_eq!(level_of(level as zext_log_level_t), Some(level));
        }
        assert_eq!(level_of(ZEXT_LOG_LEVEL_TRACE + 1), None);
    }
}
