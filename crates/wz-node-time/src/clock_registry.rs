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
//! let go. It is read on every stamp, so the empty case costs one atomic load. A source is called
//! with no lock held, by as many threads at once as stamp, and may be registered or removed while
//! nodes run, from inside its own read too: a node reads the registry afresh each time, so the
//! order of `register` and the node's construction does not matter.
//!
//! A source is a closure of the program's ([`crate::program_closure`]): the registry owns it from
//! its registration, and its drop runs once, after the last read of it has returned.

use core::ffi::c_void;
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicUsize, Ordering};

use wz_host_sync::{Mutex, OnceLock};

use wz_session_core::epoch::{EpochSource, EpochUnavailable, SinceEpoch};

use crate::program_closure::{call, Calls, Closure, Holds};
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

    /// Whether this was registered after `other`, of two sources one registry holds or held.
    const fn is_after(self, other: Self) -> bool {
        (self.0.wrapping_sub(other.0) as i32) > 0
    }
}

/// The registry holds as many sources as it was built for: the source refused, whose drop runs as
/// this goes.
pub struct RegistryFull(pub ReadCallback);

impl core::fmt::Debug for RegistryFull {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("RegistryFull")
    }
}

/// No source of the registry has the handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotRegistered;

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
pub enum ClockCall {
    /// The context first.
    ContextFirst(ReadFn),
    /// The context last.
    ContextLast(ReadContextLastFn),
}

/// A program's clock: its read function, its drop and the context both are called with. The read
/// is called from whichever thread stamps, possibly several at once, and the drop from the thread
/// that lets go of it or returns from its last read.
pub type ReadCallback = Closure<ClockCall>;

/// The time `read` reads with `context`, a closure's.
fn read_clock(read: ClockCall, context: *mut c_void) -> Result<SinceEpoch, EpochUnavailable> {
    let (mut secs, mut nanos) = (0u64, 0u32);
    // SAFETY: the pointers are to locals that outlive the call; the callback is the program's,
    // under the contract of its closure (`Closure::new`).
    let code = unsafe {
        match read {
            ClockCall::ContextFirst(read) => read(context, &mut secs, &mut nanos),
            ClockCall::ContextLast(read) => read(&mut secs, &mut nanos, context),
        }
    };
    // A callback that says it read a time but names a nanosecond past the second has not read one.
    if code == 0 && nanos < 1_000_000_000 {
        Ok(SinceEpoch { secs, nanos })
    } else {
        Err(EpochUnavailable)
    }
}

wz_session_core::thin_fn! {
    /// One reading of a registry, whatever the sources it holds and how many, so one node type
    /// reads the process's registry and a test's own ([`RegisteredOrSystem`]).
    struct ReadNow: Fn() -> Result<SinceEpoch, EpochUnavailable>;
}

struct Entry {
    id: SourceId,
    source: ReadCallback,
}

/// One place of a registry: what a registry is lent to hold its sources in ([`ClockRegistry::lend`]).
/// It says nothing of whether it holds one, which the registry's count of them does, so a place is
/// one whatever its bytes are and lending it writes none: the places of a process whose program
/// registers no clock map no page.
#[repr(transparent)]
pub struct ClockSlot(MaybeUninit<Entry>);

impl ClockSlot {
    /// An empty place.
    pub const fn new() -> Self {
        Self(MaybeUninit::uninit())
    }
}

impl Default for ClockSlot {
    fn default() -> Self {
        Self::new()
    }
}

/// The slots a registry gave back, and in them the sources it held, let go of: the drop of each
/// runs as this goes, and the slots are used by nothing after. A source being read as the slots
/// were taken back is not among them: its last read runs its drop.
#[must_use = "the drops are the program's, run with no lock held"]
pub struct TakenBack<'s> {
    slots: &'s mut [ClockSlot],
    /// The first `len` slots hold a source each.
    len: usize,
}

