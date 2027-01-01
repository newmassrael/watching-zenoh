// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session allocates for its endpoints: nothing once it is open, and at its open nothing
//! for each endpoint when its source writes the texts into its rows itself. A session whose link
//! is lost dials its endpoints again with no memory of the heap: the text of each endpoint is a
//! row its open wrote, a dial names its row, and the refusal of a dial keeps the endpoint in a
//! row's length. The allocations counted are the calling thread's, the thread a cooperative
//! session's open and reads run on.
//!
//! The sessions that stand on a face run in the simulated world (`tests::sim`) under each seed of
//! its list: the stand-in and the network run on the test's thread, and what they allocate is the
//! world's and left out of the count (`uncounted`). The opens refused before they stand on one run
//! over the host's links, whose arena reservations are their subject.

use std::alloc::{GlobalAlloc, Layout, System};
use std::backtrace::Backtrace;
use std::cell::{Cell, RefCell};
#[cfg(wz_link_pipeline)]
use std::ops::RangeInclusive;
#[cfg(all(unix, feature = "threads"))]
use std::sync::atomic::AtomicU32;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use crate::tests::{host_links, HostLinks};
use crate::LinkCount;
use wz_capi_port::SessionDrive;
use wz_runtime_coop::link_cells::CountKind;
use wz_runtime_coop::session_drive::{
    BodyPlace, LinkWait, LinkWaits, LinksRefused, Locator, SessionLinks, WaitOn,
};
use wz_runtime_posix::host;
use wz_session_core::link_life::LinkPhase;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::transport_refusal::LinkOpenError;

use super::sim::{each_seed, DialEngine, DialPlan, Dials, Sim, StandIn};
use super::{client_config, CatchAll, Command, LOOPBACK};
use crate::arena::{AllocatorMemory, AnyMemory};
use crate::open_source::{OpenInput, OpenSource, RowText};
use crate::{CoopConfig, EngineHold, OpenError, OpenKeyIds, Session};

thread_local! {
    /// Whether the thread's allocations are being counted.
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    /// The thread's allocations counted.
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
    /// The bytes the thread's allocations took while it counted, less those it gave back.
    static HELD_BYTES: Cell<i64> = const { Cell::new(0) };
    /// The layout of an allocation the heap refuses on the thread, once, and how many allocations
    /// of that layout it lets through first (`refuse_after`).
    static REFUSED: Cell<Option<(Layout, usize)>> = const { Cell::new(None) };
    /// The allocations the thread is still given while it counts before one of them is refused,
    /// while it asks for that ([`refused_at`]).
    static GIVEN: Cell<Option<usize>> = const { Cell::new(None) };
    /// The longest block the thread took while it counted.
    static LONGEST: Cell<usize> = const { Cell::new(0) };
    /// The stack that asked for the allocation [`refused_at`] refused last on the thread.
    static ASKED_BY: RefCell<Option<Backtrace>> = const { RefCell::new(None) };
}

#[cfg(wz_link_pipeline)]
thread_local! {
    /// The shortest and the longest block of the heap [`watching`] counts on the thread.
    static WATCHED_LENS: Cell<(usize, usize)> = const { Cell::new(NO_LENS) };
    /// The thread's blocks of those lengths.
    static WATCHED: Cell<Blocks> = const { Cell::new(Blocks::NONE) };
}

/// Lengths no block has.
#[cfg(wz_link_pipeline)]
const NO_LENS: (usize, usize) = (1, 0);

/// The blocks of the heap of the lengths [`watching`] counts.
#[cfg(wz_link_pipeline)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Blocks {
    /// The blocks made.
    pub(crate) made: i64,
    /// The blocks made and not given back.
    pub(crate) held: i64,
}

#[cfg(wz_link_pipeline)]
impl Blocks {
    const NONE: Self = Self { made: 0, held: 0 };
}

/// The system's allocator, which counts the allocations of a thread that asks it to
/// ([`counted`]).
struct Counting;

impl Counting {
    /// Count one allocation of `len` bytes, on a thread that counts.
    fn note(len: usize) {
        let _ = COUNTING.try_with(|on| {
            if on.get() {
                let _ = ALLOCATIONS.try_with(|count| count.set(count.get().saturating_add(1)));
                let _ = LONGEST.try_with(|longest| longest.set(longest.get().max(len)));
            }
        });
    }

    /// Count `bytes` taken (given back, when negative) by a call that answered, on a thread that
    /// counts.
    fn hold(bytes: i64) {
        let _ = COUNTING.try_with(|on| {
            if on.get() {
                let _ = HELD_BYTES.try_with(|held| held.set(held.get().saturating_add(bytes)));
            }
        });
    }

    /// Count a block of `len` bytes made, or given back, on a thread that counts and watches
    /// blocks of that length.
    #[cfg(wz_link_pipeline)]
    fn watch(len: usize, made: bool) {
        let counting = COUNTING.try_with(Cell::get).unwrap_or(false);
        let (least, most) = WATCHED_LENS.try_with(Cell::get).unwrap_or(NO_LENS);
        if !counting || len < least || len > most {
            return;
        }
        let _ = WATCHED.try_with(|watched| {
            let blocks = watched.get();
            watched.set(if made {
                Blocks {
                    made: blocks.made.saturating_add(1),
                    held: blocks.held.saturating_add(1),
                }
            } else {
                Blocks {
                    held: blocks.held.saturating_sub(1),
                    ..blocks
                }
            });
        });
    }

    #[cfg(not(wz_link_pipeline))]
    fn watch(_len: usize, _made: bool) {}

    /// Whether the allocation this thread asks for is the one [`refused_at`] named, refused
    /// once.
    fn refuses_this() -> bool {
        if !COUNTING.try_with(Cell::get).unwrap_or(false) {
            return false;
        }
        let refuses = GIVEN
            .try_with(|given| {
                let left = given.get();
                given.set(left.and_then(|left| left.checked_sub(1)));
                left == Some(0)
            })
            .unwrap_or(false);
        if refuses {
            // Its own allocations are no part of what is counted; its names are read only where a
            // test tells them ([`TellsTheRefused`]).
            uncounted(|| {
                ASKED_BY.with(|asked| *asked.borrow_mut() = Some(Backtrace::force_capture()))
            });
        }
        refuses
    }

    /// Whether the heap refuses an allocation of `layout` on this thread now: the one
    /// `refuse_after` or [`refused_at`] named, refused once.
    fn refuses(layout: Layout) -> bool {
        if Self::refuses_this() {
            return true;
        }
        REFUSED
            .try_with(|refused| match refused.get() {
                Some((named, 0)) if named == layout => {
                    refused.set(None);
                    true
                }
                Some((named, first)) if named == layout => {
                    refused.set(Some((named, first.saturating_sub(1))));
                    false
                }
                _ => false,
            })
            .unwrap_or(false)
    }

    /// The bytes of a layout, as a count of the bytes held.
    fn bytes(size: usize) -> i64 {
        i64::try_from(size).unwrap_or(i64::MAX)
    }
}

// SAFETY: every call is the system allocator's, with the caller's arguments; counting touches a
// thread's own cells and allocates nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if Self::refuses(layout) {
            return core::ptr::null_mut();
        }
        Self::note(layout.size());
        // SAFETY: the caller's contract of `GlobalAlloc::alloc`, handed on.
        let place = unsafe { System.alloc(layout) };
        if !place.is_null() {
            Self::hold(Self::bytes(layout.size()));
            Self::watch(layout.size(), true);
        }
        place
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if Self::refuses(layout) {
            return core::ptr::null_mut();
        }
        Self::note(layout.size());
        // SAFETY: the caller's contract of `GlobalAlloc::alloc_zeroed`, handed on.
        let place = unsafe { System.alloc_zeroed(layout) };
        if !place.is_null() {
            Self::hold(Self::bytes(layout.size()));
            Self::watch(layout.size(), true);
        }
        place
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if Self::refuses_this() {
            return core::ptr::null_mut();
        }
        Self::note(new_size);
        // SAFETY: the caller's contract of `GlobalAlloc::realloc`, handed on.
        let place = unsafe { System.realloc(ptr, layout, new_size) };
        if !place.is_null() {
            Self::hold(Self::bytes(new_size).saturating_sub(Self::bytes(layout.size())));
            Self::watch(layout.size(), false);
            Self::watch(new_size, true);
        }
        place
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        Self::hold(Self::bytes(layout.size()).saturating_neg());
        Self::watch(layout.size(), false);
        // SAFETY: the caller's contract of `GlobalAlloc::dealloc`, handed on.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The allocations this thread makes while `f` runs: what every test of this crate that holds a
