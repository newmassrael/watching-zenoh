// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The clock sources an application registers (`clock-source`, the observation plane's clock
//! with a quality).
//!
//! A node reads the time from the system clock. A device that has a better one, a disciplined
//! hardware clock or a time master on its bus, registers it here as an
//! [`EpochSource`], and the node's clock reads that instead.
//!
//! ## Which source answers
//!
//! The sources are read in the order they were registered, and the first that can say what time it
//! is answers. A registered source that cannot (a hardware clock not yet set, a bus master not yet
//! heard) hands the question to the next. When every registered source is unable, the node does
//! not know the date, and it does not fall back to the system clock: an application that
//! registered a clock did so because the system clock is not the one to trust, and stamping with it
//! in the clock's absence would put the very time it meant to replace on the data. With nothing
//! registered the node reads the system clock, as it always has.
//!
//! The registry holds its sources in slots lent to it, as many as they are, so registering one
//! after a session opened takes no heap. The process's registry is owned by the process's
//! instruments (`crate::instruments`), which lend it the slots their opening lays in the process's
//! block, as many as the runtime limits say (`CLOCK_SOURCES`), and take them back when they are
//! let go. It is read on every stamp, so the empty case costs one atomic load and the others a
//! shared lock. A source may be registered or removed while nodes run: a node reads the registry
//! afresh each time, so the order of `register` and the node's construction does not matter.

use core::ffi::c_void;
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicUsize, Ordering};

use wz_host_sync::{OnceLock, RwLock};

use wz_session_core::epoch::{EpochSource, EpochUnavailable, SinceEpoch};

use crate::standing_cell::StandingCell;
use crate::timestamp_source::SystemEpoch;

/// A registered source, by which it is removed again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceId(u32);

impl SourceId {
    /// The handle as a number, for a caller that cannot hold the type (a C program).
    pub const fn into_raw(self) -> u32 {
        self.0
    }

    /// The source a handle named. A number that was never handed out names no source, and
    /// removing it removes nothing.
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }
}

/// The registry holds as many sources as it was built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegistryFull;

/// What a clock a program registers is read through: the time since the Unix epoch, as whole
/// seconds and the nanoseconds within the second.
///
/// Returns 0 with both outputs written, or any other value when the clock cannot say what time it
/// is (not set, not yet synchronised, its bus silent). It is called from whichever thread stamps,
/// possibly several at once, and must be safe to call that way.
pub type ReadFn = unsafe extern "C" fn(context: *mut c_void, secs: *mut u64, nanos: *mut u32) -> i8;

/// [`ReadFn`] with its context last, as the pico ABI's callbacks take it.
pub type ReadContextLastFn =
    unsafe extern "C" fn(secs: *mut u64, nanos: *mut u32, context: *mut c_void) -> i8;

/// A read function, in the argument order of the ABI that registered it.
#[derive(Clone, Copy)]
enum Read {
    ContextFirst(ReadFn),
    ContextLast(ReadContextLastFn),
}

/// A program's clock: its read function and the context it is called with, the source the
/// process's registry holds (`crate::instruments`, which owns it).
#[derive(Clone, Copy)]
pub struct ReadCallback {
    read: Read,
    context: *mut c_void,
}

// SAFETY: the registering program owns the callback's thread-safety and the context's lifetime;
// both are the contract `ReadFn` states and each ABI's header repeats. The context is opaque to
// the library and only ever handed back to the callback.
unsafe impl Send for ReadCallback {}
unsafe impl Sync for ReadCallback {}

impl ReadCallback {
    /// The clock `read` reads, called with `context` first.
    ///
    /// # Safety
    /// `read` must be safe to call from any thread with `context` for as long as the source is
    /// registered, and `context` must stay valid for as long.
    pub const unsafe fn context_first(read: ReadFn, context: *mut c_void) -> Self {
        Self {
            read: Read::ContextFirst(read),
            context,
        }
    }

    /// The clock `read` reads, called with `context` last.
    ///
    /// # Safety
    /// As [`Self::context_first`].
    pub const unsafe fn context_last(read: ReadContextLastFn, context: *mut c_void) -> Self {
        Self {
            read: Read::ContextLast(read),
            context,
        }
    }
}