impl<'s> TakenBack<'s> {
    /// The slots, every one empty, once the drops have run.
    pub fn into_slots(mut self) -> &'s mut [ClockSlot] {
        self.let_go();
        core::mem::take(&mut self.slots)
    }

    fn let_go(&mut self) {
        let len = core::mem::take(&mut self.len);
        for slot in self.slots.iter_mut().take(len) {
            // SAFETY: the first `len` slots held an entry each, and none is counted now.
            unsafe { slot.0.assume_init_drop() };
        }
    }
}

impl Drop for TakenBack<'_> {
    fn drop(&mut self) {
        self.let_go();
    }
}

/// The registered sources, the first `len` places of the slots lent in registration order, each
/// holding one, and none while no slots are lent.
struct Table<'s> {
    next_id: u32,
    len: usize,
    entries: Option<&'s mut [ClockSlot]>,
    /// The reads in flight of the sources held, and of those let go of while they were read.
    calls: Calls,
}

impl<'s> Table<'s> {
    /// The sources registered, in registration order.
    fn registered(&self) -> &[Entry] {
        let held = self
            .entries
            .as_deref()
            .and_then(|entries| entries.get(..self.len))
            .unwrap_or(&[]);
        // SAFETY: the first `len` places hold an entry each (the table's own rule), and a place
        // lies as the entry in it does (`repr(transparent)`, twice).
        unsafe { &*(held as *const [ClockSlot] as *const [Entry]) }
    }

    /// Hold `slots`, every one empty, in place of those held.
    fn exchange(&mut self, slots: Option<&'s mut [ClockSlot]>) -> Option<TakenBack<'s>> {
        let len = core::mem::take(&mut self.len);
        let slots = core::mem::replace(&mut self.entries, slots)?;
        let mut kept = 0;
        for at in 0..len {
            let Some(slot) = slots.get(at) else {
                break;
            };
            // SAFETY: the first `len` places held an entry each, read out once each, in order: the
            // places written below are among those read already.
            let Entry { id, source } = unsafe { slot.0.assume_init_read() };
            let Some(source) = self.calls.let_go(id.0, source) else {
                continue;
            };
            if let Some(place) = slots.get_mut(kept) {
                place.0.write(Entry { id, source });
                kept += 1;
            }
        }
        Some(TakenBack { slots, len: kept })
    }
}

impl Holds for Table<'_> {
    type Call = ClockCall;

    fn calls(&mut self) -> &mut Calls {
        &mut self.calls
    }

    fn holds(&self, registration: u32) -> bool {
        self.registered()
            .iter()
            .any(|entry| entry.id.0 == registration)
    }
}

impl Drop for Table<'_> {
    fn drop(&mut self) {
        drop(self.exchange(None));
    }
}

/// The sources registered with a node, in registration order, in the slots lent to it for as long
/// as `'s`: as many as they are, and none while it holds no slots.
pub struct ClockRegistry<'s> {
    /// `Table::len` as of the last change, so the empty registry is read without a lock.
    count: AtomicUsize,
    table: Mutex<Table<'s>>,
    /// How far the registered clocks are to be trusted, as the host reports it. The registered
    /// clocks are the process's, and so is what the host knows about them: every node that reads
    /// the registry shares this one standing.
    standing: OnceLock<StandingCell>,
}

impl<'s> ClockRegistry<'s> {
    /// A registry that holds no slots, so accepts no source until it is lent some.
    pub const fn new() -> Self {
        Self {
            count: AtomicUsize::new(0),
            table: Mutex::new(Table {
                next_id: 0,
                len: 0,
                entries: None,
                calls: Calls::new(),
            }),
            standing: OnceLock::new(),
        }
    }

    /// A registry over `slots`, empty. No slot accepts none.
    pub fn over(slots: &'s mut [ClockSlot]) -> Self {
        let registry = Self::new();
        drop(registry.lend(slots));
        registry
    }

    /// The standing of the clocks registered here, which the host reports through it.
    pub fn standing(&self) -> &StandingCell {
        self.standing.get_or_init(StandingCell::new)
    }