/// path to allocate nothing after the open counts with, over this one allocator.
pub(crate) fn counted(f: impl FnOnce()) -> u64 {
    ALLOCATIONS.with(|count| count.set(0));
    COUNTING.with(|on| on.set(true));
    f();
    COUNTING.with(|on| on.set(false));
    ALLOCATIONS.with(Cell::get)
}

/// The blocks of the heap a link takes for the first message it sends once it is up: none where the
/// session's open made its buffers, and one where they are its pipeline's (`link-pipeline`,
/// docs/design/link-buffer-supply.md section 4), whose queue makes a batch when it is first wanted
/// and lends it again from then on.
#[cfg(any(
    all(feature = "push", feature = "listen"),
    wz_promises,
    all(
        feature = "shared-key-ids",
        feature = "listen",
        feature = "query",
        feature = "queryable",
        feature = "threads"
    )
))]
pub(super) const FIRST_MESSAGE_BLOCKS: u64 = if cfg!(feature = "link-pipeline") {
    1
} else {
    0
};

/// The longest block of the heap this thread takes while `f` runs, 0 where it takes none.
#[cfg(all(
    wz_links_lent,
    feature = "group-host",
    feature = "transport-stats",
    feature = "admin-space"
))]
pub(crate) fn longest_taken(f: impl FnOnce()) -> usize {
    LONGEST.with(|longest| longest.set(0));
    counted(f);
    LONGEST.with(Cell::get)
}

/// The bytes of the heap this thread holds once `f` has run that it did not hold before: what the
/// allocations `f` made on it and did not give back take, less what `f` gave back of blocks taken
/// before it.
#[cfg(any(
    feature = "host-pages",
    feature = "link-dispatch",
    feature = "tls-mbedtls",
    feature = "tls-rustls",
    all(feature = "push", feature = "listen")
))]
pub(crate) fn held_after(f: impl FnOnce()) -> i64 {
    HELD_BYTES.with(|held| held.set(0));
    COUNTING.with(|on| on.set(true));
    f();
    COUNTING.with(|on| on.set(false));
    HELD_BYTES.with(Cell::get)
}

/// What `f` returns, the blocks of `lens` bytes this thread makes and gives back while it runs
/// counted as it goes ([`watched`]).
#[cfg(wz_link_pipeline)]
pub(crate) fn watching<T>(lens: RangeInclusive<usize>, f: impl FnOnce() -> T) -> T {
    WATCHED_LENS.with(|watched| watched.set((*lens.start(), *lens.end())));
    WATCHED.with(|watched| watched.set(Blocks::NONE));
    COUNTING.with(|on| on.set(true));
    let out = f();
    COUNTING.with(|on| on.set(false));
    WATCHED_LENS.with(|watched| watched.set(NO_LENS));
    out
}

/// The blocks a [`watching`] around the caller counted so far.
#[cfg(wz_link_pipeline)]
pub(crate) fn watched() -> Blocks {
    WATCHED.with(Cell::get)
}

/// Have the heap refuse an allocation of `layout` this thread makes, once, as a heap with no room
/// for it would, the `first` of that layout let through before it: how a test reaches a refusal
/// the session answers by name. An infallible allocation refused so aborts the test, so `first`
/// counts what the test's subject allocates of the layout before the fallible one it means.
#[cfg(feature = "link-dispatch")]
pub(crate) fn refuse_after(layout: Layout, first: usize) {
    REFUSED.with(|refused| refused.set(Some((layout, first))));
}

/// Whether a refusal [`refuse_after`] named is still owed on this thread, none owed from now.
#[cfg(feature = "link-dispatch")]
pub(crate) fn refusal_owed() -> bool {
    REFUSED.with(|refused| refused.take().is_some())
}

/// The bytes of the heap this thread holds once `f` has run ([`held_after`]), the allocation it
/// makes after `given` others refused and every other given, and whether `f` asked for that many:
/// a caller that counts `given` up from 0 until it was not reached has met each allocation of
/// `f` refused alone. One an infallible door asks for ends the test's program.
#[cfg(any(
    feature = "tls-mbedtls",
    feature = "tls-rustls",
    all(feature = "link-dispatch", any(feature = "open-plan", wz_owners))
))]
pub(crate) fn refused_at(given: usize, f: impl FnOnce()) -> (i64, bool) {
    ASKED_BY.with(RefCell::take);
    let _tells = TellsTheRefused(given);
    GIVEN.with(|left| left.set(Some(given)));
    let held = held_after(f);
    (held, GIVEN.with(Cell::take).is_none())
}

/// Tells, where the test fails inside a [`refused_at`], which allocation was refused and the stack
/// that asked for it.
#[cfg(any(
    feature = "tls-mbedtls",
    feature = "tls-rustls",
    all(feature = "link-dispatch", any(feature = "open-plan", wz_owners))
))]
struct TellsTheRefused(usize);

#[cfg(any(
    feature = "tls-mbedtls",
    feature = "tls-rustls",
    all(feature = "link-dispatch", any(feature = "open-plan", wz_owners))
))]
impl Drop for TellsTheRefused {
    fn drop(&mut self) {
        if std::thread::panicking() {
            COUNTING.with(|on| on.set(false));
            match ASKED_BY.with(RefCell::take) {
                Some(asked) => eprintln!(
                    "the allocation after {} was refused, asked by\n{asked}",
                    self.0
                ),
                None => eprintln!("the allocation after {} was not reached", self.0),
            }
        }
    }
}

/// What `f` returns, none of what it allocates refused by a [`refused_at`] around it: what a test
/// states an open with is the test's, while the bytes it takes and gives back stay counted.
pub(crate) fn unrefused<T>(f: impl FnOnce() -> T) -> T {
    let given = GIVEN.with(Cell::take);
    let out = f();
    GIVEN.with(|left| left.set(given));
    out
}

/// The memory a link of the simulated world asks the heap for as it is made, as a host's group does
/// for the datagrams it reads: an allocation a [`refused_at`] around it counts and may refuse, which
/// takes nothing of the heap.
pub(super) fn link_memory() -> Result<(), LinkOpenError> {
    match Counting::refuses_this() {
        true => Err(LinkOpenError::NoMemory),
        false => Ok(()),
    }
}

/// What `f` returns, with what it allocates on this thread left out of the count of a
/// [`counted`] around it: the work of the simulated world (`tests::sim`), which stands in for a
/// network and a peer, is not the work of the session a test counts.
pub(crate) fn uncounted<T>(f: impl FnOnce() -> T) -> T {
    let was = COUNTING.with(|on| on.replace(false));
    let out = f();
    COUNTING.with(|on| on.set(was));
    out
}

/// The host's links, whose every dial is refused at once, and counted: the links of an open whose
/// dials all fail, which reserves and gives back what the host's links take of its arena.
struct Refusals {
    inner: HostLinks,
    dials: Arc<AtomicUsize>,
    /// The times the session asked the links for their waits.
    waits_taken: Arc<AtomicUsize>,
    /// What the session asked its waits to keep.
    keeps: Arc<Keeps>,
}