impl EpochSource for ReadCallback {
    fn try_since_epoch(&self) -> Result<SinceEpoch, EpochUnavailable> {
        let (mut secs, mut nanos) = (0u64, 0u32);
        // SAFETY: the pointers are to locals that outlive the call; the callback is the
        // program's, under the contract of its constructor.
        let code = unsafe {
            match self.read {
                Read::ContextFirst(read) => read(self.context, &mut secs, &mut nanos),
                Read::ContextLast(read) => read(&mut secs, &mut nanos, self.context),
            }
        };
        // A callback that says it read a time but names a nanosecond past the second has not read
        // one.
        if code == 0 && nanos < 1_000_000_000 {
            Ok(SinceEpoch { secs, nanos })
        } else {
            Err(EpochUnavailable)
        }
    }
}

/// What a node reads of a registry, whatever the sources it holds and how many: a node holds the
/// registry by this, so one node type reads the process's registry and a test's own.
pub trait ClockSources: Sync {
    /// Whether no source is registered.
    fn is_empty(&self) -> bool;

    /// The first registered source that can say what time it is, or the system clock when none is
    /// registered: one reading of the registry, so a source removed meanwhile cannot leave a
    /// reader with neither. `EpochUnavailable` when sources are registered and none can answer.
    fn read_registered_or_system(&self) -> Result<SinceEpoch, EpochUnavailable>;

    /// The standing of the clocks registered here, which the host reports through it.
    fn standing(&self) -> &StandingCell;
}

struct Entry<S> {
    id: SourceId,
    source: S,
}

/// One place of a registry, empty or holding a registered source: what a registry is lent to hold
/// its sources in ([`ClockRegistry::lend`]).
pub struct ClockSlot<S>(Option<Entry<S>>);

impl<S> ClockSlot<S> {
    /// An empty place.
    pub const fn new() -> Self {
        Self(None)
    }
}

impl<S> Default for ClockSlot<S> {
    fn default() -> Self {
        Self::new()
    }
}

/// Make every one of `slots` empty, the sources they hold dropped.
fn clear<S>(slots: &mut [ClockSlot<S>]) {
    for slot in slots {
        *slot = ClockSlot::new();
    }
}

/// The registered sources, the first `len` places of the slots lent in registration order, and
/// none while no slots are lent.
struct Table<'s, S> {
    next_id: u32,
    len: usize,
    entries: Option<&'s mut [ClockSlot<S>]>,
}

/// The sources of type `S` registered with a node, in registration order, in the slots lent to it
/// for as long as `'s`: as many as they are, and none while it holds no slots.
pub struct ClockRegistry<'s, S> {
    /// `Table::len` as of the last change, so the empty registry is read without a lock.
    count: AtomicUsize,
    table: RwLock<Table<'s, S>>,
    /// How far the registered clocks are to be trusted, as the host reports it. The registered
    /// clocks are the process's, and so is what the host knows about them: every node that reads
    /// the registry shares this one standing.
    standing: OnceLock<StandingCell>,
}

impl<'s, S: EpochSource> ClockRegistry<'s, S> {
    /// A registry that holds no slots, so accepts no source until it is lent some.
    pub const fn new() -> Self {
        Self {
            count: AtomicUsize::new(0),
            table: RwLock::new(Table {
                next_id: 0,
                len: 0,
                entries: None,
            }),
            standing: OnceLock::new(),
        }
    }

    /// A registry over `slots`, empty. No slot accepts none.
    pub fn over(slots: &'s mut [ClockSlot<S>]) -> Self {
        let registry = Self::new();
        registry.lend(slots);
        registry
    }

    /// The standing of the clocks registered here, which the host reports through it.
    pub fn standing(&self) -> &StandingCell {
        self.standing.get_or_init(StandingCell::new)
    }

    /// Hold the sources in `slots` from now on, empty, in place of any slots held before, whose
    /// sources are dropped: a registry lent new slots starts with no source and with its standing
    /// as no report has moved it, since what the host said was of the clocks it held.
    pub fn lend(&self, slots: &'s mut [ClockSlot<S>]) {
        clear(slots);
        let _ = self.exchange(Some(slots));
    }