    /// Hold the sources in `slots` from now on, in place of any slots held before, which are given
    /// back: a registry lent new slots starts with no source and with its standing as no report has
    /// moved it, since what the host said was of the clocks it held. No slot is written.
    pub fn lend(&self, slots: &'s mut [ClockSlot]) -> Option<TakenBack<'s>> {
        self.exchange(Some(slots))
    }

    /// Give the slots back: once it returns no reader is in them and none will be, so their memory
    /// may go when what is given back has. The registry accepts no source until it is lent slots
    /// again. A source being read is not waited for.
    pub fn take_back(&self) -> Option<TakenBack<'s>> {
        self.exchange(None)
    }

    // Out of line: a lend and a giving back are the same change of the table, under its lock.
    #[inline(never)]
    fn exchange(&self, slots: Option<&'s mut [ClockSlot]>) -> Option<TakenBack<'s>> {
        let lent = slots.is_some();
        let mut table = self.table.lock();
        let held = table.exchange(slots);
        self.count.store(0, Ordering::Release);
        if lent {
            self.standing().reset();
        }
        held
    }

    /// Register `source` after the ones already here.
    pub fn register(&self, source: ReadCallback) -> Result<SourceId, RegistryFull> {
        let mut guard = self.table.lock();
        let table = &mut *guard;
        let at = table.len;
        let Some(place) = table
            .entries
            .as_deref_mut()
            .and_then(|entries| entries.get_mut(at))
        else {
            return Err(RegistryFull(source));
        };
        let id = SourceId(table.next_id);
        place.0.write(Entry { id, source });
        table.next_id = table.next_id.wrapping_add(1);
        table.len = at + 1;
        self.count.store(table.len, Ordering::Release);
        Ok(id)
    }

    /// Remove a source: the source, for the caller to let go of once it holds nothing a drop of the
    /// program's may ask for, or `None` where it is being read and its last read lets go of it.
    #[must_use = "its drop is the program's, run with no lock held"]
    pub fn unregister(&self, id: SourceId) -> Result<Option<ReadCallback>, NotRegistered> {
        let mut guard = self.table.lock();
        let table = &mut *guard;
        let at = table
            .registered()
            .iter()
            .position(|entry| entry.id == id)
            .ok_or(NotRegistered)?;
        let len = table.len;
        let after = table
            .entries
            .as_deref_mut()
            .and_then(|entries| entries.get_mut(at..len))
            .ok_or(NotRegistered)?;
        // The ones after it move up a place, so the order they were registered in is kept.
        after.rotate_left(1);
        let removed = after.last().ok_or(NotRegistered)?;
        // SAFETY: the place holds the entry found, and the table counts it no more.
        let Entry { source, .. } = unsafe { removed.0.assume_init_read() };
        table.len = len.saturating_sub(1);
        self.count.store(table.len, Ordering::Release);
        Ok(table.calls.let_go(id.0, source))
    }

    /// How many sources are registered.
    pub fn len(&self) -> usize {
        self.count.load(Ordering::Acquire)
    }

    /// Whether none is registered.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The first registered source that can say what time it is, or the system clock when none is
    /// registered. The sources asked are those registered as the reading begins, each with no lock
    /// held, and one removed before its turn is passed over.
    fn read_registered_or_system(&self) -> Result<SinceEpoch, EpochUnavailable> {
        if self.is_empty() {
            return SystemEpoch.try_since_epoch();
        }
        let (mut asked, mut last) = (None::<SourceId>, None::<SourceId>);
        loop {
            let read = call(
                &self.table,
                |table| {
                    let registered = table.registered();
                    let last = match last {
                        Some(last) => last,
                        None => *last.insert(registered.last()?.id),
                    };
                    let next = registered
                        .iter()
                        .find(|entry| asked.is_none_or(|asked| entry.id.is_after(asked)))?;
                    if next.id.is_after(last) {
                        return None;
                    }
                    asked = Some(next.id);
                    Some((next.id.0, &next.source))
                },
                read_clock,
            );
            match read {
                Some(Ok(now)) => return Ok(now),
                Some(Err(_)) => {}
                None => break,
            }
        }
        if asked.is_some() {
            Err(EpochUnavailable)
        } else {
            SystemEpoch.try_since_epoch()
        }
    }
}

impl Default for ClockRegistry<'_> {
    fn default() -> Self {
        Self::new()
    }
}