/// What a session asked its links' waits to keep ([`LinkWaits::hold_links`]), and whether they
/// refuse it.
#[derive(Default)]
struct Keeps {
    /// The asks.
    asks: AtomicUsize,
    /// The handles the last ask named.
    handles: AtomicUsize,
    /// The dials made before the last ask.
    dialled_before: AtomicUsize,
    /// Whether the waits refuse the ask, as a heap with no room for it would.
    refuse: AtomicBool,
    /// The code the host refuses the session's wake with; naught where it makes one.
    #[cfg(all(unix, feature = "threads"))]
    no_wake: AtomicU32,
    /// As `no_wake`, of the bell of its sends.
    #[cfg(all(unix, feature = "threads"))]
    no_bell: AtomicU32,
}

/// The refusal of a wake by a host whose code for it is `code`, none where that is naught.
#[cfg(all(unix, feature = "threads"))]
fn refused_by(code: &AtomicU32) -> Result<(), wz_runtime_coop::session_drive::WakeRefused> {
    match code.load(Ordering::SeqCst) {
        0 => Ok(()),
        code => Err(wz_runtime_coop::session_drive::WakeRefused::NoWait { code }),
    }
}

/// The host's waits, which note what the session asks them to keep ([`Keeps`]).
#[derive(Clone)]
struct KeptWaits {
    inner: <HostLinks as SessionLinks<LinkCount>>::Waits,
    keeps: Arc<Keeps>,
    dials: Arc<AtomicUsize>,
}

impl LinkWaits for KeptWaits {
    type Wake = <<HostLinks as SessionLinks<LinkCount>>::Waits as LinkWaits>::Wake;

    fn wait(&self, on: &[LinkWait], timeout_us: u64) {
        self.inner.wait(on, timeout_us);
    }

    fn wait_ready(&self, on: &mut [LinkWait], timeout_us: u64) -> usize {
        self.inner.wait_ready(on, timeout_us)
    }

    fn attach(&self, on: WaitOn) {
        self.inner.attach(on);
    }

    fn hold_links(&self, links: usize) -> Result<(), LinksRefused> {
        self.keeps.asks.fetch_add(1, Ordering::SeqCst);
        self.keeps.handles.store(links, Ordering::SeqCst);
        self.keeps
            .dialled_before
            .store(self.dials.load(Ordering::SeqCst), Ordering::SeqCst);
        if self.keeps.refuse.load(Ordering::SeqCst) {
            return Err(LinksRefused::NoMemory { bytes: links });
        }
        self.inner.hold_links(links)
    }

    fn wait_room(&self, on: WaitOn, timeout_us: u64) -> bool {
        self.inner.wait_room(on, timeout_us)
    }

    fn wake(&self) -> Result<Option<Self::Wake>, wz_runtime_coop::session_drive::WakeRefused> {
        #[cfg(all(unix, feature = "threads"))]
        refused_by(&self.keeps.no_wake)?;
        self.inner.wake()
    }

    fn bell(&self) -> Result<Option<Self::Wake>, wz_runtime_coop::session_drive::WakeRefused> {
        #[cfg(all(unix, feature = "threads"))]
        refused_by(&self.keeps.no_bell)?;
        self.inner.bell()
    }

    fn wake_beside(&self, waker: &core::task::Waker) -> bool {
        self.inner.wake_beside(waker)
    }

    fn beside_waited(&self) {
        self.inner.beside_waited();
    }

    fn any_ready(&self, on: &[LinkWait]) -> bool {
        self.inner.any_ready(on)
    }
}

impl crate::LinksEntropy for Refusals {
    type Source = <HostLinks as crate::LinksEntropy>::Source;
}

impl SessionLinks<LinkCount> for Refusals {
    type Body = <HostLinks as SessionLinks<LinkCount>>::Body;

    type Pump = <HostLinks as SessionLinks<LinkCount>>::Pump;

    type Dial = <HostLinks as SessionLinks<LinkCount>>::Dial;

    type Group = <HostLinks as SessionLinks<LinkCount>>::Group;

    type Listener = <HostLinks as SessionLinks<LinkCount>>::Listener;

    type Waits = KeptWaits;

    fn groups_apart(&self) -> wz_runtime_coop::group_transport::GroupsApart {
        self.inner.groups_apart()
    }

    fn waits(&self) -> Self::Waits {
        self.waits_taken.fetch_add(1, Ordering::SeqCst);
        KeptWaits {
            inner: self.inner.waits(),
            keeps: self.keeps.clone(),
            dials: self.dials.clone(),
        }
    }

    fn open_acceptor_in(
        &self,
        port: u16,
        place: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        self.inner.open_acceptor_in(port, place)
    }

    // The session's tables reach the links it dials through, as they reach the host's links.
    fn lend_buffers(&mut self, tables: <LinkCount as CountKind>::Buffers) {
        self.inner.lend_buffers(tables);
    }

    // So do the cells the session lays out for the links' drivers, which are of the tables it
    // lent and of nothing else: a link of the host's opened in none would be refused.
    const LINK_CELL_BYTES: usize = <HostLinks as SessionLinks<LinkCount>>::LINK_CELL_BYTES;

    const LINKS_TAKE_CELLS: bool = <HostLinks as SessionLinks<LinkCount>>::LINKS_TAKE_CELLS;

    fn link_cell_bytes(&self) -> usize {
        self.inner.link_cell_bytes()
    }

    fn lend_cells(&mut self, cells: <LinkCount as CountKind>::Cells) {
        self.inner.lend_cells(cells);
    }

    fn link_cells(&self) -> <LinkCount as CountKind>::Cells {
        self.inner.link_cells()
    }

    fn open_initiator_in(
        &self,
        _to: Locator,
        _: &mut dyn BodyPlace<Self::Body>,
    ) -> Result<(), LinkOpenError> {
        self.dials.fetch_add(1, Ordering::SeqCst);
        Err(LinkOpenError::Refused)
    }
}

/// A session of the world dialling its stand-in again at the smallest wait after a loss, over links
/// whose dials meet what `dials` plans, and the stand-in.
fn redialling(sim: &Sim, dials: &Dials) -> (StandIn, EngineHold<DialEngine>) {
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open_dialling(
        sim.config().with(|config| CoopConfig {
            redial_ms: Some(core::num::NonZeroU64::MIN),
            ..config
        }),
        dials,
    );
    (router, engine)
}

/// The stand-in `router` goes away and every dial from now on is refused at once: what a session
/// whose link is lost and whose endpoint answers no more meets.
fn lose(router: StandIn, dials: &Dials) {
    // Held for no time: refused as the dial is made, as a host refuses a port nothing listens on.
    dials.plan(DialPlan::HeldThenRefused(0));
    router.send(Command::Close);
    drop(router);
}

/// A session whose link was lost, and whose every dial of its endpoint is refused, dials it again
/// read after read and allocates nothing doing so. The CONTROL is the dials counted while the
/// allocations are: the reads dialled again.
#[test]
fn a_session_that_dials_its_lost_link_again_allocates_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let dials = Dials::new();
        let (router, engine) = redialling(&sim, &dials);
        // Each round after a loss waits the smallest redial wait, which the reads' waits spend.
        sim.spend_idle_waits();
        lose(router, &dials);
        // The loss is told and the first rounds are dialled before anything is counted: what the
        // loss itself lets go of and tells is not a dial.
        sim.reads_until(&engine, "the lost link to be dialled again", || {
            dials.count() >= 3
        });
        let before = dials.count();
        let allocations = counted(|| {
            for _ in 0..20 {
                let _ = SessionDrive::read(&*engine, false);
            }
        });
        assert!(
            dials.count() > before,
            "CONTROL: the reads dialled the endpoint again"
        );
        assert_eq!(
            allocations, 0,
            "a dial again of a lost link takes no memory of the heap"
        );
        // Each refusal ends a walk over the endpoints, and the life of a link that was up waits
        // `redial_ms` to walk them again; a life that ended the session would dial no more.
        assert!(
            matches!(
                engine.dial_phase(),
                Some(LinkPhase::Backoff { .. } | LinkPhase::Dialing { .. })
            ),
            "the face's life walks its endpoints again: {:?}",
            engine.dial_phase()
        );
    });
}