    /// [`Self::lend`] places nothing is written in yet, each made an empty one.
    pub fn lend_unwritten(&self, places: &'s mut [MaybeUninit<ClockSlot<S>>]) {
        for place in places.iter_mut() {
            place.write(ClockSlot::new());
        }
        // SAFETY: every place is written, and one lies as the slot it holds does; the reference
        // is made from the only one there is to them.
        let slots = unsafe { &mut *(places as *mut [_] as *mut [ClockSlot<S>]) };
        let _ = self.exchange(Some(slots));
    }

    /// Give the slots back, their sources dropped: once it returns no reader is in them and none
    /// will be, so their memory may go. The registry accepts no source until it is lent slots
    /// again. A reader reading a source when it is called holds the slots until it is done.
    pub fn take_back(&self) -> Option<&'s mut [ClockSlot<S>]> {
        self.exchange(None)
    }

    /// Hold `slots`, every one empty, in place of those held, which are given back empty.
    // Out of line: a lend and a giving back are the same change of the table, under its lock.
    #[inline(never)]
    fn exchange(&self, slots: Option<&'s mut [ClockSlot<S>]>) -> Option<&'s mut [ClockSlot<S>]> {
        let lent = slots.is_some();
        let mut table = self.table.write();
        let mut held = core::mem::replace(&mut table.entries, slots);
        if let Some(held) = held.as_deref_mut() {
            clear(held);
        }
        table.len = 0;
        self.count.store(0, Ordering::Release);
        if lent {
            self.standing().reset();
        }
        held
    }

    /// Register `source` after the ones already here.
    pub fn register(&self, source: S) -> Result<SourceId, RegistryFull> {
        let mut guard = self.table.write();
        let table = &mut *guard;
        let at = table.len;
        let Some(place) = table
            .entries
            .as_deref_mut()
            .and_then(|entries| entries.get_mut(at))
        else {
            return Err(RegistryFull);
        };
        let id = SourceId(table.next_id);
        *place = ClockSlot(Some(Entry { id, source }));
        table.next_id = table.next_id.wrapping_add(1);
        table.len = at + 1;
        self.count.store(table.len, Ordering::Release);
        Ok(id)
    }

    /// Remove a source. Whether it was registered.
    pub fn unregister(&self, id: SourceId) -> bool {
        let mut guard = self.table.write();
        let table = &mut *guard;
        let len = table.len;
        let Some(entries) = table.entries.as_deref_mut() else {
            return false;
        };
        let Some(at) = entries[..len]
            .iter()
            .position(|slot| slot.0.as_ref().is_some_and(|entry| entry.id == id))
        else {
            return false;
        };
        // The ones after it move up a place, so the order they were registered in is kept.
        entries[at..len].rotate_left(1);
        entries[len - 1] = ClockSlot::new();
        table.len = len - 1;
        self.count.store(table.len, Ordering::Release);
        true
    }

    /// How many sources are registered.
    pub fn len(&self) -> usize {
        self.count.load(Ordering::Acquire)
    }

    /// Whether none is registered.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The first registered source that can say what time it is, or the system clock when none
    /// is registered, read under one lock.
    fn read_registered_or_system(&self) -> Result<SinceEpoch, EpochUnavailable> {
        if self.is_empty() {
            return SystemEpoch.try_since_epoch();
        }
        let table = self.table.read();
        let registered = match table.entries.as_deref() {
            Some(entries) => &entries[..table.len],
            None => &[],
        };
        if registered.is_empty() {
            return SystemEpoch.try_since_epoch();
        }
        registered
            .iter()
            .filter_map(|slot| slot.0.as_ref())
            .find_map(|entry| entry.source.try_since_epoch().ok())
            .ok_or(EpochUnavailable)
    }
}

impl<S: EpochSource> Default for ClockRegistry<'_, S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: EpochSource + Send + Sync> ClockSources for ClockRegistry<'_, S> {
    fn is_empty(&self) -> bool {
        ClockRegistry::is_empty(self)
    }

    fn read_registered_or_system(&self) -> Result<SinceEpoch, EpochUnavailable> {
        ClockRegistry::read_registered_or_system(self)
    }

