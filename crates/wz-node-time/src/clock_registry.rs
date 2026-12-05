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
//! The registry holds its sources in place, as many as it was built for, so registering one
//! after a session opened takes no heap. It is read on every stamp, so the empty case costs one
//! atomic load and the others a shared lock. A source may be registered or removed while nodes run: a node reads the registry
//! afresh each time, so the order of `register` and the node's construction does not matter.

use core::ffi::c_void;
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
/// process's registry ([`GLOBAL`]) holds.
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

    /// The first registered source that can say what time it is. `EpochUnavailable` when none
    /// can.
    fn read_registered(&self) -> Result<SinceEpoch, EpochUnavailable>;

    /// The standing of the clocks registered here, which the host reports through it.
    fn standing(&self) -> &StandingCell;
}

struct Entry<S> {
    id: SourceId,
    source: S,
}

/// The registered sources, the first `len` places in registration order.
struct Table<S, const N: usize> {
    next_id: u32,
    len: usize,
    entries: [Option<Entry<S>>; N],
}

/// The sources of type `S` registered with a node, in registration order, up to `N`.
pub struct ClockRegistry<S, const N: usize> {
    /// `Table::len` as of the last change, so the empty registry is read without a lock.
    count: AtomicUsize,
    table: RwLock<Table<S, N>>,
    /// How far the registered clocks are to be trusted, as the host reports it. The registered
    /// clocks are the process's, and so is what the host knows about them: every node that reads
    /// the registry shares this one standing.
    standing: OnceLock<StandingCell>,
}

impl<S: EpochSource, const N: usize> ClockRegistry<S, N> {
    const VACANT: Option<Entry<S>> = None;

    /// A registry for `N` sources, empty. `0` accepts none.
    pub const fn new() -> Self {
        Self {
            count: AtomicUsize::new(0),
            table: RwLock::new(Table {
                next_id: 0,
                len: 0,
                entries: [Self::VACANT; N],
            }),
            standing: OnceLock::new(),
        }
    }

    /// The standing of the clocks registered here, which the host reports through it.
    pub fn standing(&self) -> &StandingCell {
        self.standing.get_or_init(StandingCell::new)
    }

    /// Register `source` after the ones already here.
    pub fn register(&self, source: S) -> Result<SourceId, RegistryFull> {
        let mut guard = self.table.write();
        let table = &mut *guard;
        let at = table.len;
        let Some(place) = table.entries.get_mut(at) else {
            return Err(RegistryFull);
        };
        let id = SourceId(table.next_id);
        *place = Some(Entry { id, source });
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
        let Some(at) = table.entries[..len]
            .iter()
            .position(|entry| entry.as_ref().is_some_and(|entry| entry.id == id))
        else {
            return false;
        };
        // The ones after it move up a place, so the order they were registered in is kept.
        table.entries[at..len].rotate_left(1);
        table.entries[len - 1] = None;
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

    /// The first registered source that can say what time it is. `EpochUnavailable` when none can.
    fn read_registered(&self) -> Result<SinceEpoch, EpochUnavailable> {
        let table = self.table.read();
        table.entries[..table.len]
            .iter()
            .flatten()
            .find_map(|entry| entry.source.try_since_epoch().ok())
            .ok_or(EpochUnavailable)
    }
}

impl<S: EpochSource, const N: usize> Default for ClockRegistry<S, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: EpochSource + Send + Sync, const N: usize> ClockSources for ClockRegistry<S, N> {
    fn is_empty(&self) -> bool {
        ClockRegistry::is_empty(self)
    }

    fn read_registered(&self) -> Result<SinceEpoch, EpochUnavailable> {
        ClockRegistry::read_registered(self)
    }

    fn standing(&self) -> &StandingCell {
        ClockRegistry::standing(self)
    }
}

/// The registry every node of the process reads, sized by the `CLOCK_SOURCES` limit.
pub static GLOBAL: ClockRegistry<ReadCallback, { wz_session_core::caps::CLOCK_SOURCES }> =
    ClockRegistry::new();

/// The time a node reads: the registered sources when there are any, the system clock when there
/// are none.
#[derive(Clone, Copy)]
pub struct RegisteredOrSystem(pub &'static dyn ClockSources);

impl EpochSource for RegisteredOrSystem {
    fn try_since_epoch(&self) -> Result<SinceEpoch, EpochUnavailable> {
        if self.0.is_empty() {
            SystemEpoch.try_since_epoch()
        } else {
            self.0.read_registered()
        }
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

    fn leaked<const N: usize>() -> &'static ClockRegistry<Scripted, N> {
        Box::leak(Box::new(ClockRegistry::new()))
    }

    #[test]
    fn with_nothing_registered_the_node_reads_the_system_clock() {
        let reading = RegisteredOrSystem(leaked::<2>())
            .try_since_epoch()
            .expect("the system clock answers");
        assert!(reading.secs > 1_700_000_000, "a post-2023 system time");
    }

    #[test]
    fn a_registered_source_replaces_the_system_clock() {
        let registry = leaked::<2>();
        registry.register(Scripted::at(42)).expect("room");
        let reading = RegisteredOrSystem(registry)
            .try_since_epoch()
            .expect("the source answers");
        assert_eq!(reading.secs, 42);
    }

    #[test]
    fn the_first_source_that_can_answer_answers() {
        let registry = leaked::<3>();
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
        let registry = leaked::<2>();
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
        let registry = leaked::<1>();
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
            leaked::<0>().register(Scripted::at(1)).err(),
            Some(RegistryFull)
        );
    }

    /// A removal closes the gap it leaves: the sources after it keep their order, and one
    /// registered next goes after all of them.
    #[test]
    fn a_removal_keeps_the_order_the_others_were_registered_in() {
        let registry = leaked::<3>();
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
        let registry = leaked::<1>();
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
        let registry: &'static ClockRegistry<ReadCallback, 1> =
            Box::leak(Box::new(ClockRegistry::new()));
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
}