/// What watches the faces of a session whose loss is counted ([`a_loss_counted`]).
#[cfg(feature = "connectivity")]
#[derive(Clone, Copy)]
enum Watching {
    Nothing,
    Rows,
    Snapshots,
    /// The rows, by a watcher that takes a block of the heap when it is told the loss.
    RowsAllocating,
}

/// The allocations of the reads that take a session's face as lost and tell it, with `watching`
/// watching the faces, and how many departures the watcher was told, in a world of `seed`. Every
/// dial after the loss is refused at once, so what is counted is the loss and its telling. The
/// reads run until the face's life walks its endpoints again, which it does only once the loss
/// is told: a client's lost link first writes its Close and stands closing until its timeout,
/// which the reads' waits spend.
#[cfg(feature = "connectivity")]
fn a_loss_counted(seed: u64, watching: Watching) -> (u64, usize) {
    use wz_session_core::face::{
        FaceEventKind, FaceEventSink, FaceRowSink, FaceSnapshot, NumberedRow,
    };

    let sim = Sim::new(seed);
    let dials = Dials::new();
    let (router, engine) = redialling(&sim, &dials);
    let downs = Arc::new(AtomicUsize::new(0));
    let into = downs.clone();
    let watched = match watching {
        Watching::Nothing => Ok(0),
        Watching::Rows => wz_capi_port::SessionApi::watch_face_rows(
            &*engine,
            FaceRowSink::of_arc(Arc::new(move |kind: FaceEventKind, _row: &NumberedRow| {
                if kind == FaceEventKind::Down {
                    into.fetch_add(1, Ordering::SeqCst);
                }
            })),
        ),
        Watching::RowsAllocating => wz_capi_port::SessionApi::watch_face_rows(
            &*engine,
            FaceRowSink::of_arc(Arc::new(move |kind: FaceEventKind, _row: &NumberedRow| {
                if kind == FaceEventKind::Down {
                    drop(std::hint::black_box(Box::new([0u8; 16])));
                    into.fetch_add(1, Ordering::SeqCst);
                }
            })),
        ),
        Watching::Snapshots => wz_capi_port::SessionApi::watch_faces(
            &*engine,
            FaceEventSink::of_arc(Arc::new(
                move |kind: FaceEventKind, _face: &FaceSnapshot| {
                    if kind == FaceEventKind::Down {
                        into.fetch_add(1, Ordering::SeqCst);
                    }
                },
            )),
        ),
    };
    assert!(watched.is_ok(), "an open session watches its faces");
    assert!(
        wz_capi_port::SessionApi::face_link_at(&*engine, 0).is_some(),
        "the session stands on a face"
    );

    sim.spend_idle_waits();
    lose(router, &dials);
    let allocations = counted(|| {
        sim.reads_until(&engine, "the face to be lost and told", || {
            matches!(
                engine.dial_phase(),
                Some(LinkPhase::Backoff { .. } | LinkPhase::Dialing { .. })
            )
        });
    });
    assert!(
        wz_capi_port::SessionApi::face_link_at(&*engine, 0).is_none(),
        "the lost face holds no link"
    );
    (allocations, downs.load(Ordering::SeqCst))
}

/// A face lost while its rows are watched is told with no memory of the heap: its rows are
/// written in place under the session's lock, queued in the rows the watch reserved, and handed to
/// each watcher one at a time with no list of them made. So is a face lost while its snapshots are
/// watched, whose every link and text a snapshot holds in place. The loss with nothing watching is
/// counted first, so a red names what allocates.
///
/// # Control
///
/// A watcher that takes a block of the heap when it is told the loss is counted.
#[cfg(feature = "connectivity")]
#[test]
fn a_face_lost_is_told_to_its_watchers_with_nothing_allocated() {
    each_seed(|seed| {
        assert_eq!(
            a_loss_counted(seed, Watching::Nothing),
            (0, 0),
            "the loss itself takes no memory of the heap"
        );
        assert_eq!(
            a_loss_counted(seed, Watching::Rows),
            (0, 1),
            "the loss is told once to the watcher of the rows, with nothing allocated"
        );
        assert_eq!(
            a_loss_counted(seed, Watching::Snapshots),
            (0, 1),
            "the loss is told once to the watcher of the snapshots, with nothing allocated"
        );
        assert_eq!(
            a_loss_counted(seed, Watching::RowsAllocating),
            (1, 1),
            "CONTROL: a watcher's own block of the heap is counted"
        );
    });
}

/// A session watched only after its open holds a face's change in the face's place and tells its
/// watcher with no memory of the heap: the watch takes a row of the plane's table of watchers, a
/// change is held in the place that holds it, and a hand-out tells it from there. Turned red by
/// a watch that allocates its entry, or by a change held or told through anything but its place.
#[cfg(feature = "connectivity")]
#[test]
fn a_change_of_a_session_watched_after_its_open_is_held_and_told_with_nothing_allocated() {
    use wz_session_core::face::{
        FaceEventKind, FaceLinkRow, FaceRowSink, LentEnd, LinkTexts, NumberedRow, RowEnds,
    };
    use wz_session_core::face_plane::{Seat, Untold, UntoldChange};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let plane = engine.face_plane();

        let told = Arc::new(AtomicUsize::new(0));
        let sink = {
            let told = told.clone();
            FaceRowSink::of_arc(Arc::new(move |_kind: FaceEventKind, _row: &NumberedRow| {
                told.fetch_add(1, Ordering::SeqCst);
            }))
        };
        let watching = counted(|| {
            assert!(
                wz_capi_port::SessionApi::watch_face_rows(&*engine, sink).is_ok(),
                "an open session watches its faces"
            );
        });
        assert_eq!(
            watching, 0,
            "the watch takes a row of the plane's table of watchers and nothing of the heap"
        );

        let row = FaceLinkRow {
            zid: [1; 16],
            whatami: 1,
            is_qos: false,
            is_multicast: false,
            is_shm: false,
            link: 0,
            links: 1,
            ends: RowEnds::Lent {
                kind: wz_session_core::link::LinkKind::Tcp,
                src: LentEnd::Ip(core::net::SocketAddr::from(([127, 0, 0, 1], 1))),
                dst: LentEnd::Ip(core::net::SocketAddr::from(([127, 0, 0, 1], 2))),
            },
            kind: None,
            mtu: 0,
            group: None,
            cause: wz_session_core::link::LinkCause::UNSTATED,
            closed_whole: false,
            said: wz_session_core::face::SaidAt::NONE,
        };
        let went = row;
        let mut place = Untold::new();
        let allocations = counted(|| {
            // The place stands as the dial face's cell, which holds nothing untold of its own.
            plane.came(&mut place, Seat::new(0));
            plane.went(&mut place, went, Seat::new(0));
            // Each change told by the count taken before it, as the plane's hand-out numbers it,
            // its seat taken out of the plane's queue first.
            let mut at = 0;
            while let Some(change) = plane.next_seat().and_then(|_| place.take_first()) {
                let (kind, row) = match change {
                    UntoldChange::Came(of) => (FaceEventKind::Up, of.unwrap_or(row)),
                    UntoldChange::Went(of) => (FaceEventKind::Down, of),
                };
                let told = NumberedRow::new(at, row, LinkTexts::none());
                plane.tell(kind, &told);
                at += 1;
            }
        });
        assert_eq!(
            allocations, 0,
            "a change held and told takes no memory of the heap"
        );
        assert_eq!(
            told.load(Ordering::SeqCst),
            2,
            "the arrival and the departure"
        );
    });
}