    fn standing(&self) -> &StandingCell {
        ClockRegistry::standing(self)
    }
}

/// The time a node reads: the registered sources when there are any, the system clock when there
/// are none.
#[derive(Clone, Copy)]
pub struct RegisteredOrSystem(pub &'static dyn ClockSources);

impl EpochSource for RegisteredOrSystem {
    fn try_since_epoch(&self) -> Result<SinceEpoch, EpochUnavailable> {
        self.0.read_registered_or_system()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use core::sync::atomic::AtomicU64;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    /// A source that says the time it was given, or that it cannot, as a flag says.
    #[derive(Clone)]
    struct Scripted {
        secs: u64,
        available: Arc<AtomicBool>,
    }

    impl Scripted {
        fn at(secs: u64) -> Self {
            Self {
                secs,
                available: Arc::new(AtomicBool::new(true)),
            }
        }
    }

    impl EpochSource for Scripted {
        fn try_since_epoch(&self) -> Result<SinceEpoch, EpochUnavailable> {
            if self.available.load(Ordering::Relaxed) {
                Ok(SinceEpoch {
                    secs: self.secs,
                    nanos: 0,
                })
            } else {
                Err(EpochUnavailable)
            }
        }
    }

    /// `n` empty slots, leaked so they outlive the test.
    fn slots<S>(n: usize) -> &'static mut [ClockSlot<S>] {
        (0..n).map(|_| ClockSlot::new()).collect::<Vec<_>>().leak()
    }

    fn leaked(n: usize) -> &'static ClockRegistry<'static, Scripted> {
        Box::leak(Box::new(ClockRegistry::over(slots(n))))
    }

    /// Places nothing was written in hold sources as slots do, and come back with every source
    /// dropped. Turned red by a lend that leaves the places unwritten or the slots not lent, and by
    /// a giving back that keeps a source.
    #[test]
    fn unwritten_places_hold_sources_and_come_back_empty() {
        let places: &'static mut [MaybeUninit<ClockSlot<Scripted>>] = (0..2)
            .map(|_| MaybeUninit::uninit())
            .collect::<Vec<_>>()
            .leak();
        let registry = ClockRegistry::new();
        registry.lend_unwritten(places);
        let source = Scripted::at(7);
        let held = Arc::clone(&source.available);
        registry.register(source).expect("the first place is free");
        registry
            .register(Scripted::at(8))
            .expect("so is the second");
        assert!(registry.register(Scripted::at(9)).is_err(), "two places");
        assert_eq!(Arc::strong_count(&held), 2);
        let back = registry.take_back().expect("the places lent");
        assert_eq!(back.len(), 2);
        assert!(back.iter().all(|slot| slot.0.is_none()));
        assert_eq!(Arc::strong_count(&held), 1, "its source was dropped");
        assert!(registry.is_empty());
        assert!(registry.take_back().is_none(), "nothing is lent any more");
    }

    #[test]
    fn with_nothing_registered_the_node_reads_the_system_clock() {
        let reading = RegisteredOrSystem(leaked(2))
            .try_since_epoch()
            .expect("the system clock answers");
        assert!(reading.secs > 1_700_000_000, "a post-2023 system time");
    }

    #[test]
    fn a_registered_source_replaces_the_system_clock() {
        let registry = leaked(2);
        registry.register(Scripted::at(42)).expect("room");
        let reading = RegisteredOrSystem(registry)
            .try_since_epoch()
            .expect("the source answers");
        assert_eq!(reading.secs, 42);
    }

    #[test]
    fn the_first_source_that_can_answer_answers() {
        let registry = leaked(3);
        let first = Scripted::at(1);
        registry.register(first.clone()).expect("room");
        registry.register(Scripted::at(2)).expect("room");
        let node = RegisteredOrSystem(registry);

        assert_eq!(node.try_since_epoch().expect("first").secs, 1);
        first.available.store(false, Ordering::Relaxed);
        assert_eq!(
            node.try_since_epoch().expect("second").secs,
            2,
            "an unable source hands the question to the next"
        );
    }

    #[test]
    fn when_every_registered_source_is_unable_the_node_does_not_know_the_date() {
        let registry = leaked(2);
        let only = Scripted::at(1);
        only.available.store(false, Ordering::Relaxed);
        registry.register(only).expect("room");
        assert_eq!(
            RegisteredOrSystem(registry).try_since_epoch(),
            Err(EpochUnavailable),
            "the system clock is not the fallback of a clock the application chose"
        );
    }

    #[test]
    fn the_registry_holds_its_capacity_and_a_removal_makes_room() {
        let registry = leaked(1);
        let id = registry.register(Scripted::at(1)).expect("room");
        assert_eq!(registry.register(Scripted::at(2)).err(), Some(RegistryFull));
        assert!(registry.unregister(id));
        assert!(!registry.unregister(id), "removed once");
        assert!(registry.is_empty());
        assert!(registry.register(Scripted::at(3)).is_ok());
    }

    #[test]
    fn a_registry_of_no_capacity_accepts_nothing() {
        assert_eq!(
            leaked(0).register(Scripted::at(1)).err(),
            Some(RegistryFull)
        );
    }

    /// A removal closes the gap it leaves: the sources after it keep their order, and one
    /// registered next goes after all of them.
    #[test]
    fn a_removal_keeps_the_order_the_others_were_registered_in() {
        let registry = leaked(3);
        let (one, two, three) = (Scripted::at(1), Scripted::at(2), Scripted::at(3));
        let first = registry.register(one).expect("room");
        registry.register(two.clone()).expect("room");
        registry.register(three.clone()).expect("room");
        assert!(registry.unregister(first));
        assert_eq!(registry.len(), 2);
        registry
            .register(Scripted::at(4))
            .expect("the removal made room");
        let node = RegisteredOrSystem(registry);

        assert_eq!(node.try_since_epoch().expect("second").secs, 2);
        two.available.store(false, Ordering::Relaxed);
        assert_eq!(node.try_since_epoch().expect("third").secs, 3);
        three.available.store(false, Ordering::Relaxed);
        assert_eq!(
            node.try_since_epoch().expect("the latest").secs,
            4,
            "the one registered last is read last"
        );
    }

    #[test]
    fn removing_the_last_source_returns_to_the_system_clock() {
        let registry = leaked(1);
        let id = registry.register(Scripted::at(7)).expect("room");
        let node = RegisteredOrSystem(registry);
        assert_eq!(node.try_since_epoch().expect("source").secs, 7);
        registry.unregister(id);
        assert!(node.try_since_epoch().expect("system").secs > 1_700_000_000);
    }

    /// A clock the test drives through its context: `*context` is the seconds it reads, and 0 is a
    /// clock that is not set.
    unsafe extern "C" fn read_from_context(
        context: *mut c_void,
        secs: *mut u64,
        nanos: *mut u32,
    ) -> i8 {
        let at = (*(context as *const AtomicU64)).load(Ordering::Relaxed);
        if at == 0 {
            return -1;
        }
        *secs = at;
        *nanos = 5;
        0
    }

    unsafe extern "C" fn reads_a_bad_nanosecond(
        _context: *mut c_void,
        secs: *mut u64,
        nanos: *mut u32,
    ) -> i8 {
        *secs = 1;
        *nanos = 1_000_000_000;
        0
    }

    unsafe extern "C" fn read_with_context_last(
        secs: *mut u64,
        nanos: *mut u32,
        context: *mut c_void,
    ) -> i8 {
        read_from_context(context, secs, nanos)
    }

    #[test]
    fn a_callback_that_reads_a_time_is_an_epoch_source() {
        let at = AtomicU64::new(123);
        // SAFETY: the callback reads the local through the context, and the source does not
        // outlive it.
        let source = unsafe {
            ReadCallback::context_first(read_from_context, &at as *const AtomicU64 as *mut c_void)
        };
        assert_eq!(
            source.try_since_epoch(),
            Ok(SinceEpoch {
                secs: 123,
                nanos: 5
            })
        );
        at.store(0, Ordering::Relaxed);
        assert_eq!(source.try_since_epoch(), Err(EpochUnavailable));
    }

    #[test]
    fn a_callback_naming_a_nanosecond_past_the_second_has_not_read_a_time() {
        // SAFETY: the callback never reads its context.
        let source =
            unsafe { ReadCallback::context_first(reads_a_bad_nanosecond, core::ptr::null_mut()) };
        assert_eq!(source.try_since_epoch(), Err(EpochUnavailable));
    }

    /// A read that takes its context last is handed the context it was registered with, last.
    #[test]
    fn a_callback_taking_its_context_last_is_read_with_it() {
        let at = AtomicU64::new(77);
        // SAFETY: as above.
        let source = unsafe {
            ReadCallback::context_last(
                read_with_context_last,
                &at as *const AtomicU64 as *mut c_void,
            )
        };
        assert_eq!(
            source.try_since_epoch(),
            Ok(SinceEpoch { secs: 77, nanos: 5 })
        );
        at.store(0, Ordering::Relaxed);
        assert_eq!(source.try_since_epoch(), Err(EpochUnavailable));
    }

    /// A callback is held in the registry's own place: registering one up to the capacity and
    /// removing it again leaves the registry as it was.
    #[test]
    fn callbacks_are_registered_in_place_up_to_the_capacity() {
        let registry: &'static ClockRegistry<'static, ReadCallback> =
            Box::leak(Box::new(ClockRegistry::over(slots(1))));
        let at = AtomicU64::new(9);
        // SAFETY: as above; the source is removed before the local goes.
        let source = unsafe {
            ReadCallback::context_first(read_from_context, &at as *const AtomicU64 as *mut c_void)
        };
        let id = registry.register(source).expect("room");
        assert_eq!(registry.register(source).err(), Some(RegistryFull));
        assert_eq!(
            RegisteredOrSystem(registry).try_since_epoch(),
            Ok(SinceEpoch { secs: 9, nanos: 5 })
        );
        assert!(registry.unregister(id));
        assert!(registry.is_empty());
    }
    /// A registry lent no slots accepts no source and reads the system clock; lent slots, it
    /// holds as many sources as they are; taking them back drops its sources, so it reads the
    /// system clock again and accepts none, and slots lent again start empty, the standing as no
    /// report has moved it. Turned red by a registry that keeps a source past the slots it lay
    /// in, or a lending that keeps the old standing.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads the host's date (CLOCK_REALTIME), which the interpreter keeps \
                  from its run"
    )]
    fn a_registry_holds_sources_only_in_the_slots_it_is_lent() {
        let registry: &'static ClockRegistry<'static, Scripted> =
            Box::leak(Box::new(ClockRegistry::new()));
        assert_eq!(registry.register(Scripted::at(1)).err(), Some(RegistryFull));
        assert!(RegisteredOrSystem(registry)
            .try_since_epoch()
            .is_ok_and(|reading| reading.secs > 1_700_000_000));

        registry.lend(slots(2));
        registry.register(Scripted::at(5)).expect("room");
        registry.register(Scripted::at(6)).expect("room");
        assert_eq!(registry.register(Scripted::at(7)).err(), Some(RegistryFull));
        assert_eq!(
            RegisteredOrSystem(registry)
                .try_since_epoch()
                .map(|r| r.secs),
            Ok(5)
        );
        assert!(registry.standing().report_sync_acquired());
        assert!(registry.standing().is_trusted());

        let back = registry.take_back().expect("the slots lent");
        assert_eq!(back.len(), 2);
        assert!(
            back.iter().all(|slot| slot.0.is_none()),
            "their sources dropped"
        );
        assert!(registry.is_empty());
        assert!(registry.take_back().is_none(), "given back once");
        assert_eq!(registry.register(Scripted::at(8)).err(), Some(RegistryFull));
        assert!(RegisteredOrSystem(registry)
            .try_since_epoch()
            .is_ok_and(|reading| reading.secs > 1_700_000_000));

        registry.lend(back);
        assert!(registry.is_empty());
        assert!(
            !registry.standing().is_trusted(),
            "a new lending forgets the reports"
        );
        assert_eq!(registry.standing().changes(), 0);
        let id = registry.register(Scripted::at(9)).expect("room again");
        assert_eq!(
            id,
            SourceId::from_raw(2),
            "handles are not handed out twice"
        );
    }
}