/// The time a node reads: the registered sources when there are any, the system clock when there
/// are none.
#[derive(Clone, Copy)]
pub struct RegisteredOrSystem(ReadNow<'static>);

// SAFETY: what it holds is a shared borrow of a registry, which is `Sync` (`over`), and the
// address of a function.
unsafe impl Send for RegisteredOrSystem {}
// SAFETY: as above.
unsafe impl Sync for RegisteredOrSystem {}

impl RegisteredOrSystem {
    /// The time read from `registry`.
    pub fn over(registry: &'static ClockRegistry<'static>) -> Self {
        const fn shared<T: Sync>(_: &T) {}
        shared(registry);
        Self(ReadNow::over(
            registry,
            ClockRegistry::read_registered_or_system,
        ))
    }
}

impl EpochSource for RegisteredOrSystem {
    fn try_since_epoch(&self) -> Result<SinceEpoch, EpochUnavailable> {
        self.0.call()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use core::sync::atomic::AtomicU64;

    /// A clock that says the time it was given, or that it cannot, and counts its drops.
    struct Scripted {
        /// 0 for a clock that cannot say.
        secs: AtomicU64,
        drops: AtomicUsize,
    }

    impl Scripted {
        fn at(secs: u64) -> &'static Self {
            Box::leak(Box::new(Self {
                secs: AtomicU64::new(secs),
                drops: AtomicUsize::new(0),
            }))
        }

        fn context(&'static self) -> *mut c_void {
            (self as *const Self).cast_mut().cast()
        }

        fn source(&'static self) -> ReadCallback {
            // SAFETY: the read and the drop touch only the leaked context's atomics.
            unsafe {
                Closure::new(
                    ClockCall::ContextLast(read_scripted),
                    Some(drop_scripted),
                    self.context(),
                )
            }
        }

        fn cannot_say(&self) {
            self.secs.store(0, Ordering::Relaxed);
        }

        fn drops(&self) -> usize {
            self.drops.load(Ordering::Relaxed)
        }
    }

    unsafe extern "C" fn read_scripted(
        secs: *mut u64,
        nanos: *mut u32,
        context: *mut c_void,
    ) -> i8 {
        // SAFETY: a leaked `Scripted`, and the reader's locals.
        unsafe {
            let at = (*context.cast::<Scripted>()).secs.load(Ordering::Relaxed);
            if at == 0 {
                return -1;
            }
            *secs = at;
            *nanos = 5;
        }
        0
    }

    unsafe extern "C" fn drop_scripted(context: *mut c_void) {
        // SAFETY: a leaked `Scripted`.
        unsafe { &*context.cast::<Scripted>() }
            .drops
            .fetch_add(1, Ordering::Relaxed);
    }

    /// `n` empty slots, leaked so they outlive the test.
    fn slots(n: usize) -> &'static mut [ClockSlot] {
        (0..n).map(|_| ClockSlot::new()).collect::<Vec<_>>().leak()
    }

    fn leaked(n: usize) -> &'static ClockRegistry<'static> {
        Box::leak(Box::new(ClockRegistry::over(slots(n))))
    }

    /// Remove `id` and let go of what it was. Whether it was registered.
    fn removed(registry: &ClockRegistry<'_>, id: SourceId) -> bool {
        registry.unregister(id).is_ok()
    }

    /// Lending writes no byte of the slots, whatever they hold, and neither does taking them back: a
    /// program that registers no clock leaves their page unmapped. Turned red by a lend that writes
    /// an empty mark in each.
    #[test]
    fn a_lend_and_a_taking_back_write_no_slot() {
        let bytes = core::mem::size_of::<[ClockSlot; 3]>();
        let memory: &'static mut [u64] = std::vec![0x5a5a_5a5a_5a5a_5a5a; bytes.div_ceil(8)].leak();
        let at = memory.as_mut_ptr();
        // SAFETY: the leaked words hold three slots, aligned as one is, and any bytes are a slot's.
        let slots = unsafe { core::slice::from_raw_parts_mut(at.cast::<ClockSlot>(), 3) };
        let registry = ClockRegistry::new();
        drop(registry.lend(slots));
        assert!(registry.is_empty(), "no source, whatever the bytes were");
        assert_eq!(
            registry.take_back().map(|back| back.into_slots().len()),
            Some(3)
        );
        // SAFETY: the words are the test's again, each written when they were made.
        let words = unsafe { core::slice::from_raw_parts(at, bytes.div_ceil(8)) };
        assert!(words.iter().all(|word| *word == 0x5a5a_5a5a_5a5a_5a5a));
    }

    /// Every source is dropped once: the one removed as it is removed, those left as the slots are
    /// taken back, and those of a registry let go of with it. Turned red by a removal that keeps
    /// what it took out or drops its neighbour, a taking back that keeps a source, or a registry
    /// whose end leaves one.
    #[test]
    fn a_source_is_dropped_once_by_whichever_way_it_leaves() {
        let kept = [1, 2, 3, 4].map(Scripted::at);
        let drops = |at: usize| kept[at].drops();
        let registry = ClockRegistry::over(slots(3));
        let ids: Vec<SourceId> = (0..3)
            .map(|at| registry.register(kept[at].source()).expect("room"))
            .collect();
        assert_eq!(
            registry
                .register(kept[3].source())
                .map_err(|refused| drop(refused)),
            Err(())
        );
        assert_eq!(drops(3), 1, "the one refused");
        assert_eq!((drops(0), drops(1), drops(2)), (0, 0, 0), "CONTROL");
        assert!(removed(&registry, ids[1]));
        assert_eq!((drops(0), drops(1), drops(2)), (0, 1, 0), "the one removed");
        let back = registry.take_back().expect("the slots lent");
        assert_eq!((drops(0), drops(2)), (0, 0), "not under the lock");
        assert_eq!(back.into_slots().len(), 3);
        assert_eq!((drops(0), drops(1), drops(2)), (1, 1, 1), "the others");
        assert!(registry.take_back().is_none(), "nothing is lent any more");
        assert!(registry.lend(slots(1)).is_none());
        registry.register(kept[3].source()).expect("room again");
        assert_eq!(drops(3), 1, "CONTROL");
        drop(registry);
        assert_eq!(drops(3), 2, "a registry's end drops what it holds");
    }

    #[test]
    fn with_nothing_registered_the_node_reads_the_system_clock() {
        let reading = RegisteredOrSystem::over(leaked(2))
            .try_since_epoch()
            .expect("the system clock answers");
        assert!(reading.secs > 1_700_000_000, "a post-2023 system time");
    }

    #[test]
    fn a_registered_source_replaces_the_system_clock() {
        let registry = leaked(2);
        registry.register(Scripted::at(42).source()).expect("room");
        let reading = RegisteredOrSystem::over(registry)
            .try_since_epoch()
            .expect("the source answers");
        assert_eq!(reading.secs, 42);
    }

    #[test]
    fn the_first_source_that_can_answer_answers() {
        let registry = leaked(3);
        let first = Scripted::at(1);
        registry.register(first.source()).expect("room");
        registry.register(Scripted::at(2).source()).expect("room");
        let node = RegisteredOrSystem::over(registry);

        assert_eq!(node.try_since_epoch().expect("first").secs, 1);
        first.cannot_say();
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
        only.cannot_say();
        registry.register(only.source()).expect("room");
        assert_eq!(
            RegisteredOrSystem::over(registry).try_since_epoch(),
            Err(EpochUnavailable),
            "the system clock is not the fallback of a clock the application chose"
        );
    }

    #[test]
    fn the_registry_holds_its_capacity_and_a_removal_makes_room() {
        let registry = leaked(1);
        let id = registry.register(Scripted::at(1).source()).expect("room");
        assert!(registry.register(Scripted::at(2).source()).is_err());
        assert!(removed(registry, id));
        assert!(!removed(registry, id), "removed once");
        assert!(registry.is_empty());
        assert!(registry.register(Scripted::at(3).source()).is_ok());
    }

    #[test]
    fn a_registry_of_no_capacity_accepts_nothing() {
        assert!(leaked(0).register(Scripted::at(1).source()).is_err());
    }

    /// A removal closes the gap it leaves: the sources after it keep their order, and one
    /// registered next goes after all of them.
    #[test]
    fn a_removal_keeps_the_order_the_others_were_registered_in() {
        let registry = leaked(3);
        let (one, two, three) = (Scripted::at(1), Scripted::at(2), Scripted::at(3));
        let first = registry.register(one.source()).expect("room");
        registry.register(two.source()).expect("room");
        registry.register(three.source()).expect("room");
        assert!(removed(registry, first));
        assert_eq!(registry.len(), 2);
        registry
            .register(Scripted::at(4).source())
            .expect("the removal made room");
        let node = RegisteredOrSystem::over(registry);

        assert_eq!(node.try_since_epoch().expect("second").secs, 2);
        two.cannot_say();
        assert_eq!(node.try_since_epoch().expect("third").secs, 3);
        three.cannot_say();
        assert_eq!(
            node.try_since_epoch().expect("the latest").secs,
            4,
            "the one registered last is read last"
        );
    }

    #[test]
    fn removing_the_last_source_returns_to_the_system_clock() {
        let registry = leaked(1);
        let id = registry.register(Scripted::at(7).source()).expect("room");
        let node = RegisteredOrSystem::over(registry);
        assert_eq!(node.try_since_epoch().expect("source").secs, 7);
        assert!(removed(registry, id));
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
        *nanos = 6;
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

    #[test]
    fn a_callback_that_reads_a_time_is_an_epoch_source() {
        let at = AtomicU64::new(123);
        let context = (&at as *const AtomicU64).cast_mut().cast();
        let read = || read_clock(ClockCall::ContextFirst(read_from_context), context);
        assert_eq!(
            read(),
            Ok(SinceEpoch {
                secs: 123,
                nanos: 6
            })
        );
        at.store(0, Ordering::Relaxed);
        assert_eq!(read(), Err(EpochUnavailable));
    }

    #[test]
    fn a_callback_naming_a_nanosecond_past_the_second_has_not_read_a_time() {
        assert_eq!(
            read_clock(
                ClockCall::ContextFirst(reads_a_bad_nanosecond),
                core::ptr::null_mut()
            ),
            Err(EpochUnavailable)
        );
    }

    /// A read that takes its context last is handed the context it was registered with, last.
    #[test]
    fn a_callback_taking_its_context_last_is_read_with_it() {
        let clock = Scripted::at(77);
        let read = || read_clock(ClockCall::ContextLast(read_scripted), clock.context());
        assert_eq!(read(), Ok(SinceEpoch { secs: 77, nanos: 5 }));
        clock.cannot_say();
        assert_eq!(read(), Err(EpochUnavailable));
    }

    /// A callback is held in the registry's own place: registering one up to the capacity and
    /// removing it again leaves the registry as it was. One registered with no drop is let go of
    /// with none run.
    #[test]
    fn callbacks_are_registered_in_place_up_to_the_capacity() {
        let registry = leaked(1);
        let at = AtomicU64::new(9);
        // SAFETY: the callback reads the local through the context, and the source is removed
        // before the local goes.
        let source = || unsafe {
            Closure::new(
                ClockCall::ContextFirst(read_from_context),
                None,
                (&at as *const AtomicU64).cast_mut().cast(),
            )
        };
        let id = registry.register(source()).expect("room");
        assert!(registry.register(source()).is_err());
        assert_eq!(
            RegisteredOrSystem::over(registry).try_since_epoch(),
            Ok(SinceEpoch { secs: 9, nanos: 6 })
        );
        assert!(removed(registry, id));
        assert!(registry.is_empty());
    }

    /// A registry lent no slots accepts no source and reads the system clock; lent slots, it
    /// holds as many sources as they are; taking them back drops its sources, so it reads the
    /// system clock again and accepts none, and slots lent again start empty, the standing as no
    /// report has moved it. Turned red by a registry that keeps a source past the slots it lay
    /// in, or a lending that keeps the old standing.
    #[test]
    fn a_registry_holds_sources_only_in_the_slots_it_is_lent() {
        let registry: &'static ClockRegistry<'static> = Box::leak(Box::new(ClockRegistry::new()));
        assert!(registry.register(Scripted::at(1).source()).is_err());
        assert!(RegisteredOrSystem::over(registry)
            .try_since_epoch()
            .is_ok_and(|reading| reading.secs > 1_700_000_000));

        drop(registry.lend(slots(2)));
        registry.register(Scripted::at(5).source()).expect("room");
        registry.register(Scripted::at(6).source()).expect("room");
        assert!(registry.register(Scripted::at(7).source()).is_err());
        assert_eq!(
            RegisteredOrSystem::over(registry)
                .try_since_epoch()
                .map(|r| r.secs),
            Ok(5)
        );
        assert!(registry.standing().report_sync_acquired());
        assert!(registry.standing().is_trusted());

        let back = registry.take_back().expect("the slots lent").into_slots();
        assert_eq!(back.len(), 2);
        assert!(registry.is_empty());
        assert!(registry.take_back().is_none(), "given back once");
        assert!(registry.register(Scripted::at(8).source()).is_err());
        assert!(RegisteredOrSystem::over(registry)
            .try_since_epoch()
            .is_ok_and(|reading| reading.secs > 1_700_000_000));

        drop(registry.lend(back));
        assert!(registry.is_empty());
        assert!(
            !registry.standing().is_trusted(),
            "a new lending forgets the reports"
        );
        assert_eq!(registry.standing().changes(), 0);
        let id = registry
            .register(Scripted::at(9).source())
            .expect("room again");
        assert_eq!(
            id,
            SourceId::from_raw(2),
            "handles are not handed out twice"
        );
    }

    /// A reading passes over a source that leaves the registry before its turn and asks none that
    /// joins after it began, and each source is asked with no lock held: one that takes itself back
    /// from inside its read, and registers another, still answers. Turned red by a reading that
    /// holds the registry while it calls, or that goes on for as long as sources join.
    #[test]
    fn a_reading_asks_the_sources_registered_as_it_began() {
        struct Moves {
            registry: &'static ClockRegistry<'static>,
            own: AtomicUsize,
            asked: AtomicUsize,
        }
        /// Cannot say the time, and goes to the end of the registry.
        unsafe extern "C" fn move_to_the_end(_: *mut u64, _: *mut u32, context: *mut c_void) -> i8 {
            // SAFETY: a leaked `Moves`.
            let this = unsafe { &*context.cast::<Moves>() };
            this.asked.fetch_add(1, Ordering::Relaxed);
            let own = SourceId::from_raw(this.own.load(Ordering::Relaxed) as u32);
            assert!(removed(this.registry, own));
            join(this);
            -1
        }
        fn join(this: &'static Moves) {
            // SAFETY: the read touches only the leaked context and its registry.
            let source = unsafe {
                Closure::new(
                    ClockCall::ContextLast(move_to_the_end),
                    None,
                    (this as *const Moves).cast_mut().cast(),
                )
            };
            let id = this.registry.register(source).expect("room");
            this.own.store(id.into_raw() as usize, Ordering::Relaxed);
        }
        let registry = leaked(2);
        let moves: &'static Moves = Box::leak(Box::new(Moves {
            registry,
            own: AtomicUsize::new(0),
            asked: AtomicUsize::new(0),
        }));
        join(moves);
        let node = RegisteredOrSystem::over(registry);
        assert_eq!(node.try_since_epoch(), Err(EpochUnavailable));
        assert_eq!(moves.asked.load(Ordering::Relaxed), 1, "asked once");
        registry
            .register(Scripted::at(8).source())
            .expect("room for one more");
        assert_eq!(node.try_since_epoch().map(|now| now.secs), Ok(8));
        assert_eq!(moves.asked.load(Ordering::Relaxed), 2);
        assert_eq!(registry.len(), 2);
    }
}