/// A session built without the connectivity plane tells no face, so a watch of the faces' rows is
/// refused with `Refusal::NotBuilt`, with nothing of the heap taken and the sink let go of with the refusal.
/// Turned red by an engine that answers through the provided watch, which takes a place of the
/// heap for the watcher before it is refused.
#[cfg(not(feature = "connectivity"))]
#[test]
fn a_watch_of_face_rows_without_the_plane_is_refused_with_nothing_allocated() {
    use wz_capi_port::Refusal;
    use wz_session_core::face::{FaceEventKind, FaceRowSink, NumberedRow};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let watcher = Arc::new(|_: FaceEventKind, _: &NumberedRow| {});
        let held = Arc::downgrade(&watcher);
        let sink = FaceRowSink::of_arc(watcher);
        let mut answer = None;
        let watching =
            counted(|| answer = Some(wz_capi_port::SessionApi::watch_face_rows(&*engine, sink)));
        assert_eq!(answer, Some(Err(Refusal::NotBuilt)));
        assert_eq!(watching, 0, "a refused watch takes nothing of the heap");
        assert!(held.upgrade().is_none(), "the refused sink is let go of");
    });
}

/// A source whose config counts its endpoints and whose texts are `'static`: what an ABI that
/// keeps its texts in a form of its own hands an open.
struct Written {
    config: CoopConfig,
    asks: crate::OpenAsks,
    dial: &'static [&'static str],
}

impl OpenSource for Written {
    fn open_with<R>(self, open: impl FnOnce(OpenInput<'_>) -> R) -> R {
        let limits = wz_session_core::limits::SessionLimits::defaults();
        // The rows' texts lie on the stack: what the open takes of the heap is counted.
        let mut rows = [RowText::of(""); 4];
        let rows = &mut rows[..self.dial.len()];
        for (row, text) in rows.iter_mut().zip(self.dial) {
            *row = RowText::of(text);
        }
        let mut config = core::mem::MaybeUninit::uninit();
        open(OpenInput::of(
            self.config,
            self.asks,
            &mut config,
            &limits,
            rows,
            &[],
        ))
    }
}

/// A source that makes its config and the texts of its endpoints as the open reads it, so they
/// are values of the heap the open's count sees.
struct Made<F>(F);

impl<F: FnOnce() -> crate::tests::Stated> OpenSource for Made<F> {
    fn open_with<R>(self, open: impl FnOnce(OpenInput<'_>) -> R) -> R {
        (self.0)().open_with(open)
    }
}

/// Endpoints of the loopback no session here reaches: every dial of them is refused.
const ONE: &[&str] = &["tcp/127.0.0.1:1"];
const THREE: &[&str] = &["tcp/127.0.0.1:1", "tcp/127.0.0.1:2", "tcp/127.0.0.1:3"];

/// Links whose every dial is refused at once.
fn refusing() -> Refusals {
    Refusals {
        inner: host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
        dials: Arc::new(AtomicUsize::new(0)),
        waits_taken: Arc::new(AtomicUsize::new(0)),
        keeps: Arc::new(Keeps::default()),
    }
}

/// An open from a config of one endpoint over `links`, whose dial is refused: what it was refused
/// with.
fn open_refusing(links: Refusals) -> Option<OpenError> {
    let config = client_config().dial([ONE[0]]);
    Session::<_, _>::open_made_in(
        links,
        host::Clock,
        host::Entropy,
        config,
        SessionPolicy::defaults(),
        OpenKeyIds::none(),
        crate::arena::OpenStorage {
            memory: AnyMemory::of(&AllocatorMemory),
            plan: crate::arena::PlanFrom::config(),
        },
    )
    .err()
}

/// An open whose one endpoint is refused at the open's own look ends the session there, as a
/// read's look that ends it does: the open answers the endpoint's refusal and its drive reads the
/// session closed. The CONTROL is the session open before its links are. Turned red by an open
/// whose look keeps its end apart from a read's: the refusal answered and the session left open.
#[test]
fn an_open_whose_look_refuses_its_one_endpoint_leaves_the_session_closed() {
    let engine = client_config()
        .dial([ONE[0]])
        .open_with(|input| {
            Session::<_, _>::assemble(
                refusing(),
                host::Clock,
                host::Entropy,
                input,
                SessionPolicy::defaults(),
                OpenKeyIds::none(),
                crate::arena::OpenStorage {
                    memory: AnyMemory::of(&AllocatorMemory),
                    plan: crate::arena::PlanFrom::config(),
                },
            )
        })
        .expect("the session is assembled");
    let drive = Session::into_drive(engine);
    assert!(
        !drive.is_closed(),
        "CONTROL: the session is open before its links are"
    );
    let refused = drive.open_links(crate::OpenUntil::DialBegun).err();
    assert!(
        matches!(refused, Some(OpenError::Unreachable(_))),
        "the open answers its endpoint's refusal: {refused:?}"
    );
    assert!(
        drive.is_closed(),
        "the open's look that ended the session closed it"
    );
}

/// An open asks its links' waits to keep what each handle its links may hold at once takes
/// (`crate::arena::PlanShape::handles`: its links, its ports and the two sockets of each of its groups),
/// once and before it dials, so a link placed after the open takes nothing of the heap for its wait
/// (on a Windows host, the slot its overlapped operation stands in). The CONTROL is the open
/// refused at its dial, after the ask. Turned red by an open that asks for another count, asks
/// twice or after it dials, or never asks.
#[test]
fn an_open_has_its_links_waits_keep_for_each_handle_before_it_dials() {
    let handles = client_config()
        .dial([ONE[0]])
        .shape()
        .handles()
        .expect("a session the build admits");
    let links = refusing();
    let (dials, keeps) = (links.dials.clone(), links.keeps.clone());
    let refused = open_refusing(links);
    assert!(
        matches!(refused, Some(OpenError::Unreachable(_))),
        "CONTROL: the open was refused at its dial: {refused:?}"
    );
    assert!(dials.load(Ordering::SeqCst) >= 1, "CONTROL: it dialled");
    assert_eq!(keeps.asks.load(Ordering::SeqCst), 1, "asked once");
    assert_eq!(
        keeps.handles.load(Ordering::SeqCst),
        handles,
        "for each handle its links may hold"
    );
    assert_eq!(
        keeps.dialled_before.load(Ordering::SeqCst),
        0,
        "before any dial"
    );
}

/// Waits that cannot keep what the session's handles take refuse its open as its arena's memory
/// would, by the bytes asked, with nothing dialled. Turned red by an open that dials past the
/// refusal, or reports it as another one.
#[test]
fn an_open_whose_links_waits_cannot_keep_for_its_handles_is_refused_before_it_dials() {
    let handles = client_config()
        .dial([ONE[0]])
        .shape()
        .handles()
        .expect("a session the build admits");
    let links = refusing();
    links.keeps.refuse.store(true, Ordering::SeqCst);
    let dials = links.dials.clone();
    assert_eq!(
        open_refusing(links),
        Some(OpenError::Arena(crate::arena::ArenaRefused::NoMemory {
            bytes: handles
        })),
        "refused as the memory refuses"
    );
    assert_eq!(dials.load(Ordering::SeqCst), 0, "nothing was dialled");
}

/// A host that gives no descriptor for the session's wake, or for the bell of its sends, refuses the
/// open by the system's code, with nothing dialled: a session without one would look for its links'
/// room, or for what its other threads ask, a look at a time for as long as it stands. The CONTROL is
/// the open of a host that makes both, refused at its dial. Turned red by an open that takes the
/// refusal for a stack that has no wake, and dials.
#[cfg(all(unix, feature = "threads"))]
#[test]
fn an_open_whose_host_makes_no_wake_is_refused_before_it_dials() {
    const NO_DESCRIPTOR: u32 = libc::EMFILE as u32;
    let opened = |no_wake: u32, no_bell: u32| {
        let links = refusing();
        links.keeps.no_wake.store(no_wake, Ordering::SeqCst);
        links.keeps.no_bell.store(no_bell, Ordering::SeqCst);
        let dials = links.dials.clone();
        let refused = open_refusing(links);
        (refused, dials.load(Ordering::SeqCst))
    };
    let (refused, dials) = opened(0, 0);
    assert!(
        matches!(refused, Some(OpenError::Unreachable(_))) && dials >= 1,
        "CONTROL: {refused:?}, {dials} dialled"
    );
    let told = Some(OpenError::NoWait {
        code: NO_DESCRIPTOR,
    });
    assert_eq!(opened(NO_DESCRIPTOR, 0), (told.clone(), 0), "no wake");
    #[cfg(wz_behind_waiters)]
    assert_eq!(opened(0, NO_DESCRIPTOR), (told, 0), "no bell");
}

/// The allocations of an open from `source` whose dials are all refused, and that it was refused
/// as unreachable. The row of the heap its claim may take is none of them (`GrownPlaces::take` of
/// `engine::reach`).
fn open_counted(source: impl OpenSource) -> u64 {
    let mut refused = None;
    let allocations = counted(|| {
        refused = Session::<_, _>::open_made_in(
            refusing(),
            host::Clock,
            host::Entropy,
            source,
            SessionPolicy::defaults(),
            OpenKeyIds::none(),
            crate::arena::OpenStorage {
                memory: AnyMemory::of(&AllocatorMemory),
                plan: crate::arena::PlanFrom::config(),
            },
        )
        .err();
    });
    assert!(
        matches!(refused, Some(OpenError::Unreachable(_))),
        "every dial is refused: {refused:?}"
    );
    allocations
}

/// An open whose source writes its endpoints' texts into the session's rows itself allocates as
/// much for three endpoints as for one: no text of an endpoint is a value of the heap at the open.
/// The CONTROL is a source that makes the texts as the open reads it, each a text of the heap:
/// there three endpoints allocate more than one, so the count sees an endpoint's text where it is
/// one.
/// Turned red by a text of an endpoint made a value of the heap at the open, or by the row of the
/// heap the process's table takes counted as the open's own (`GrownPlaces::take`): on the heap
/// policy, run alone, the test's first open takes the process's first row and counts one more than
/// the open after it.
#[test]
fn an_open_whose_source_writes_the_texts_allocates_nothing_for_each_endpoint() {
    let written = |dial: &'static [&'static str]| {
        let (config, asks) = client_config().into_parts();
        Written { config, asks, dial }
    };
    let (one, three) = (written(ONE), written(THREE));
    assert_eq!(
        open_counted(one),
        open_counted(three),
        "the source's texts take no memory of the heap at the open"
    );
    let made =
        |dial: &'static [&'static str]| Made(move || client_config().dial(dial.iter().copied()));
    assert!(
        open_counted(made(ONE)) < open_counted(made(THREE)),
        "CONTROL: a config that holds the texts allocates one for each endpoint"
    );
}

/// On a host whose table's rows come from its pages, an open refused at its dials gives back every
/// byte of the heap it took, the config it is made from made and dropped under the count: the row
/// its claim took, which the process's table keeps for the next open, is no block of the heap,
/// whether the claim found one vacant or grew the table. The CONTROL is a boxed value kept past
/// the count, whose bytes the count sees. Turned red by an open that leaves a block of the heap
/// held past its end: a row of the table taken of the allocator (`GrownPlaces` of the heap built
/// beside `host-pages`), a value the open makes once for the process and keeps in a static, or a
/// block its refusal never gives back.
#[cfg(feature = "host-pages")]
#[test]
fn an_open_refused_at_its_dials_leaves_nothing_of_the_heap_held() {
    let mut unreachable = false;
    let held = held_after(|| {
        let config = client_config().dial(ONE.iter().map(|text| (*text).to_owned()));
        unreachable = matches!(
            Session::<_, _>::open_made_in(
                refusing(),
                host::Clock,
                host::Entropy,
                config,
                SessionPolicy::defaults(),
                OpenKeyIds::none(),
                crate::arena::OpenStorage {
                    memory: AnyMemory::of(&AllocatorMemory),
                    plan: crate::arena::PlanFrom::config(),
                },
            ),
            Err(OpenError::Unreachable(_))
        );
    });
    assert!(unreachable, "every dial is refused");
    assert_eq!(held, 0, "the open left bytes of the heap held");
    let mut kept = None;
    let control = held_after(|| kept = Some(Box::new(0_u64)));
    assert_eq!(
        control,
        Counting::bytes(core::mem::size_of::<u64>()),
        "CONTROL: the count sees a block kept"
    );
    drop(kept);
}

/// An open whose paths' tasks the heap has no room for is refused as the heap's, whichever path's
/// lane it was, with nothing dialled and every byte it took given back. The CONTROL is the open
/// the heap refuses nothing, which goes on to its dial. Turned red by an open that answers
/// another refusal for `PathTaskTable::of`'s, or that keeps what it took before it.
#[cfg(all(feature = "link-dispatch", wz_owners))]
#[test]
fn an_open_the_heap_refuses_a_paths_lane_takes_nothing_and_dials_nothing() {
    use std::num::NonZeroUsize;
    use wz_session_core::link_settings::{LinkSettings, LinkStatements, PathTasks};
    use wz_session_core::policy::ConcurrentReads;

    const LANE: usize = 4_099;
    let open = |refused_lane: Option<usize>| {
        let mut statements = LinkStatements::new();
        for (n, endpoint) in THREE.iter().enumerate() {
            let tasks = PathTasks {
                receive: true,
                dispatch_bytes: NonZeroUsize::new(LANE + n),
                ..PathTasks::NONE
            };
            statements
                .state_path(
                    &format!("p{n}"),
                    &[endpoint],
                    LinkSettings::default(),
                    tasks,
                )
                .expect("a path of one endpoint");
        }
        let mut policy = SessionPolicy::defaults();
        policy
            .select_concurrent_reads(ConcurrentReads::On)
            .expect("a build with link-dispatch admits concurrent-reads on");
        let config = client_config()
            .dial(THREE.iter().copied())
            .stating(statements);
        let links = refusing();
        let dials = links.dials.clone();
        if let Some(n) = refused_lane {
            refuse_after(Layout::array::<u8>(LANE + n).expect("a lane's area"), 0);
        }
        let refused = Session::<_, _>::open_made_in(
            links,
            host::Clock,
            host::Entropy,
            config,
            policy,
            OpenKeyIds::none(),
            crate::arena::OpenStorage {
                memory: AnyMemory::of(&AllocatorMemory),
                plan: crate::arena::PlanFrom::config(),
            },
        )
        .err();
        (refused, dials.load(Ordering::SeqCst))
    };
    let (refused, dials) = open(None);
    assert!(
        matches!(refused, Some(OpenError::Unreachable(_))) && dials >= 1,
        "CONTROL: the open went on to its dial: {refused:?}"
    );
    for n in 0..THREE.len() {
        let mut answer = (None, 0);
        let held = held_after(|| answer = open(Some(n)));
        assert!(!refusal_owed(), "lane {n}: the heap was never asked");
        assert_eq!(answer, (Some(OpenError::HeapRefused), 0), "lane {n}");
        assert_eq!(held, 0, "lane {n}: the open left bytes of the heap held");
    }
}

/// An open asks its links for their waits once, and its wake and its rooms share that one value:
/// a stack whose waits are made anew at each ask (a completion port of the session's own) would
/// otherwise wake a value the reader never waits on. The open's dial is refused, after the session
/// is built. Turned red by an open that asks the links again for its wake or for its rooms.
#[cfg(all(feature = "threads", feature = "query"))]
#[test]
fn an_open_takes_its_links_waits_once_for_its_wake_and_its_rooms() {
    let links = refusing();
    let (dials, waits_taken) = (links.dials.clone(), links.waits_taken.clone());
    let refused = Session::<_, _>::open_stated(
        links,
        host::Clock,
        host::Entropy,
        client_config().dial([ONE[0]]),
    )
    .err();
    assert!(
        matches!(refused, Some(OpenError::Unreachable(_))),
        "CONTROL: the open was refused at its dial: {refused:?}"
    );
    assert!(
        dials.load(Ordering::SeqCst) >= 1,
        "CONTROL: the open built the session and dialled"
    );
    assert_eq!(
        waits_taken.load(Ordering::SeqCst),
        1,
        "the links' waits are taken once"
    );
}

/// Links without a resolver refuse a host name before any dial, by the locator's reason, so the
/// open reports what the build lacks and not a link the other end refused; the links are never
/// asked. Turned red by a name over links without a resolver dialled, or refused as a link.
#[test]
fn links_without_a_resolver_refuse_a_host_name_before_any_dial() {
    use crate::{EndpointAt, EndpointRefusal, Refusal};
    use wz_session_core::transport_refusal::DialRefused;

    // Asked through a function, as the transport asks it of the links it is generic over.
    fn resolves<L: SessionLinks<LinkCount>>() -> bool {
        L::RESOLVES
    }

    let dials = Arc::new(AtomicUsize::new(0));
    let links = Refusals {
        inner: host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
        dials: dials.clone(),
        waits_taken: Arc::new(AtomicUsize::new(0)),
        keeps: Arc::new(Keeps::default()),
    };
    assert!(!resolves::<Refusals>(), "these links have no resolver");
    let endpoint = "tcp/router.example:7447";
    let refused = Session::<_, _>::open_stated(
        links,
        host::Clock,
        host::Entropy,
        client_config().dial([endpoint]),
    )
    .err();
    assert_eq!(
        refused,
        Some(OpenError::Unreachable(EndpointRefusal::new(
            EndpointAt::Dial(0),
            Refusal::Locator(DialRefused::NoResolver)
        )))
    );
    assert_eq!(dials.load(Ordering::SeqCst), 0, "no dial was asked");
}

/// An origin whose statement leaves the width to the session is judged against the session's
/// ring at the open: one past it is refused by the session core's reason before anything is
/// dialled, and the ring's last number goes on to the dial. Turned red by an open that drops a
/// statement it cannot honour, or judges it only once a link is dialled.
#[cfg(feature = "link-settings")]
#[test]
fn an_origin_past_the_sessions_ring_is_refused_before_anything_is_dialled() {
    use wz_session_core::link_settings::{
        ring_of, LinkSettings, LinkSettingsRefused, LinkStatements,
    };

    let config = || client_config().dial(ONE.iter().copied());
    let ring = ring_of(config().sn_resolution);
    let open = |origin: u64| {
        let mut link_settings = LinkStatements::new();
        link_settings
            .state(
                ONE[0],
                LinkSettings::default().with_initial_sn(Some(origin)),
            )
            .expect("an origin of no width of its own is judged at the open");
        let dials = Arc::new(AtomicUsize::new(0));
        let refused = Session::<_, _>::open_made_in(
            Refusals {
                inner: host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
                dials: dials.clone(),
                waits_taken: Arc::new(AtomicUsize::new(0)),
                keeps: Arc::new(Keeps::default()),
            },
            host::Clock,
            host::Entropy,
            config().stating(link_settings),
            SessionPolicy::defaults(),
            OpenKeyIds::none(),
            crate::arena::OpenStorage {
                memory: AnyMemory::of(&AllocatorMemory),
                plan: crate::arena::PlanFrom::config(),
            },
        )
        .err();
        (refused, dials.load(Ordering::SeqCst))
    };
    assert_eq!(
        open(ring + 1),
        (
            Some(OpenError::LinkSettings(
                LinkSettingsRefused::OriginPastRing {
                    origin: ring + 1,
                    ring
                }
            )),
            0
        ),
        "refused before any dial"
    );
    let (refused, dials) = open(ring);
    assert!(
        matches!(refused, Some(OpenError::Unreachable(_))),
        "CONTROL: the ring's last number goes on to the dial: {refused:?}"
    );
    assert!(dials > 0, "CONTROL: the endpoint was dialled");
}

/// An endpoint that states two keepalives in a lease is refused at the open of a session paced by
/// `tick`, whose link they would leave silent for the whole lease, before anything is dialled. The
/// CONTROL is three, which go on to the dial. Turned red by an open that judges a statement under
/// another pace than the session's (`outer_layer_of`), or leaves its count unjudged.
#[cfg(feature = "link-settings")]
#[test]
fn an_endpoints_keepalives_a_tick_spends_the_lease_with_are_refused_before_a_dial() {
    use wz_session_core::link_settings::{LinkSettings, LinkSettingsRefused, LinkStatements};
    use wz_session_core::policy::KeepAlivePace;

    let open = |per_lease: u32| {
        let mut link_settings = LinkStatements::new();
        link_settings
            .state(
                ONE[0],
                LinkSettings::default().with_keep_alive(Some(per_lease)),
            )
            .expect("a count is judged at the open");
        let mut policy = SessionPolicy::defaults();
        policy
            .select_keep_alive_pace(KeepAlivePace::Tick)
            .expect("every build holds the tick");
        let dials = Arc::new(AtomicUsize::new(0));
        let refused = Session::<_, _>::open_made_in(
            Refusals {
                inner: host_links(LOOPBACK, host::TcpDial::DEFAULT).waited_by_owner(),
                dials: dials.clone(),
                waits_taken: Arc::new(AtomicUsize::new(0)),
                keeps: Arc::new(Keeps::default()),
            },
            host::Clock,
            host::Entropy,
            client_config()
                .dial(ONE.iter().copied())
                .stating(link_settings),
            policy,
            OpenKeyIds::none(),
            crate::arena::OpenStorage {
                memory: AnyMemory::of(&AllocatorMemory),
                plan: crate::arena::PlanFrom::config(),
            },
        )
        .err();
        (refused, dials.load(Ordering::SeqCst))
    };
    assert_eq!(
        open(2),
        (
            Some(OpenError::LinkSettings(
                LinkSettingsRefused::LeaseSpentSilent { per_lease: 2 }
            )),
            0
        )
    );
    let (refused, dials) = open(3);
    assert!(
        matches!(refused, Some(OpenError::Unreachable(_))) && dials > 0,
        "CONTROL: three go on to the dial: {refused:?}, {dials} dials"
    );
}

/// Each allocation of an open refused alone, at every form of an open: the open is made whole
/// without it, or is refused as the heap's with every byte it took given back. The forms are a
/// stream and a datagram link dialled, a port of each listened on, a group joined, and a port
/// listened on beside one, each as the config's defaults leave it, with the links' tasks stated, and
/// in a session that requires none of its endpoints and tries them again behind its open; the
/// CONTROL is the open whose every allocation is given, the last of each form. Turned red by an open that takes a block of the heap
/// by a door that ends the program, that answers a refusal of the heap by another name, that goes on
/// without the endpoint the heap had no room for, or that keeps a block past its refusal.
// The C library's form alone promises it: its sessions fix their storage at the open, where a heap
// engine's hold a handshake's chains, cookie and key in values that grow, and end the program at a
// refusal as every growing value does.
#[cfg(all(
    feature = "c-library-form",
    feature = "link-dispatch",
    feature = "group",
    feature = "listen",
    feature = "udp-listen",
    feature = "push",
    wz_owners
))]
#[test]
fn an_open_is_whole_or_refused_as_the_heaps_at_each_allocation_refused_alone() {
    use super::sim::{Sim, SESSION_HOST, STAND_IN_AT};
    use super::ROUTER_ZID;
    use crate::{OpenPersistence, OpenRetry, Refusal};
    use std::num::NonZeroUsize;
    use wz_session_core::link_restriction::LinkSlot;
    use wz_session_core::link_settings::{LinkSettings, LinkStatements, PathTasks};
    use wz_session_core::policy::ConcurrentReads;

    const TASKS: PathTasks = PathTasks {
        receive: true,
        dispatch_bytes: NonZeroUsize::new(4_096),
        ..PathTasks::NONE
    };
    let stated = |endpoint: &str| {
        let mut statements = LinkStatements::new();
        statements
            .state_path("p", &[endpoint], LinkSettings::default(), TASKS)
            .expect("a path of one endpoint");
        statements
    };
    let select = |policy: &mut SessionPolicy, how: How| {
        if how.tasks {
            policy
                .select_concurrent_reads(ConcurrentReads::On)
                .expect("a build with link-dispatch admits concurrent-reads on");
        }
        #[cfg(feature = "listen-in-background")]
        if how.persists.is_some() {
            policy
                .select_listen_in_background(wz_session_core::policy::ListenInBackground::On)
                .expect("a build carrying listen-in-background admits it");
        }
    };
    let requires = |config: crate::tests::Stated, how: How| {
        config.with(|config| CoopConfig {
            whatami: match how.persists {
                Some(_) => wz_session_core::WhatAmI::Peer,
                None => config.whatami,
            },
            persistence: match how.persists {
                Some(connect) => OpenPersistence {
                    connect,
                    listen: OpenRetry::Endless,
                    connect_required: false,
                    listen_required: false,
                    ..config.persistence
                },
                None => config.persistence,
            },
            ..config
        })
    };
    // How the open is stated: with the links' tasks, and as one that requires none of its endpoints
    // and tries each again as `persists` says.
    #[derive(Clone, Copy, Debug)]
    struct How {
        tasks: bool,
        persists: Option<OpenRetry>,
    }
    type Form<'f> = (
        &'f str,
        &'f dyn Fn(&Sim, How, usize) -> (Result<bool, OpenError>, i64, bool),
    );
    // The refusal the open answers, or of one it does not whether a try of an endpoint failed.
    fn answered<S: wz_capi_port::SessionApi>(
        opened: Result<EngineHold<S>, OpenError>,
        slots: &[Option<LinkSlot>],
    ) -> Result<bool, OpenError> {
        let session = opened?;
        #[cfg(feature = "call-cause")]
        let failed = slots.iter().any(|slot| {
            let facts = session.endpoint_facts(slot.expect("a slot"));
            let facts = facts.expect("the session is open");
            facts.expect("an endpoint of the config's").failed > 0
        });
        #[cfg(not(feature = "call-cause"))]
        let failed = {
            let _ = (&session, slots);
            false
        };
        Ok(failed)
    }
    let unicast = |sim: &Sim, dials: bool, endpoint: &str, how: How, given: usize| {
        let mut answer = Ok(false);
        let (held, reached) = refused_at(given, || {
            let (config, policy) = unrefused(|| {
                let config = match dials {
                    true => client_config().dial([endpoint.to_owned()]),
                    false => client_config()
                        .with(|config| CoopConfig {
                            whatami: wz_session_core::WhatAmI::Peer,
                            ..config
                        })
                        .listen(vec![endpoint.to_owned()]),
                };
                let config = match how.tasks {
                    true => config.stating(stated(endpoint)),
                    false => config,
                };
                let config = requires(config, how);
                let mut policy = crate::engine::resolve_policy(&config);
                select(&mut policy, how);
                (config, policy)
            });
            let slot = match dials {
                true => LinkSlot::dial(0),
                false => LinkSlot::listener(0),
            };
            answer = answered(
                sim.open_ip_keyed(SESSION_HOST, config, policy, OpenKeyIds::none()),
                &[slot],
            );
        });
        (answer, held, reached)
    };
    let dial = |sim: &Sim, how: How, given: usize| {
        let _router = uncounted(|| sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::None));
        unicast(sim, true, &format!("tcp/{STAND_IN_AT}"), how, given)
    };
    let dial_datagram = |sim: &Sim, how: How, given: usize| {
        let _router = sim.stand_in(CatchAll::None);
        unicast(sim, true, &format!("udp/{STAND_IN_AT}"), how, given)
    };
    let listen = |sim: &Sim, how: How, given: usize| {
        unicast(sim, false, &format!("tcp/{SESSION_HOST}:7447"), how, given)
    };
    let listen_datagram = |sim: &Sim, how: How, given: usize| {
        unicast(sim, false, &format!("udp/{SESSION_HOST}:7447"), how, given)
    };
    let join_beside = |sim: &Sim, port: Option<&str>, how: How, given: usize| {
        let mut answer = Ok(false);
        let slots = [LinkSlot::group(0), LinkSlot::listener(0)];
        let tune = |config: &mut crate::tests::Stated| {
            let mut joins = core::mem::replace(config, client_config());
            if how.tasks {
                joins = joins.stating(stated(super::world_group::GROUP));
            }
            if let Some(port) = port {
                joins = joins.listen(vec![port.to_owned()]);
            }
            *config = requires(joins, how);
        };
        let select = |policy: &mut SessionPolicy| select(policy, how);
        let (held, reached) = refused_at(given, || {
            answer = answered(
                super::world_group::try_open_member(sim, SESSION_HOST, 1, tune, select),
                &slots[..if port.is_some() { 2 } else { 1 }],
            );
        });
        (answer, held, reached)
    };
    let join = |sim: &Sim, how: How, given: usize| join_beside(sim, None, how, given);
    #[cfg(feature = "multicast-beside-unicast")]
    let port_and_group = |sim: &Sim, how: How, given: usize| {
        join_beside(sim, Some(&format!("tcp/{SESSION_HOST}:7447")), how, given)
    };
    let forms: &[Form<'_>] = &[
        ("a group joined", &join),
        #[cfg(feature = "multicast-beside-unicast")]
        ("a port beside a group", &port_and_group),
        ("a stream dialled", &dial),
        ("a datagram link dialled", &dial_datagram),
        ("a stream port listened on", &listen),
        ("a datagram port listened on", &listen_datagram),
    ];
    let persists = [
        None,
        Some(OpenRetry::Endless),
        #[cfg(feature = "link-times")]
        Some(OpenRetry::Behind),
    ];
    let hows: Vec<How> = [false, true]
        .into_iter()
        .flat_map(|tasks| {
            persists
                .iter()
                .map(move |&persists| How { tasks, persists })
        })
        .collect();
    for (name, open) in forms {
        for how in &hows {
            let whole = (0..).find(|&given| {
                let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
                let (answer, held, reached) = open(&sim, *how, given);
                let at = format!("{name}, {how:?}, allocation {given}");
                if !reached {
                    assert_eq!(answer, Ok(false), "CONTROL: {at}: every allocation given");
                } else if let Err(refused) = answer {
                    let of_an_endpoint = matches!(
                        &refused,
                        OpenError::Group(at) | OpenError::Listen(at) | OpenError::Unreachable(at)
                            if at.why == Refusal::Link(LinkOpenError::NoMemory)
                    );
                    assert!(
                        of_an_endpoint
                            || matches!(
                                refused,
                                OpenError::HeapRefused
                                    | OpenError::Arena(crate::arena::ArenaRefused::NoMemory { .. })
                            ),
                        "{at}: {refused:?}"
                    );
                    assert_eq!(held, 0, "{at}: the open left bytes of the heap held");
                } else {
                    assert_eq!(answer, Ok(false), "{at}: the session goes on without it");
                }
                !reached
            });
            assert!(
                whole.is_some_and(|given| given > 0),
                "{name}: nothing asked"
            );
        }
    }
}
