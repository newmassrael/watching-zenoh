// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cells a session's links live in: one for each link its open admits, reserved with the
//! session's arena, each holding one link's driver for as long as a handle to it lives
//! ([`CellRc`]) and given back when the last handle goes. A handle is what the session's actions
//! send through and what its drive loop pumps, the one value behind both, as an `Rc` is, with no
//! allocation: a link the session takes after its open takes a cell and no memory of the heap
//! (`docs/c-abi-architecture.md`, P3).
//!
//! A cell is a claim of a [`LentByteCells`] table, its value laid out after a head that counts the
//! handles and knows where the cell's memory goes back. A program whose links were lent no table
//! (a host's links outside a session's arena) holds the same handle over a cell of its own on the
//! heap, so a link is one type whichever memory it lives in. Where a cell is made is the handle's
//! kind's to say ([`CountKind::Cells`], a [`CellSource`]): a kind whose sessions lend their links
//! no table makes each cell on the heap and names no table at all ([`OnHeap`]).
//!
//! Making a cell, letting go of a handle and giving the cell back are one body each for each form
//! of a table's flag a build uses ([`CountKind::Flag`]), and generic over nothing else: what is
//! left for each kind of value is writing it into its cell with what drops it, and the last handle
//! drops it through that, whatever view of it the handle is (the value's own type, a trait object
//! of it or a part of it), so a kind of link adds no body of its own here.

#[cfg(target_has_atomic = "8")]
use crate::atomic::AtomicBool;
use core::alloc::Layout;
use core::cell::Cell;
use core::marker::PhantomData;
use core::mem::{size_of, MaybeUninit};
use core::ops::Deref;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicUsize, Ordering};

// The model checker's word in a build with it, whose reads a search of the handles' counts takes
// apart (`crate::atomic`).
#[cfg(feature = "model")]
use crate::atomic::AtomicUsize as CountWord;
#[cfg(not(feature = "model"))]
use portable_atomic::AtomicUsize as CountWord;

use wz_session_core::bounded::ARENA_ALIGN;
use wz_session_core::byte_cells::{CellFlag, LentByteCells, PlaceClaim};
use wz_session_core::link::BoxedLinkDriver;
use wz_session_core::placed::PlacedRef;
use wz_session_core::transport_refusal::LinkOpenError;

use crate::link_storage::{BufferSource, HeapBuffers, LentBuffers, LinkTables};
use crate::session_drive::SessionDatagramLink;

/// What a cell keeps before its value: how many handles name it and where the value lies, where its
/// memory came from, which is where it goes back once none does, and what drops the whole value
/// placed in it, which its last handle calls whatever view of the value it is
/// ([`CellRc::unsize`], [`CellRc::part_in_of`]). `F` is the form of the flag of the table a cell
/// is claimed from, which its handles' kind names ([`CountKind::Flag`]).
struct CellHead<F: CellFlag = Cell<bool>> {
    /// The handles that name the value, counted in [`ONE_HANDLE`]s, above the place of the value
    /// ([`Slot::PLACE`]): one word, as the count alone was, so a cell is no larger for the place.
    /// A clone may name a value of no cell, so nothing bounds the count but the word: one held at
    /// its most keeps its value for good, and the clone past it is counted
    /// ([`held_past_count`]).
    word: CountWord,
    owner: Owner<F>,
    whole: DropWhole,
}

// A cell's value lies past its head by the head's size alone (`value_at`), whichever form the
// flag of its table takes.
#[cfg(target_has_atomic = "8")]
const _: () = assert!(size_of::<CellHead<AtomicBool>>() == size_of::<CellHead>());

/// How the handles of a cell are counted. A cell's word is written by one kind's handles alone, so
/// a kind is a type argument of the handle ([`CellRc`]) and never a choice made at run time, and
/// sized as that argument is, so a kind's own items may name a handle of their kind.
pub trait CountKind: Sized + 'static {
    /// The flag of a table's cell that a handle of this kind may be placed in: a handle's last let
    /// go gives the cell back by it, on whichever thread a handle of this kind may be let go of.
    type Flag: CellFlag;

    /// How the handles on a value that several links of this kind share (a port their peers
    /// read from, the session's entropy) are counted: such a value outlives any one link's
    /// holder, so its handles are counted for every thread a link's handles may be on.
    type Shared: CountKind<Flag = Self::Flag>;

    /// Where a cell for a handle of this kind is made, which what makes a link's parts holds (a
    /// stack, a session's transport): a table the session lent, or the heap while it lent none,
    /// for a kind whose sessions may lend their links tables; the heap alone for [`OnHeap`]'s.
    type Cells: CellSource<Self::Flag>;

    /// Where a link's buffers are taken from, which what opens a link holds as it holds
    /// [`Self::Cells`]: the tables a session lent, or the heap while it lent none, for a kind
    /// whose sessions may lend their links tables; the heap alone for [`OnHeap`]'s, whose links
    /// then hold buffers of their own and name no store of a table.
    type Buffers: BufferSource<Self::Flag>;

    /// Where the udp ports of a stack of this kind keep their peers and the datagrams sorted for
    /// them, which a session hands the stack once
    /// ([`SessionLinks::lend_ports`](crate::session_drive::SessionLinks::lend_ports)): the rows
    /// and the slots a session lent, for a kind whose sessions lend their links tables; rows and
    /// buffers of the heap, counted to what the session stated, for [`OnHeap`]'s. A port no
    /// session gave its memory is refused either way. Read off the links' kind and not off
    /// [`Self::Shared`], which counts a port's handles: [`OnHeap`] counts what its links share as
    /// the kind it wraps does, and keeps its ports' memory on the heap all the same.
    #[cfg(feature = "udp-listen")]
    type Ports: crate::udp_link::PortSource<Self::Flag>;

    /// Where the buffers of the groups a stack of this kind joins come from, each group's receive
    /// buffer and its link's ring, which a session hands the stack once
    /// ([`SessionLinks::lend_groups`](crate::session_drive::SessionLinks::lend_groups)): tables
    /// a session lent, for a kind whose sessions lend their links tables; the lengths of buffers
    /// of each group's own on the heap, by the session's group batch, for [`OnHeap`]'s. A lent
    /// table is flagged as the kind's cells are ([`Self::Flag`]), so a build claims every table
    /// it lends by one form.
    type Groups: crate::group_transport::GroupSource<Self::Flag>;

    /// Whether a link of this kind may be refused for want of memory
    /// ([`LinkOpenError::NoMemory`]): where its cell or its buffers may be taken of the heap.
    /// `false` for a kind whose links stand in the tables a session lent alone, which meets no
    /// such refusal, so what answers one is no part of its build.
    const MEMORY_REFUSES: bool = !matches!(
        <Self::Cells as CellSource<Self::Flag>>::ORIGIN,
        CellOrigin::Table
    ) || <Self::Buffers as BufferSource<Self::Flag>>::FROM_HEAP;

    /// The word as it stands.
    fn read(word: &CountWord) -> usize;

    /// Write `f`'s answer over the word it is handed, when it answers one, and answer the word
    /// `f` was handed.
    fn update(word: &CountWord, f: impl FnMut(usize) -> Option<usize>) -> usize;

    /// A value that handles of this kind share and reach one holder at a time: a `RefCell` where
    /// one task holds them, the profile's lock ([`crate::sync::Mutex`]) where threads do.
    type Local<T>;

    /// `value`, in a new [`Self::Local`].
    fn new_local<T>(value: T) -> Self::Local<T>;

    /// Run `f` on the value of `local`. A hold inside another hold of the same value is the
    /// caller's fault, as a `RefCell`'s second borrow is.
    fn with_local<T, U>(local: &Self::Local<T>, f: impl FnOnce(&mut T) -> U) -> U;

    /// [`Self::with_local`] unless a holder has the value now (this task, inside a hold, or
    /// another thread): `None` then, and `f` has not run.
    fn try_with_local<T, U>(local: &Self::Local<T>, f: impl FnOnce(&mut T) -> U) -> Option<U>;
}

/// Counted as an `Rc` is: the handles of a cell are held by one task at a time, so the word is
/// read and written with plain loads and stores, no read-modify-write. What a session of one
/// thread, or one confined to its engine's lock, holds its links by.
pub enum OneTask {}

impl CountKind for OneTask {
    type Flag = Cell<bool>;
    type Shared = OneTask;
    type Cells = Option<LentByteCells<Cell<bool>>>;
    type Buffers = Option<LinkTables<Cell<bool>>>;
    #[cfg(feature = "udp-listen")]
    type Ports = Option<crate::udp_link::LentPorts<Cell<bool>>>;
    type Groups = Option<(LentByteCells<Cell<bool>>, LentByteCells<Cell<bool>>)>;

    #[inline]
    fn read(word: &CountWord) -> usize {
        word.load(Ordering::Relaxed)
    }

    #[inline]
    fn update(word: &CountWord, mut f: impl FnMut(usize) -> Option<usize>) -> usize {
        let was = word.load(Ordering::Relaxed);
        if let Some(now) = f(was) {
            word.store(now, Ordering::Relaxed);
        }
        was
    }

    type Local<T> = core::cell::RefCell<T>;

    #[inline]
    fn new_local<T>(value: T) -> Self::Local<T> {
        core::cell::RefCell::new(value)
    }

    #[inline]
    fn with_local<T, U>(local: &Self::Local<T>, f: impl FnOnce(&mut T) -> U) -> U {
        f(&mut local.borrow_mut())
    }

    #[inline]
    fn try_with_local<T, U>(local: &Self::Local<T>, f: impl FnOnce(&mut T) -> U) -> Option<U> {
        local.try_borrow_mut().ok().map(|mut value| f(&mut value))
    }
}

/// Counted as an `Arc` is: handles of one cell may be cloned and let go of on several threads at
/// once, so each change of the word is one read-modify-write, and the last handle's let go is
/// ordered after every other handle's. Its cell is a block of the heap, which any thread may give
/// back, or a cell of a table of atomic flags, which the last handle gives back by an ordered store
/// that the table's claims read atomically.
#[cfg(target_has_atomic = "8")]
pub enum Atomic {}

#[cfg(target_has_atomic = "8")]
impl CountKind for Atomic {
    type Flag = AtomicBool;
    type Shared = Atomic;
    type Cells = Option<LentByteCells<AtomicBool>>;
    type Buffers = Option<LinkTables<AtomicBool>>;
    #[cfg(feature = "udp-listen")]
    type Ports = Option<crate::udp_link::LentPorts<AtomicBool>>;
    type Groups = Option<(LentByteCells<AtomicBool>, LentByteCells<AtomicBool>)>;

    #[inline]
    fn read(word: &CountWord) -> usize {
        word.load(Ordering::Acquire)
    }

    #[inline]
    fn update(word: &CountWord, f: impl FnMut(usize) -> Option<usize>) -> usize {
        // portable-atomic (1.15) has the core's `try_update` under its older name.
        #[cfg(not(feature = "model"))]
        let updated = word.fetch_update(Ordering::AcqRel, Ordering::Acquire, f);
        #[cfg(feature = "model")]
        let updated = word.try_update(Ordering::AcqRel, Ordering::Acquire, f);
        match updated {
            Ok(was) | Err(was) => was,
        }
    }

    type Local<T> = crate::sync::Mutex<T>;

    #[inline]
    fn new_local<T>(value: T) -> Self::Local<T> {
        #[cfg(any(unix, windows))]
        {
            wz_host_sync::in_place::Mutex::new(value)
        }
        #[cfg(not(any(unix, windows)))]
        {
            critical_section::Mutex::new(core::cell::RefCell::new(value))
        }
    }

    #[inline]
    fn with_local<T, U>(local: &Self::Local<T>, f: impl FnOnce(&mut T) -> U) -> U {
        #[cfg(any(unix, windows))]
        {
            local.with_called(f)
        }
        #[cfg(not(any(unix, windows)))]
        {
            crate::cs::with(|cs| f(&mut local.borrow(cs).borrow_mut()))
        }
    }

    #[inline]
    fn try_with_local<T, U>(local: &Self::Local<T>, f: impl FnOnce(&mut T) -> U) -> Option<U> {
        #[cfg(any(unix, windows))]
        {
            local.try_lock().map(|mut value| f(&mut value))
        }
        #[cfg(not(any(unix, windows)))]
        {
            crate::cs::with(|cs| {
                local
                    .borrow(cs)
                    .try_borrow_mut()
                    .ok()
                    .map(|mut value| f(&mut value))
            })
        }
    }
}

/// Counted as [`OneTask`] counts, for the handles of one face's link held together: every handle
/// on such a cell lies in the one value a face keeps its link's parts in, which moves between
/// threads whole and is reached by one thread at a time ([`FaceParts`]), so the word is
/// written by plain loads and stores as one task's is. The cell goes back to a table that the
/// faces held on other threads claim cells of at the same time, so its flag is an atomic, given
/// back by an ordered store, and what the links share is counted as an `Arc`'s is
/// ([`Atomic`]). Its handles are not `Send`: only the face's value, as a whole, crosses threads.
#[cfg(target_has_atomic = "8")]
pub enum OneFace {}

#[cfg(target_has_atomic = "8")]
impl CountKind for OneFace {
    type Flag = AtomicBool;
    type Shared = Atomic;
    type Cells = Option<LentByteCells<AtomicBool>>;
    type Buffers = Option<LinkTables<AtomicBool>>;
    #[cfg(feature = "udp-listen")]
    type Ports = Option<crate::udp_link::LentPorts<AtomicBool>>;
    type Groups = Option<(LentByteCells<AtomicBool>, LentByteCells<AtomicBool>)>;

    #[inline]
    fn read(word: &CountWord) -> usize {
        OneTask::read(word)
    }

    #[inline]
    fn update(word: &CountWord, f: impl FnMut(usize) -> Option<usize>) -> usize {
        OneTask::update(word, f)
    }

    type Local<T> = core::cell::RefCell<T>;

    #[inline]
    fn new_local<T>(value: T) -> Self::Local<T> {
        OneTask::new_local(value)
    }

    #[inline]
    fn with_local<T, U>(local: &Self::Local<T>, f: impl FnOnce(&mut T) -> U) -> U {
        OneTask::with_local(local, f)
    }

    #[inline]
    fn try_with_local<T, U>(local: &Self::Local<T>, f: impl FnOnce(&mut T) -> U) -> Option<U> {
        OneTask::try_with_local(local, f)
    }
}

/// How the actions of a link hold their two halves, the link's own state and the session's kernel
/// (`SessionRuntime::Shared`): a counted handle each, or a reference that counts nothing. A lock
/// kind names its form (`crate::sync::LockKind::Halves`).
pub trait HalvesForm: 'static {
    /// A handle on a half, as the actions hold it.
    type Held<U>: Clone + Deref<Target = U>;
}

/// Each half in a cell of its own counted by `N`: what a session whose halves are shared through
/// the heap holds (`ShareValues`), with no cell of the session to own them.
pub struct CountedHalves<N: CountKind>(PhantomData<fn() -> N>);

impl<N: CountKind> HalvesForm for CountedHalves<N> {
    type Held<U> = CellRc<U, N>;
}

/// The halves in the actions' own cell, beside them, reached by references that count nothing
/// (`PlacedRef`): the last handle on the actions drops the three.
pub enum PlacedHalves {}

impl HalvesForm for PlacedHalves {
    type Held<U> = PlacedRef<U>;
}

/// A form whose handle on a half can be made of the half as a value, in a cell of the heap.
pub trait HeapHalves: HalvesForm {
    /// `value` in a cell of its own on the heap; `None`, with `value` let go of, when the heap
    /// refuses the cell.
    fn on_heap<U>(value: U) -> Option<Self::Held<U>>;

    /// The two halves `write` writes, each in a cell of its own on the heap, where it stays: no
    /// half is a value of the frame that makes it. `None`, `write` not called, when the heap
    /// refuses either cell.
    ///
    /// # Safety
    /// `write` leaves a whole `A` at the first place it is handed and a whole `B` at the second.
    unsafe fn both_written<A, B>(
        write: impl FnOnce(*mut A, *mut B),
    ) -> Option<(Self::Held<A>, Self::Held<B>)>;
}

impl<N: CountKind> HeapHalves for CountedHalves<N> {
    fn on_heap<U>(value: U) -> Option<CellRc<U, N>> {
        CellRc::try_on_heap(value)
    }

    unsafe fn both_written<A, B>(
        write: impl FnOnce(*mut A, *mut B),
    ) -> Option<(CellRc<A, N>, CellRc<B, N>)> {
        // Both cells are had before either half is written: a refused one writes nothing, and the
        // other goes back unwritten.
        let first = CellRc::<A, N>::claim_of(&HeapCells)?;
        let second = CellRc::<B, N>::claim_of(&HeapCells)?;
        let mut other = None;
        let one = first.made(|a| {
            let at = a.as_mut_ptr();
            other = second.made(|b| {
                // The places of two cells only these claims reach, each written whole by `write`
                // (the caller's contract).
                write(at, b.as_mut_ptr());
                // SAFETY: `write` left a whole `B` here just now.
                unsafe { b.assume_init_mut() }
            });
            // SAFETY: `write` left a whole `A` here just now.
            unsafe { a.assume_init_mut() }
        })?;
        Some((one, other?))
    }
}

/// Counted as `N` counts, every cell made on the heap ([`HeapCells`]), every link's buffers its
/// own ([`HeapBuffers`]), its udp ports' rows and buffers the heap's (`udp_link::HeapPorts`) and
/// each group's receive buffer its own (`group_transport::HeapGroups`): the kind of a session that
/// takes its links' memory as each link opens and lends its links no table of cells, of buffers,
/// of a port's rows or of a group's buffers, so no maker of a link's part names a table or a claim
/// of one. What its links share is counted as `N`'s is.
pub struct OnHeap<N: CountKind>(PhantomData<fn() -> N>);

impl<N: CountKind> CountKind for OnHeap<N> {
    type Flag = N::Flag;
    type Shared = N::Shared;
    type Cells = HeapCells;
    type Buffers = HeapBuffers<N::Flag>;
    #[cfg(feature = "udp-listen")]
    type Ports = crate::udp_link::HeapPorts;
    type Groups = crate::group_transport::HeapGroups;

    #[inline]
    fn read(word: &CountWord) -> usize {
        N::read(word)
    }

    #[inline]
    fn update(word: &CountWord, f: impl FnMut(usize) -> Option<usize>) -> usize {
        N::update(word, f)
    }

    type Local<T> = N::Local<T>;

    #[inline]
    fn new_local<T>(value: T) -> Self::Local<T> {
        N::new_local(value)
    }

    #[inline]
    fn with_local<T, U>(local: &Self::Local<T>, f: impl FnOnce(&mut T) -> U) -> U {
        N::with_local(local, f)
    }

    #[inline]
    fn try_with_local<T, U>(local: &Self::Local<T>, f: impl FnOnce(&mut T) -> U) -> Option<U> {
        N::try_with_local(local, f)
    }
}

/// Counted as `N` counts, every cell claimed of the table its session lent ([`LentCells`]) and
/// every link's buffers of the tables it lent ([`LentBuffers`]), with no maker of the heap for
/// either: the kind of a session that lends its links every table at its open, before any link
/// opens, so a part made before a lend or past a table is refused and none is made on the heap. Its
/// udp ports and its groups take what `N`'s take, and what its links share is counted as `N`'s is.
pub struct OnLent<N: CountKind>(PhantomData<fn() -> N>);

impl<N: CountKind> CountKind for OnLent<N> {
    type Flag = N::Flag;
    type Shared = N::Shared;
    type Cells = LentCells<N::Flag>;
    type Buffers = LentBuffers<N::Flag>;
    #[cfg(feature = "udp-listen")]
    type Ports = N::Ports;
    type Groups = N::Groups;

    #[inline]
    fn read(word: &CountWord) -> usize {
        N::read(word)
    }

    #[inline]
    fn update(word: &CountWord, f: impl FnMut(usize) -> Option<usize>) -> usize {
        N::update(word, f)
    }

    type Local<T> = N::Local<T>;

    #[inline]
    fn new_local<T>(value: T) -> Self::Local<T> {
        N::new_local(value)
    }

    #[inline]
    fn with_local<T, U>(local: &Self::Local<T>, f: impl FnOnce(&mut T) -> U) -> U {
        N::with_local(local, f)
    }

    #[inline]
    fn try_with_local<T, U>(local: &Self::Local<T>, f: impl FnOnce(&mut T) -> U) -> Option<U> {
        N::try_with_local(local, f)
    }
}

/// Counted, celled and given its ports and groups as `M` is, every link's buffers its pipeline's
/// ([`PipelineBuffers`](crate::link_storage::PipelineBuffers)): the kind of a session whose links'
/// batches are blocks of the heap in the shape of upstream's transmission pipeline and its receive
/// pool, whatever `M` says of where its tables lie (`docs/design/link-buffer-supply.md` section 3).
/// The buffer source is an axis apart from the table policy, so it wraps the kind of either.
#[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
pub struct Piped<M: CountKind>(PhantomData<fn() -> M>);

#[cfg(all(feature = "link-pipeline", not(feature = "session-slot")))]
impl<M: CountKind> CountKind for Piped<M> {
    type Flag = M::Flag;
    type Shared = M::Shared;
    type Cells = M::Cells;
    type Buffers = crate::link_storage::PipelineBuffers<M::Flag>;
    #[cfg(feature = "udp-listen")]
    type Ports = M::Ports;
    type Groups = M::Groups;

    #[inline]
    fn read(word: &CountWord) -> usize {
        M::read(word)
    }

    #[inline]
    fn update(word: &CountWord, f: impl FnMut(usize) -> Option<usize>) -> usize {
        M::update(word, f)
    }

    type Local<T> = M::Local<T>;

    #[inline]
    fn new_local<T>(value: T) -> Self::Local<T> {
        M::new_local(value)
    }

    #[inline]
    fn with_local<T, U>(local: &Self::Local<T>, f: impl FnOnce(&mut T) -> U) -> U {
        M::with_local(local, f)
    }

    #[inline]
    fn try_with_local<T, U>(local: &Self::Local<T>, f: impl FnOnce(&mut T) -> U) -> Option<U> {
        M::try_with_local(local, f)
    }
}

/// Where the cells of a source come from ([`CellSource::ORIGIN`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellOrigin {
    /// Every cell a block of the heap: the source names no table.
    Heap,
    /// A cell of the table the session lent, or a block of the heap while it lent none.
    TableOrHeap,
    /// A cell of the table the session lent alone: none while it lent none, and the part that
    /// asked for one is refused as one past the table's cells is.
    Table,
}

/// Where the cells of a kind of handle are made ([`CountKind::Cells`]), as what makes a link's
/// parts holds it: a table a session lent, claimed a cell at a time, or the heap. A type, not only
/// a value, so a kind whose sessions never lend a table makes its cells through a source that
/// names none ([`HeapCells`]), and its makers hold no claim of a table.
pub trait CellSource<F: CellFlag>: Copy + Default {
    /// Where a cell comes from, which picks the maker a cell is made by when the build is
    /// compiled: the heap's alone, a table's alone, or a table's and the heap's while none is lent.
    const ORIGIN: CellOrigin;

    /// The table a cell is claimed of now: `None` for a cell of the heap.
    fn table(&self) -> Option<&LentByteCells<F>>;
}

/// A table a session lent, while it lent one: a cell is claimed of it, and a link past its cells is
/// refused, none made on the heap; each cell is a block of the heap while none is lent (a host's
/// links outside a session's arena). What a stack holds before its session lends it cells, and
/// after.
impl<F: CellFlag> CellSource<F> for Option<LentByteCells<F>> {
    const ORIGIN: CellOrigin = CellOrigin::TableOrHeap;

    #[inline(always)]
    fn table(&self) -> Option<&LentByteCells<F>> {
        self.as_ref()
    }
}

/// Every cell a block of the heap of its own, given back to the heap: the source of a kind whose
/// sessions take their links' memory as each link opens ([`OnHeap`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeapCells;

impl<F: CellFlag> CellSource<F> for HeapCells {
    const ORIGIN: CellOrigin = CellOrigin::Heap;

    #[inline(always)]
    fn table(&self) -> Option<&LentByteCells<F>> {
        None
    }
}

/// The table a session lent and nothing else: a cell is claimed of it, and a part made while none
/// is lent is refused as one past its cells is, so no cell is made on the heap. The source of a
/// kind whose sessions lend their links every table at their open, before any link opens
/// ([`OnLent`]).
pub struct LentCells<F: CellFlag>(Option<LentByteCells<F>>);

// Not derived: a derive would ask `F: Copy`, and an atomic flag is not; the source holds a handle
// on the flags, which is.
impl<F: CellFlag> Clone for LentCells<F> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<F: CellFlag> Copy for LentCells<F> {}

impl<F: CellFlag> Default for LentCells<F> {
    fn default() -> Self {
        Self(None)
    }
}

/// The table `lent` names, `None` for a session that laid out no such table.
impl<F: CellFlag> From<Option<LentByteCells<F>>> for LentCells<F> {
    fn from(lent: Option<LentByteCells<F>>) -> Self {
        Self(lent)
    }
}

impl<F: CellFlag> CellSource<F> for LentCells<F> {
    const ORIGIN: CellOrigin = CellOrigin::Table;

    #[inline(always)]
    fn table(&self) -> Option<&LentByteCells<F>> {
        self.0.as_ref()
    }
}

/// The bits of a head's word below its count: the base-2 logarithm of the alignment of the value
/// placed ([`Slot::PLACE`]), which says where after the head the value lies.
const PLACE_BITS: u32 = 4;

/// One handle, as a head's word counts it.
const ONE_HANDLE: usize = 1usize.wrapping_shl(PLACE_BITS);

/// The place bits of a head's word.
const PLACE_MASK: usize = ONE_HANDLE.wrapping_sub(1);

/// How often a cell was held by a clone past the most its count holds, in this process. Read and
/// written apart, not as one step: handles are not `Send`, and the count only says that it
/// happened.
static HELD_PAST_COUNT: AtomicUsize = AtomicUsize::new(0);

/// Where after the start of its cell a value lies whose alignment is `1 << place`: the head's
/// size, rounded up to that alignment, as `repr(C)` lays a slot out.
const fn value_at(place: usize) -> usize {
    let align_less_one = 1usize.wrapping_shl(place as u32).wrapping_sub(1);
    size_of::<CellHead>().wrapping_add(align_less_one) & !align_less_one
}

/// What drops the whole value of a cell, handed the place it lies at: the drop of the type placed
/// ([`Slot::WHOLE`]).
type DropWhole = unsafe fn(*mut u8);

/// Where a cell's memory came from, which is where it goes back.
enum Owner<F: CellFlag = Cell<bool>> {
    /// A cell of a session's table ([`LentByteCells::take`]), given back from the head's place,
    /// which is the cell's.
    Table(PlaceClaim<F>),
    /// A block of its own on the heap, of this layout.
    Heap(Layout),
    /// A place its maker holds for as long as any handle on it ([`CellRc::in_place`]): nothing
    /// is given back, the memory being the maker's.
    Place,
}

/// A cell as it is laid out: the head first, so a pointer to the head is one to the cell.
#[repr(C)]
struct Slot<K, F: CellFlag = Cell<bool>> {
    head: CellHead<F>,
    value: K,
}

impl<K, F: CellFlag> Slot<K, F> {
    /// The drop of a `K` as a cell's head keeps it: `K`'s own drop, the body a trait object of a
    /// `K` drops through too, and not a body of the cell's for each kind of value placed.
    // SAFETY: `K` is `Sized` (a slot's value is), so `*mut K` and `*mut u8` are pointers with no
    // metadata, which the Rust reference's rules of function pointer ABI compatibility pass alike:
    // a call through the `unsafe fn(*mut u8)` is a call of `drop_in_place::<K>` with the same
    // address. The head hands it a `K`'s place only (`let_go`).
    const WHOLE: DropWhole = unsafe {
        core::mem::transmute::<unsafe fn(*mut K), DropWhole>(core::ptr::drop_in_place::<K>)
    };

    /// Where the value lies, as a head's word keeps it ([`value_at`]): the base-2 logarithm of
    /// `K`'s alignment, which its place bits hold.
    const PLACE: usize = {
        let place = core::mem::align_of::<K>().trailing_zeros() as usize;
        assert!(
            place <= PLACE_MASK,
            "a cell's value is aligned to 32 KiB at most"
        );
        place
    };
}

/// A handle on the value a cell holds, counted as an `Rc` is: a clone names the same value, and
/// the last handle to go drops it and gives the cell back. `T` is the value's type or a trait
/// object of it ([`Self::unsize`]). `N` is how its handles are counted ([`CountKind`]): one
/// task's ([`OneTask`], not `Send`) or several threads' ([`Atomic`]).
pub struct CellRc<T: ?Sized, N: CountKind = OneTask> {
    head: NonNull<CellHead<N::Flag>>,
    value: NonNull<T>,
    _owns: PhantomData<T>,
    _count: PhantomData<fn() -> N>,
}

// SAFETY: a handle of the atomic kind counts its cell with read-modify-writes ordered as an
// `Arc`'s are, so clones and let gos on several threads keep one count, and the last handle drops
// the value after every other handle let go. Its cell is the heap's, which any thread gives back,
// or one of a table of atomic flags (`Atomic::Flag`), given back by an ordered store. The value
// is reached through shared references only, so sending a handle or sharing one needs the value
// to be `Send` and `Sync`, as `Arc` asks.
#[cfg(target_has_atomic = "8")]
unsafe impl<T: ?Sized + Send + Sync> Send for CellRc<T, Atomic> {}
// SAFETY: as for `Send` above.
#[cfg(target_has_atomic = "8")]
unsafe impl<T: ?Sized + Send + Sync> Sync for CellRc<T, Atomic> {}

/// A cell for a slot of `layout`, its head written with one handle, `whole` and `place`, its
/// value not yet: a claimed cell of `cells` when a table is lent, `None` when every cell is taken
/// or a cell is too small or not aligned for the slot; a block of the heap when no table is, `None`
/// when the heap refuses it. Out of line: the one body of every kind of value a cell holds, which
/// tells them apart by the slot's layout, the drop of its value and where the value lies alone.
#[inline(never)]
fn head_in<F: CellFlag>(
    cells: Option<&LentByteCells<F>>,
    layout: Layout,
    whole: DropWhole,
    place: usize,
) -> Option<NonNull<CellHead<F>>> {
    match cells {
        Some(cells) => table_head(cells, layout, whole, place),
        None => heap_head(layout, whole, place),
    }
}

/// A cell made through `cells` for a slot of `layout`, its head written with `whole` and
/// `place`, by the maker its origin names: [`head_in`] for a source of a table or the heap,
/// `lent_head` for one of a table alone, and a block of the heap with no table named for one whose
/// every cell is the heap's. Inlined: what is left is a call of one body.
#[inline(always)]
fn head_of<F: CellFlag, S: CellSource<F>>(
    cells: &S,
    layout: Layout,
    whole: DropWhole,
    place: usize,
) -> Option<NonNull<CellHead<F>>> {
    match S::ORIGIN {
        CellOrigin::Heap => heap_head(layout, whole, place),
        CellOrigin::TableOrHeap => head_in(cells.table(), layout, whole, place),
        CellOrigin::Table => lent_head(cells.table(), layout, whole, place),
    }
}

/// Why a claim through `cells` made no cell: the heap had no room where the cell was to be one
/// of its blocks, and otherwise the table had no cell left that fits.
fn claim_refused<F: CellFlag, S: CellSource<F>>(cells: &S) -> LinkOpenError {
    match S::ORIGIN {
        CellOrigin::Heap => LinkOpenError::NoMemory,
        CellOrigin::TableOrHeap if cells.table().is_none() => LinkOpenError::NoMemory,
        CellOrigin::TableOrHeap | CellOrigin::Table => LinkOpenError::Exhausted,
    }
}

/// A claimed cell of `cells` for a slot of `layout`, its head written with `whole` and `place`:
/// `None` while no table is lent, and otherwise as `table_head` answers. Out of line, as
/// [`head_in`] is, so a source of a table alone names no maker of the heap.
#[inline(never)]
fn lent_head<F: CellFlag>(
    cells: Option<&LentByteCells<F>>,
    layout: Layout,
    whole: DropWhole,
    place: usize,
) -> Option<NonNull<CellHead<F>>> {
    table_head(cells?, layout, whole, place)
}

/// A claimed cell of `cells` for a slot of `layout`, its head written with `whole` and
/// `place`; `None` when every cell is taken, a cell is too small for the slot, or the cell is
/// not aligned for it.
fn table_head<F: CellFlag>(
    cells: &LentByteCells<F>,
    layout: Layout,
    whole: DropWhole,
    place: usize,
) -> Option<NonNull<CellHead<F>>> {
    if !fits_layout(cells.size(), layout) {
        return None;
    }
    let (base, claim) = cells.take()?;
    // A table's cells start on its span's alignment, and each is a whole number of alignments
    // long (`fits_layout`), so this holds; a table laid out otherwise is refused, the cell given
    // back at once.
    if (base.as_ptr() as usize).checked_rem(layout.align()) != Some(0) {
        // SAFETY: the cell was taken just above, at `base`, and nothing was written in it.
        unsafe { claim.give(base) };
        return None;
    }
    // SAFETY: the take lends this cell to this call alone, of the slot's layout and aligned for
    // it; the head keeps its claim, which gives the cell back when the last handle goes.
    Some(unsafe { write_head(base, Owner::Table(claim), whole, place) })
}

/// A block of the heap for a slot of `layout`, its head written with `whole` and `place`: the
/// cell of a value no table is lent for, given back to the heap with the same layout. `None` when
/// the heap refuses the block: a link made then is refused as one past a table's cells is, and the
/// program goes on.
#[inline(never)]
fn heap_head<F: CellFlag>(
    layout: Layout,
    whole: DropWhole,
    place: usize,
) -> Option<NonNull<CellHead<F>>> {
    // A slot's layout is never of no bytes: it holds a head.
    let base = wz_heap::take_block(layout, false)?;
    // SAFETY: the block is the heap's, of the slot's layout, and this call's alone.
    Some(unsafe { write_head(base, Owner::Heap(layout), whole, place) })
}

/// The head of a cell at `base`, written with one handle, `owner`, `whole` and `place`.
///
/// # Safety
/// `base` is memory of a slot's layout that nothing else reaches, and `owner` is where it came
/// from.
unsafe fn write_head<F: CellFlag>(
    base: NonNull<u8>,
    owner: Owner<F>,
    whole: DropWhole,
    place: usize,
) -> NonNull<CellHead<F>> {
    let head = base.cast::<CellHead<F>>();
    // SAFETY: the caller's contract: the memory is the slot's alone, and a slot starts with its
    // head, aligned for it.
    unsafe {
        head.as_ptr().write(CellHead {
            word: CountWord::new(ONE_HANDLE | place),
            owner,
            whole,
        });
    }
    head
}

/// Give the cell `head` heads back to where it came from: its table, or the heap.
///
/// # Safety
/// `head` heads a cell whose value was dropped and which no handle names any more.
#[inline(never)]
unsafe fn give_back<F: CellFlag>(head: NonNull<CellHead<F>>) {
    // SAFETY: the caller's contract: the head is whole and read for the last time. The owner is
    // moved out before the memory it lies in is given back, so it is not read again.
    let owner = unsafe { core::ptr::addr_of!((*head.as_ptr()).owner).read() };
    match owner {
        Owner::Table(claim) => {
            // SAFETY: the cell the claim took starts at the head; its value is dropped and nothing
            // reaches it after this call.
            let given = unsafe { claim.give(head.cast::<u8>()) };
            debug_assert!(given, "a head's cell is its claim's and held");
        }
        // SAFETY: the block is the heap's, taken with this layout by `heap_head`, and nothing
        // reaches it after this call.
        Owner::Heap(layout) => unsafe { wz_heap::give_block(head.cast::<u8>(), layout) },
        Owner::Place => {}
    }
}

/// Let go of one handle on the cell `head` heads: the last drops the value placed through the
/// cell's `whole` and gives the cell back. Out of line: the one body of every handle's drop,
/// which each kind of handle only calls.
///
/// # Safety
/// `head` heads a cell whose value was placed and not dropped, named by a handle that is let go
/// of here and not used after.
#[inline(never)]
unsafe fn let_go<N: CountKind>(head: NonNull<CellHead<N::Flag>>) {
    // SAFETY: the caller's contract: a handle names the cell, so its head is live.
    let cell = unsafe { head.as_ref() };
    // A count held at its most was passed by a clone it did not count, so it no longer says when
    // the last handle goes: the value is kept for good. Otherwise the handle let go of is
    // counted, so the count is one at least.
    let word = N::update(&cell.word, |word| {
        word.checked_add(ONE_HANDLE)
            .map(|_| word.wrapping_sub(ONE_HANDLE))
    });
    if word.checked_add(ONE_HANDLE).is_none() {
        return;
    }
    let left = word.wrapping_sub(ONE_HANDLE);
    if left < ONE_HANDLE {
        let (whole, at) = (cell.whole, value_at(left & PLACE_MASK));
        // SAFETY: this was the last handle, so nothing names the value or the cell after this,
        // and the value was placed at `at` and not dropped: `whole` drops it as the type it was
        // placed as, whatever view of it the handle was, before the cell goes back.
        unsafe {
            whole(head.as_ptr().cast::<u8>().add(at));
            give_back(head);
        }
    }
}

/// Whether a slot of `layout` fits a cell of `size` bytes of a table, whose cells start on an
/// arena's alignment: the whole slot fits, it asks for no more alignment than that, and the cells
/// are a whole number of alignments long, so each starts on it too.
const fn fits_layout(size: usize, layout: Layout) -> bool {
    layout.size() <= size
        && layout.align() <= ARENA_ALIGN
        && matches!(size.checked_rem(ARENA_ALIGN), Some(0))
}

impl<K, N: CountKind> CellRc<K, N> {
    /// `value` in a cell of its own on the heap, its handles counted by `N`. `None`, with
    /// `value` let go of, when the heap refuses the cell: the program goes on.
    pub fn try_on_heap(value: K) -> Option<Self> {
        Self::in_cells_of(&HeapCells, value).ok()
    }

    /// The handle of the cell `head` heads, its value written from `value`.
    ///
    /// # Safety
    /// `head` heads a cell laid out for `Slot<K, N::Flag>`, its head written with one handle, its
    /// value not written, and no handle names it yet.
    unsafe fn fill(head: NonNull<CellHead<N::Flag>>, value: K) -> Self {
        let slot = head.cast::<Slot<K, N::Flag>>().as_ptr();
        // SAFETY: the caller's contract: the cell is a slot of `K` that only this call reaches, so
        // its value's place is aligned for `K`, written once here, and never null.
        unsafe {
            let at = core::ptr::addr_of_mut!((*slot).value);
            at.write(value);
            Self {
                head,
                value: NonNull::new_unchecked(at),
                _owns: PhantomData,
                _count: PhantomData,
            }
        }
    }

    /// `value` in a cell made through `cells` ([`CellSource`]), its handles counted by `N`: a
    /// cell of a lent table, of whose flags `N` gives a cell back by, or one of the heap; `value`
    /// back when no cell takes it or the heap refuses one.
    pub fn in_cells_of<S: CellSource<N::Flag>>(cells: &S, value: K) -> Result<Self, K> {
        match head_of(
            cells,
            Layout::new::<Slot<K, N::Flag>>(),
            Slot::<K, N::Flag>::WHOLE,
            Slot::<K, N::Flag>::PLACE,
        ) {
            // SAFETY: the head heads a cell of `Slot<K, N::Flag>`'s layout, written with one
            // handle, whose value this writes.
            Some(head) => Ok(unsafe { Self::fill(head, value) }),
            None => Err(value),
        }
    }

    /// `value` in a cell written at `at`, its handles counted by `N`: the last handle drops the
    /// value and gives nothing back, the place being its maker's. What a session whose image holds
    /// the cell makes it with, where no heap is asked and none refuses.
    ///
    /// # Safety
    /// `at` is aligned to an arena's alignment, and the [`Self::cell_bytes_of`] bytes from it are
    /// valid for reads and writes, used by nothing else, and stay so for as long as any handle on
    /// the cell lives.
    pub unsafe fn in_place(at: NonNull<u8>, value: K) -> Self {
        debug_assert!(
            fits_layout(Self::cell_bytes_of(), Layout::new::<Slot<K, N::Flag>>())
                && (at.as_ptr() as usize).checked_rem(ARENA_ALIGN) == Some(0),
            "a place holds the cell on an arena's alignment"
        );
        // SAFETY: the caller's contract: the memory is a slot of `K`'s layout, aligned for it,
        // that only this call reaches; its head is written with one handle, its value not yet.
        unsafe {
            let head = write_head(
                at,
                Owner::Place,
                Slot::<K, N::Flag>::WHOLE,
                Slot::<K, N::Flag>::PLACE,
            );
            Self::fill(head, value)
        }
    }

    /// The bytes of a cell that holds a `K` counted by `N`, a whole number of an arena's
    /// alignments: what a cell `Self::in_cells_of` made on the heap asked of it.
    pub const fn cell_bytes_of() -> usize {
        match size_of::<Slot<K, N::Flag>>().checked_next_multiple_of(ARENA_ALIGN) {
            Some(bytes) => bytes,
            None => usize::MAX,
        }
    }

    /// [`Self::claim_of`], refused as a link's open is when no cell was made: for want of memory
    /// where the cell was to be a block of the heap ([`LinkOpenError::NoMemory`]), which the open
    /// does not dial again, and as one past a table's cells ([`LinkOpenError::Exhausted`]),
    /// which a later dial may find a cell of freed.
    pub fn try_claim_of<S: CellSource<N::Flag>>(
        cells: &S,
    ) -> Result<CellClaim<K, N>, LinkOpenError> {
        Self::claim_of(cells).ok_or_else(|| claim_refused::<N::Flag, S>(cells))
    }

    /// [`CellRc::claim`] for handles counted by `N`, its cell made through `cells`
    /// ([`Self::in_cells_of`]).
    pub fn claim_of<S: CellSource<N::Flag>>(cells: &S) -> Option<CellClaim<K, N>> {
        let head = head_of(
            cells,
            Layout::new::<Slot<K, N::Flag>>(),
            Slot::<K, N::Flag>::WHOLE,
            Slot::<K, N::Flag>::PLACE,
        )?;
        Some(CellClaim {
            head,
            _owns: PhantomData,
        })
    }
}

impl<K> CellRc<K> {
    /// `value` in a cell of `cells`, or `value` back when every cell is taken or a cell is too
    /// small for it, or not aligned for it.
    pub fn place(cells: &LentByteCells, value: K) -> Result<Self, K> {
        Self::in_cells_of(&Some(*cells), value)
    }

    /// `value` in a cell of `cells` when a table is lent, or `value` back when none of its cells
    /// takes it ([`Self::place`]); in a cell of its own on the heap when no table is
    /// ([`Self::try_boxed`]), or `value` back when the heap refuses the cell. What every maker of a link's part asks, whichever memory the session
    /// lends. The cell is made by `head_in`, out of line; what is left here, for each kind of
    /// value, is moving the value into it.
    pub fn in_cells(cells: Option<&LentByteCells>, value: K) -> Result<Self, K> {
        Self::in_cells_of(&cells.copied(), value)
    }

    /// A cell for a value of `K`, claimed and not yet written: one of `cells` when a table is
    /// lent, `None` when every cell is taken or a cell is too small or not aligned for it, and one
    /// of its own on the heap when none is ([`Self::in_cells`]). Its value is written in it where
    /// it stays ([`CellClaim::made`]); one let go of unwritten goes back. `None` too when the
    /// heap refuses the cell.
    pub fn claim(cells: Option<&LentByteCells>) -> Option<CellClaim<K>> {
        Self::claim_of(&cells.copied())
    }

    /// `value` in a cell of its own on the heap: the handle of a link lent no table. `None`, with
    /// `value` let go of, when the heap refuses the cell.
    pub fn try_boxed(value: K) -> Option<Self> {
        Self::try_on_heap(value)
    }

    /// Whether a value of `K` fits a cell of `size` bytes of a table, whose cells start on an
    /// arena's alignment: the whole slot fits, it asks for no more alignment than that, and the
    /// cells are a whole number of alignments long, so each starts on it too.
    pub const fn fits(size: usize) -> bool {
        fits_layout(size, Layout::new::<Slot<K>>())
    }

    /// The bytes of a cell that holds a `K`, a whole number of an arena's alignments: what a
    /// table is laid out with for its links' largest driver.
    pub const fn cell_bytes() -> usize {
        match size_of::<Slot<K>>().checked_next_multiple_of(ARENA_ALIGN) {
            Some(bytes) => bytes,
            None => usize::MAX,
        }
    }
}

/// The larger of two cells' bytes: what a table whose cells each hold a value of either size is
/// laid out with. A `const fn`, as a stack's cells are a constant of its type
/// (`crate::session_drive::SessionLinks::LINK_CELL_BYTES`).
pub const fn larger_cell(one: usize, other: usize) -> usize {
    if one > other {
        one
    } else {
        other
    }
}

/// A cell claimed for a value of `K` and not yet written ([`CellRc::claim`]). The cell is had
/// before its value's maker is formed, so what the value is made of goes into the cell from where
/// it lies, and a refused cell lets go of it there, never gathered into a maker first. Let go of
/// unwritten, the cell goes back where it came from.
pub struct CellClaim<K, N: CountKind = OneTask> {
    head: NonNull<CellHead<N::Flag>>,
    _owns: PhantomData<(K, fn() -> N)>,
}

impl<K, N: CountKind> CellClaim<K, N> {
    /// The place of the cell's value, not yet written, which the claim reaches alone.
    pub fn place(&mut self) -> &mut MaybeUninit<K> {
        let slot = self.head.cast::<Slot<K, N::Flag>>().as_ptr();
        // SAFETY: the claim heads a cell of `Slot<K>`'s layout that only it reaches; the value's
        // place is aligned for `K` and `MaybeUninit<K>` lays out as a `K`, borrowed for as long
        // as the claim is.
        unsafe { &mut *core::ptr::addr_of_mut!((*slot).value).cast::<MaybeUninit<K>>() }
    }

    /// The handle of the cell, its value written whole at [`Self::place`].
    ///
    /// # Safety
    /// A whole `K` was written at the claim's place.
    pub unsafe fn written(self) -> CellRc<K, N> {
        let slot = self.head.cast::<Slot<K, N::Flag>>().as_ptr();
        let head = self.head;
        core::mem::forget(self);
        CellRc {
            head,
            // SAFETY: the place of a cell's value, which is never null.
            value: unsafe { NonNull::new_unchecked(core::ptr::addr_of_mut!((*slot).value)) },
            _owns: PhantomData,
            _count: PhantomData,
        }
    }

    pub fn made(self, make: impl FnOnce(&mut MaybeUninit<K>) -> &mut K) -> Option<CellRc<K, N>> {
        let slot = self.head.cast::<Slot<K, N::Flag>>().as_ptr();
        // SAFETY: the claim heads a cell of `Slot<K>`'s layout that only it reaches.
        let at = unsafe { core::ptr::addr_of_mut!((*slot).value) };
        // SAFETY: the value's place is aligned for `K`, not yet written and reached by nothing
        // else, and `MaybeUninit<K>` lays out as a `K`.
        let made: *mut K = make(unsafe { &mut *at.cast::<MaybeUninit<K>>() });
        if !core::ptr::eq(made, at) {
            // Whatever the maker wrote elsewhere stays the maker's: the claim, let go of here,
            // gives the cell back without reading its value.
            return None;
        }
        let head = self.head;
        core::mem::forget(self);
        Some(CellRc {
            head,
            // SAFETY: the place of a cell's value, which is never null.
            value: unsafe { NonNull::new_unchecked(at) },
            _owns: PhantomData,
            _count: PhantomData,
        })
    }
}

impl<K, N: CountKind> CellClaim<K, N> {
    /// [`Self::made`] for a maker that may refuse: `make` writes the value in the place it is
    /// handed and answers a value of its own, or why it left the place unwritten, in which case
    /// the cell goes back unread.
    ///
    /// # Safety
    /// `make` leaves a whole `K` in the place it is handed when it answers `Ok`; on `Err` what
    /// it wrote there is let go of unread, so it holds nothing whose drop is owed.
    pub unsafe fn try_made<U, E>(
        self,
        make: impl FnOnce(&mut MaybeUninit<K>) -> Result<U, E>,
    ) -> Result<(CellRc<K, N>, U), E> {
        let slot = self.head.cast::<Slot<K, N::Flag>>().as_ptr();
        // SAFETY: the claim heads a cell of `Slot<K>`'s layout that only it reaches.
        let at = unsafe { core::ptr::addr_of_mut!((*slot).value) };
        // SAFETY: the value's place is aligned for `K`, not yet written and reached by nothing
        // else, and `MaybeUninit<K>` lays out as a `K`. A refusal returns here, the claim let go
        // of with it, which gives the cell back without reading its value.
        let made = make(unsafe { &mut *at.cast::<MaybeUninit<K>>() })?;
        let head = self.head;
        core::mem::forget(self);
        Ok((
            CellRc {
                head,
                // SAFETY: the place of a cell's value, which is never null.
                value: unsafe { NonNull::new_unchecked(at) },
                _owns: PhantomData,
                _count: PhantomData,
            },
            made,
        ))
    }
}

impl<K, N: CountKind> Drop for CellClaim<K, N> {
    fn drop(&mut self) {
        // SAFETY: a claim still held is of a cell no handle names, whose value is not written
        // whole and is not dropped: it is not read before the cell goes back.
        unsafe { give_back(self.head) }
    }
}

impl<K, N: CountKind> CellRc<K, N> {
    /// A value `write` writes in one cell made through `cells` ([`Self::in_cells_of`]: of a
    /// lent table, or of the heap), where it stays, and a handle on the part of it `as_part`
    /// answers: the parts of the value that the part reaches lie beside it and are dropped with
    /// it, by the last handle, whatever part it names. `None` when no cell takes the value or the
    /// heap refuses one, `write` not called and let go of with what it holds.
    ///
    /// # Safety
    /// `write` leaves a whole `K` at the place it is handed when it returns; one that unwinds
    /// keeps the cell, which is then never given back. `as_part` answers a pointer to a value
    /// that lives as long as the value it is handed.
    pub unsafe fn part_in_of<P, S: CellSource<N::Flag>>(
        cells: &S,
        write: impl FnOnce(*mut K),
        as_part: impl FnOnce(NonNull<K>) -> NonNull<P>,
    ) -> Option<CellRc<P, N>> {
        let head = head_of(
            cells,
            Layout::new::<Slot<K, N::Flag>>(),
            Slot::<K, N::Flag>::WHOLE,
            Slot::<K, N::Flag>::PLACE,
        )?;
        let slot = head.cast::<Slot<K, N::Flag>>().as_ptr();
        // SAFETY: the head heads a cell of `Slot<K>`'s layout, written with one handle and named
        // by none, whose value is not written: its place is aligned for `K` and this call's
        // alone, which `write` leaves whole (the caller's contract), so the value is whole when
        // the handle names it.
        let whole = unsafe {
            let at = core::ptr::addr_of_mut!((*slot).value);
            write(at);
            Self {
                head,
                value: NonNull::new_unchecked(at),
                _owns: PhantomData,
                _count: PhantomData,
            }
        };
        // SAFETY: the caller's contract on `as_part`; the cell's `whole` drops the value placed.
        Some(unsafe { whole.part(as_part) })
    }
}

impl<T: ?Sized, N: CountKind> CellRc<T, N> {
    /// This handle as one on a part of its value, `as_part` answering where the part lies.
    ///
    /// # Safety
    /// `as_part` answers a pointer to a value that lives as long as the value it is handed: the
    /// last handle drops the whole value placed, through the cell's `whole`, never the part.
    pub(crate) unsafe fn part<U>(
        self,
        as_part: impl FnOnce(NonNull<T>) -> NonNull<U>,
    ) -> CellRc<U, N> {
        let this = core::mem::ManuallyDrop::new(self);
        CellRc {
            head: this.head,
            value: as_part(this.value),
            _owns: PhantomData,
            _count: PhantomData,
        }
    }

    /// This handle as one on `U`, the value seen through `as_u`: a trait object of it.
    ///
    /// # Safety
    /// `as_u` answers a pointer to the same value it is handed (an unsizing coercion), so the
    /// handle reads the value that was placed, which the last handle drops through the cell's
    /// `whole`.
    pub unsafe fn unsize<U: ?Sized>(
        self,
        as_u: impl FnOnce(NonNull<T>) -> NonNull<U>,
    ) -> CellRc<U, N> {
        let this = core::mem::ManuallyDrop::new(self);
        CellRc {
            head: this.head,
            value: as_u(this.value),
            _owns: PhantomData,
            _count: PhantomData,
        }
    }

    /// How many handles name the value `this` names, `this` among them.
    pub fn handles(this: &Self) -> usize {
        N::read(&this.head().word).wrapping_shr(PLACE_BITS)
    }

    /// The value `this` names, as an address: two live handles name one value exactly when
    /// theirs are equal. A released cell's address can name the next value placed in it.
    pub fn as_ptr(this: &Self) -> *const T {
        this.value.as_ptr()
    }

    /// The cell's head.
    fn head(&self) -> &CellHead<N::Flag> {
        // SAFETY: a handle keeps its cell, so the head is live for as long as the handle is.
        unsafe { self.head.as_ref() }
    }
}

impl<K: BoxedLinkDriver + 'static, N: CountKind> CellRc<K, N> {
    /// This handle as the one the session's actions send through.
    pub fn into_sink(self) -> CellRc<dyn BoxedLinkDriver, N> {
        // SAFETY: the closure is the unsizing coercion of the pointer it is handed.
        unsafe { self.unsize(|value| -> NonNull<dyn BoxedLinkDriver> { value }) }
    }
}

impl<K: SessionDatagramLink + 'static, N: CountKind> CellRc<K, N> {
    /// This handle as the link the session's drive loop pumps.
    pub fn into_link(self) -> CellRc<dyn SessionDatagramLink, N> {
        // SAFETY: the closure is the unsizing coercion of the pointer it is handed.
        unsafe { self.unsize(|value| -> NonNull<dyn SessionDatagramLink> { value }) }
    }
}

/// `driver` in a cell of its own on the heap, as the session's actions send through it: the sink
/// of a link no table lends a cell. `None`, with `driver` let go of, when the heap refuses the
/// cell.
pub fn heap_sink<K: BoxedLinkDriver + 'static>(driver: K) -> Option<CellRc<dyn BoxedLinkDriver>> {
    CellRc::try_boxed(driver).map(CellRc::into_sink)
}

impl<T: ?Sized, N: CountKind> Deref for CellRc<T, N> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: a handle keeps its cell, and the cell its value, for as long as the handle is;
        // the value is only ever read through shared references.
        unsafe { self.value.as_ref() }
    }
}

/// How often, in this process, a cell was held by a clone past the most its count holds, which
/// keeps that cell's value for good. Never, but for a program that holds more handles than its
/// address space has room for; a test build stops at the first.
pub fn held_past_count() -> usize {
    HELD_PAST_COUNT.load(Ordering::Relaxed)
}

/// Count one more handle on the cell `head` heads; past the most its count holds, keep the count
/// there, which keeps the value for good ([`let_go`]), and count the clone
/// ([`held_past_count`]). Out of line: the one body of every handle's clone.
#[inline(never)]
fn hold<N: CountKind>(head: &CellHead<N::Flag>) {
    let was = N::update(&head.word, |word| word.checked_add(ONE_HANDLE));
    let past = was.checked_add(ONE_HANDLE).is_none();
    debug_assert!(
        !past,
        "a cell was held by more handles than its count holds"
    );
    if past {
        HELD_PAST_COUNT.store(
            HELD_PAST_COUNT.load(Ordering::Relaxed).saturating_add(1),
            Ordering::Relaxed,
        );
    }
}

impl<T: ?Sized, N: CountKind> Clone for CellRc<T, N> {
    fn clone(&self) -> Self {
        hold::<N>(self.head());
        Self {
            head: self.head,
            value: self.value,
            _owns: PhantomData,
            _count: PhantomData,
        }
    }
}

impl<T: ?Sized, N: CountKind> Drop for CellRc<T, N> {
    fn drop(&mut self) {
        // SAFETY: the handle names its cell, whose value was placed and not dropped, and is let
        // go of here once.
        unsafe { let_go::<N>(self.head) }
    }
}

/// The one handle that owns the value of a cell ([`Self::of_only`]): its drop drops the value and
/// gives the cell back. Every other handle on the value is a [`CellRef`], which counts nothing, so
/// a value an owner keeps is held and let go of with no count kept.
///
/// What makes a [`CellRef`] sound is that it is read only while the owner it was made from
/// ([`Self::reference`]) lives: its holder drops it, or stops reading it, before the owner goes.
/// No lifetime says so, because the two are kept by holders the type system does not relate (a
/// face's pump in its read slot, the face's wire and the owner in its send part). So the order is
/// checked where it can be: the owner writes a generation in its cell's count word, which no other
/// owner in the process had (in a debug build; one in every build else), and clears it before it
/// lets the value go; a read through a `CellRef` asserts in a debug build that the word holds the
/// generation it was made under. A stale reference read after its owner went finds the word
/// cleared, or holding the generation of the next owner of the same cell, and the read is refused
/// before it reaches the value. The cell's head stays readable after the owner went only for a
/// cell of a session's table, which the table keeps; an owner of a cell of the heap is made only
/// where no reference can outlive it.
pub struct CellOwner<T: ?Sized, N: CountKind = OneTask> {
    head: NonNull<CellHead<N::Flag>>,
    value: NonNull<T>,
    _owns: PhantomData<T>,
    _count: PhantomData<fn() -> N>,
}

/// A handle that counts nothing on the value a [`CellOwner`] owns ([`CellOwner::reference`]):
/// copied and dropped with no write to the cell, and read only while the owner lives, which a
/// debug build asserts at each read (`CellOwner`'s safety argument).
pub struct CellRef<T: ?Sized, N: CountKind = OneTask> {
    /// The cell's head, whose word a debug build reads at each read of the value; `None` for a
    /// value its holder keeps in a place of its own, outside any cell ([`Self::over_place`]).
    #[cfg(debug_assertions)]
    head: Option<NonNull<CellHead<N::Flag>>>,
    value: NonNull<T>,
    /// The owner's generation, which the cell's word holds while the owner lives.
    #[cfg(debug_assertions)]
    generation: usize,
    _count: PhantomData<fn() -> N>,
}

/// The generation the last owner made in this process was given ([`next_generation`]): read and
/// written apart, as `HELD_PAST_COUNT` is, since a race only lets two owners share one, which a
/// debug check then does not tell apart.
#[cfg(debug_assertions)]
static OWNER_GENERATION: AtomicUsize = AtomicUsize::new(0);

/// The generation the next owner writes in its cell's word: one no earlier owner had in a debug
/// build, never zero (the word an owner leaves as it goes); one in every other build.
fn next_generation() -> usize {
    #[cfg(debug_assertions)]
    {
        let next = OWNER_GENERATION.load(Ordering::Relaxed).wrapping_add(1)
            & usize::MAX.wrapping_shr(PLACE_BITS);
        let next = next.max(1);
        OWNER_GENERATION.store(next, Ordering::Relaxed);
        next
    }
    #[cfg(not(debug_assertions))]
    {
        1
    }
}

impl<T: ?Sized, N: CountKind> CellOwner<T, N> {
    /// `only`, the one handle on its value, as the value's owner; `only` handed back when another
    /// handle names the value too.
    pub fn of_only(only: CellRc<T, N>) -> Result<Self, CellRc<T, N>> {
        if CellRc::handles(&only) != 1 {
            return Err(only);
        }
        // SAFETY: `only` is the one handle on its value, read off its count just now.
        Ok(unsafe { Self::of_only_unchecked(only) })
    }

    /// [`Self::of_only`] with the count not asked: what a maker of the value calls with the handle
    /// it made.
    ///
    /// # Safety
    /// `only` is the one handle on its value.
    pub(crate) unsafe fn of_only_unchecked(only: CellRc<T, N>) -> Self {
        debug_assert_eq!(CellRc::handles(&only), 1, "an owner is the one handle");
        let only = core::mem::ManuallyDrop::new(only);
        let owner = Self {
            head: only.head,
            value: only.value,
            _owns: PhantomData,
            _count: PhantomData,
        };
        let generation = next_generation().wrapping_shl(PLACE_BITS);
        N::update(&owner.head().word, |word| {
            Some(generation | (word & PLACE_MASK))
        });
        owner
    }

    /// This owner as one of `U`, the value seen through `as_u`: a trait object of it. The
    /// generation in the cell's word is the same owner's, so a reference made before reads on.
    ///
    /// # Safety
    /// `as_u` answers a pointer to the same value it is handed (an unsizing coercion), so the owner
    /// drops the value that was placed, through the cell's `whole`.
    pub unsafe fn unsize<U: ?Sized>(
        self,
        as_u: impl FnOnce(NonNull<T>) -> NonNull<U>,
    ) -> CellOwner<U, N> {
        let this = core::mem::ManuallyDrop::new(self);
        CellOwner {
            head: this.head,
            value: as_u(this.value),
            _owns: PhantomData,
            _count: PhantomData,
        }
    }

    /// A reference on the value that counts nothing, read only while this owner lives.
    ///
    /// Unsafe, and the one place [`CellRef`]'s soundness is stated: a reference is `Copy` and is
    /// kept by holders the type system does not relate to the owner (a face's pump, a group's
    /// typed hold), so no lifetime can say it goes first, and the debug build's check of the
    /// owner's generation is no proof (a release build reads on). The maker of the reference names
    /// where it and its copies go and that each goes, or stops being read, before this owner does.
    /// A value whose pump and sink are made by one maker keeps the two in a type that hands neither
    /// out alone (`crate::session_drive::OpenedLink`).
    ///
    /// A reference cannot be made without it:
    ///
    /// ```compile_fail,E0133
    /// use wz_runtime_coop::link_cells::{CellOwner, CellRc};
    /// let owner = CellOwner::of_only(CellRc::try_on_heap(7u32).unwrap()).ok().unwrap();
    /// let reference = owner.reference();
    /// drop(owner);
    /// let _ = *reference;
    /// ```
    ///
    /// # Safety
    ///
    /// The answer, and every copy of it or reference made of it, is read only while this owner
    /// lives: its holders let it go, or never read it again, before the owner is dropped.
    pub unsafe fn reference(&self) -> CellRef<T, N> {
        CellRef {
            #[cfg(debug_assertions)]
            head: Some(self.head),
            value: self.value,
            #[cfg(debug_assertions)]
            generation: N::read(&self.head().word).wrapping_shr(PLACE_BITS),
            _count: PhantomData,
        }
    }

    /// The cell's head.
    fn head(&self) -> &CellHead<N::Flag> {
        // SAFETY: an owner keeps its cell, so the head is live for as long as the owner is.
        unsafe { self.head.as_ref() }
    }

    /// The owner as the address of its cell's head, its drop left to [`release_owned`]: what an
    /// owner whose value a later holder lets go of hands that holder.
    #[cfg(feature = "held-sessions")]
    pub(crate) fn into_head(self) -> *mut () {
        let this = core::mem::ManuallyDrop::new(self);
        this.head.as_ptr().cast()
    }
}

/// Drop the value of the cell whose head is at `head` and give the cell back, as its owner's drop
/// does: the drop [`CellOwner::into_head`] left.
///
/// # Safety
/// `head` is what `CellOwner::into_head` answered for an owner counted by `N`, run once.
#[cfg(feature = "held-sessions")]
pub(crate) unsafe fn release_owned<N: CountKind>(head: *mut ()) {
    // SAFETY: the caller's: the owner's head, whose value was placed and not dropped.
    unsafe { release::<N>(NonNull::new_unchecked(head.cast())) }
}

impl<T: ?Sized, N: CountKind> Deref for CellOwner<T, N> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: an owner keeps its cell, and the cell its value, for as long as the owner is;
        // the value is only ever read through shared references.
        unsafe { self.value.as_ref() }
    }
}

impl<T: ?Sized, N: CountKind> Drop for CellOwner<T, N> {
    fn drop(&mut self) {
        // SAFETY: the owner names its cell, whose value was placed and not dropped, and is the one
        // handle that drops it, here once.
        unsafe { release::<N>(self.head) }
    }
}

/// Drop the value of the cell `head` heads and give the cell back, the owner's generation cleared
/// from its word first, so a reference read after this finds none.
///
/// # Safety
/// `head` heads a cell whose value was placed and not dropped, owned by a [`CellOwner`] that
/// is let go of here and not used after.
#[inline(never)]
unsafe fn release<N: CountKind>(head: NonNull<CellHead<N::Flag>>) {
    // SAFETY: the caller's contract: the owner names the cell, so its head is live.
    let cell = unsafe { head.as_ref() };
    let word = N::update(&cell.word, |word| Some(word & PLACE_MASK));
    let (whole, at) = (cell.whole, value_at(word & PLACE_MASK));
    // SAFETY: the owner was the one handle that drops the value, placed at `at` and not dropped:
    // `whole` drops it as the type it was placed as before the cell goes back.
    unsafe {
        whole(head.as_ptr().cast::<u8>().add(at));
        give_back(head);
    }
}

impl<T: ?Sized, N: CountKind> CellRef<T, N> {
    /// A reference that counts nothing on the value at `value`, which its holder keeps in a place
    /// of its own rather than in a cell (a face's row): no owner's generation is kept, so a debug
    /// build has nothing to check a read against.
    ///
    /// # Safety
    /// `value` is a whole `T`, and the answer, every copy of it and every reference made of it
    /// is read only while the value lies there: their holders let them go, or never read them
    /// again, before the holder of the place drops the value.
    pub unsafe fn over_place(value: NonNull<T>) -> Self {
        Self {
            #[cfg(debug_assertions)]
            head: None,
            value,
            #[cfg(debug_assertions)]
            generation: 0,
            _count: PhantomData,
        }
    }

    /// This reference as one on `U`, the value seen through `as_u`: a trait object of it.
    ///
    /// # Safety
    /// `as_u` answers a pointer to the same value it is handed (an unsizing coercion).
    pub unsafe fn unsize<U: ?Sized>(
        self,
        as_u: impl FnOnce(NonNull<T>) -> NonNull<U>,
    ) -> CellRef<U, N> {
        CellRef {
            #[cfg(debug_assertions)]
            head: self.head,
            value: as_u(self.value),
            #[cfg(debug_assertions)]
            generation: self.generation,
            _count: PhantomData,
        }
    }

    /// This reference as one on a part of the value, a `U` lying inside it (a field), read while
    /// the owner of the whole value lives, as this one is.
    ///
    /// # Safety
    /// `at` answers a pointer to a `U` that lies inside the value it is handed and lives as long
    /// as the value does.
    pub(crate) unsafe fn part<U: ?Sized>(
        self,
        at: impl FnOnce(NonNull<T>) -> NonNull<U>,
    ) -> CellRef<U, N> {
        CellRef {
            #[cfg(debug_assertions)]
            head: self.head,
            value: at(self.value),
            #[cfg(debug_assertions)]
            generation: self.generation,
            _count: PhantomData,
        }
    }

    /// The value the reference names, as an address.
    pub fn as_ptr(this: &Self) -> *const T {
        this.value.as_ptr()
    }

    /// The value, or `None` where a debug build finds the owner the reference was made from gone
    /// ([`Self::owner_lives`]): the refusal every read through the reference asserts it does not
    /// meet. Outside a debug build, which keeps no generation to tell, always the value.
    pub fn try_get(this: &Self) -> Option<&T> {
        // The value is formed only once the owner is found living.
        if Self::owner_lives(this) {
            // SAFETY: read only while the owner lives, which a debug build checked just now;
            // outside one, the holder's order keeps every read inside the owner's life
            // (`CellOwner`'s safety argument).
            Some(unsafe { this.value.as_ref() })
        } else {
            None
        }
    }

    /// Whether the owner the reference was made from still owns the value, read off the cell's
    /// word: always `true` outside a debug build, which keeps no generation to tell, and for a
    /// reference on a value kept outside any cell ([`Self::over_place`]).
    pub fn owner_lives(this: &Self) -> bool {
        #[cfg(debug_assertions)]
        {
            let Some(head) = this.head else {
                return true;
            };
            // SAFETY: the head of a cell of a session's table stays readable while the table
            // lives, whoever owns the cell (`CellOwner`'s safety argument).
            let word = N::read(&unsafe { head.as_ref() }.word);
            word.wrapping_shr(PLACE_BITS) == this.generation
        }
        #[cfg(not(debug_assertions))]
        {
            let _ = this;
            true
        }
    }
}

impl<T: ?Sized, N: CountKind> Clone for CellRef<T, N> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: ?Sized, N: CountKind> Copy for CellRef<T, N> {}

impl<T: ?Sized, N: CountKind> Deref for CellRef<T, N> {
    type Target = T;

    fn deref(&self) -> &T {
        debug_assert!(
            Self::try_get(self).is_some(),
            "a cell's value was read through a reference that outlived its owner"
        );
        // SAFETY: a reference is read only while its owner lives (`CellOwner`'s safety
        // argument, asserted above in a debug build), and the owner keeps the cell and its value.
        unsafe { self.value.as_ref() }
    }
}

/// A kind of value one face keeps its link's parts in (its pump, its actions, its sink), whose
/// handles are counted for one task ([`OneFace`]) and so are not `Send` one by one: the value
/// moves between threads whole, in its face's place (`crate::faces::FaceSite`), whose lock lets
/// one thread at a time reach it.
///
/// # Safety
///
/// A value of the type is not `Send` only because of handles, cells and counts whose every other
/// holder is a part of the same value, and safe code reaches none of them through a borrow of it:
/// the type's makers take no such handle from outside the value, and its fields and methods hand
/// none out, only references to what it holds. It holds nothing bound to the thread it was made on
/// (a guard of a lock, a value a thread-local names), and the drop of any of its parts may run on
/// any thread once the whole value has moved there.
pub unsafe trait FaceParts: 'static {}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use alloc::rc::Rc;
    use core::cell::Cell;

    /// A value that counts its drops.
    struct Counted(Rc<Cell<u32>>);

    impl Drop for Counted {
        fn drop(&mut self) {
            self.0.set(self.0.get().saturating_add(1));
        }
    }

    trait Named {
        fn name(&self) -> u32;
    }

    impl Named for Counted {
        fn name(&self) -> u32 {
            7
        }
    }

    trait Numbered {
        fn number(&self) -> u32;
    }

    impl Numbered for Counted {
        fn number(&self) -> u32 {
            9
        }
    }

    /// A value that asks for more alignment than a cell's head does.
    #[repr(align(16))]
    struct Wide(Counted);

    impl Named for Wide {
        fn name(&self) -> u32 {
            self.0.name()
        }
    }

    /// A table of two cells of `size` bytes, in memory of the test's own, lent as a session's
    /// arena lends its tables.
    fn table(size: usize) -> LentByteCells {
        table_of::<Cell<bool>>(size)
    }

    /// [`table`] with flags of the form `F`.
    fn table_of<F: CellFlag>(size: usize) -> LentByteCells<F> {
        use wz_session_core::bounded::Arena;

        const BYTES: usize = 1024;
        #[repr(C, align(16))]
        struct Memory([u8; BYTES]);

        let memory: &'static mut Memory = Box::leak(Box::new(Memory([0; BYTES])));
        // SAFETY: the memory is leaked, so it outlives the arena, the table and every claim of
        // it; it is aligned as an arena's spans start, BYTES long, and used by nothing else.
        let mut arena = unsafe { Arena::over(NonNull::from(memory).cast::<u8>(), BYTES) };
        arena
            .lend_byte_cells_of::<F>(size, 2)
            .expect("the memory holds two cells")
    }

    /// An owner made of the one handle on a value gives its cell back once, as it goes, whatever
    /// references were made of it; a value with a second handle makes no owner. Turned red by an
    /// owner that leaves its cell claimed, drops its value twice, or a reference that counts.
    #[test]
    fn an_owner_gives_its_cell_back_once_whatever_references_it_made() {
        let cells = table(CellRc::<Counted>::cell_bytes());
        let drops = Rc::new(Cell::new(0));
        let only = CellRc::place(&cells, Counted(drops.clone()))
            .ok()
            .expect("a cell");
        let second = only.clone();
        let Err(only) = CellOwner::of_only(only) else {
            panic!("CONTROL: two handles make no owner");
        };
        drop(second);
        let owner = CellOwner::of_only(only).ok().expect("the one handle owns");
        // SAFETY: the reference is read while its owner lives, and past it only by `try_get`, which reads the table's head alone.
        let first = unsafe { owner.reference() };
        let copy = first;
        assert_eq!(
            (first.name(), copy.name()),
            (7, 7),
            "references read the value"
        );
        assert_eq!(
            (drops.get(), cells.in_use()),
            (0, 1),
            "references let nothing go"
        );
        drop(owner);
        assert_eq!(
            (drops.get(), cells.in_use()),
            (1, 0),
            "the owner drops the value and frees the cell, once"
        );
    }

    /// A reference read after its owner went is refused in a debug build, even once the cell is
    /// owned again by the next value placed in it: its read answers no value. Turned red by an
    /// owner that leaves its generation in the word, or a read that does not ask it.
    #[cfg(debug_assertions)]
    #[test]
    fn a_reference_that_outlived_its_owner_is_refused_on_its_read() {
        let cells = table(CellRc::<Counted>::cell_bytes());
        let drops = Rc::new(Cell::new(0));
        let owner = CellOwner::of_only(
            CellRc::place(&cells, Counted(drops.clone()))
                .ok()
                .expect("a cell"),
        )
        .ok()
        .expect("the one handle owns");
        // SAFETY: the reference is read while its owner lives, and past it only by `try_get`, which reads the table's head alone.
        let stale = unsafe { owner.reference() };
        assert_eq!(
            CellRef::try_get(&stale).map(Named::name),
            Some(7),
            "CONTROL: read while the owner lives"
        );
        drop(owner);
        assert!(CellRef::try_get(&stale).is_none(), "the owner went");
        let next = CellOwner::of_only(
            CellRc::place(&cells, Counted(drops.clone()))
                .ok()
                .expect("the cell again"),
        )
        .ok()
        .expect("the one handle owns");
        assert!(
            CellRef::try_get(&stale).is_none(),
            "the cell's next owner is not the stale reference's"
        );
        // SAFETY: the reference is read while its owner lives, and past it only by `try_get`, which reads the table's head alone.
        assert_eq!(
            unsafe { next.reference() }.name(),
            7,
            "CONTROL: the next owner's own reference reads it"
        );
        drop(next);
    }

    /// A value placed in a cell is named by every clone of its handle, dropped once when the last
    /// goes, and its cell is given back then and not before; a cell past the table's is refused
    /// with the value handed back.
    #[test]
    fn a_placed_value_lives_while_a_handle_does_and_gives_its_cell_back() {
        let cells = table(CellRc::<Counted>::cell_bytes());
        let drops = Rc::new(Cell::new(0));
        let first = CellRc::place(&cells, Counted(drops.clone()))
            .ok()
            .expect("a cell");
        let second = CellRc::place(&cells, Counted(drops.clone()))
            .ok()
            .expect("a cell");
        assert_eq!(cells.in_use(), 2);
        let refused = CellRc::place(&cells, Counted(drops.clone()));
        assert!(refused.is_err(), "past the table's cells");
        drop(refused);
        assert_eq!(
            drops.get(),
            1,
            "the refused value was handed back and dropped by the caller"
        );
        let copy = first.clone();
        drop(first);
        assert_eq!(
            (drops.get(), cells.in_use()),
            (1, 2),
            "a clone keeps the value and its cell"
        );
        drop(copy);
        assert_eq!(
            (drops.get(), cells.in_use()),
            (2, 1),
            "the last handle drops it and frees it"
        );
        drop(second);
        assert_eq!((drops.get(), cells.in_use()), (3, 0));
    }

    /// A value made in a place its maker holds is named by every clone of its handle and dropped
    /// once, when the last goes, with the place left where it was: the cell is the maker's and
    /// nothing is given back. Turned red by a cell made in place that drops its value early or
    /// twice, or that gives its place to the heap (a block of the stack given back faults).
    #[test]
    fn a_value_in_a_place_lives_while_a_handle_does_and_gives_nothing_back() {
        #[repr(C, align(16))]
        struct Place([u8; 64]);
        assert!(
            CellRc::<Counted>::cell_bytes_of() <= 64,
            "CONTROL: the place holds the cell"
        );
        let mut place = Place([0; 64]);
        let at = NonNull::from(&mut place).cast::<u8>();
        let drops = Rc::new(Cell::new(0));
        // SAFETY: the place is aligned to sixteen, holds the cell's bytes and outlives every
        // handle made on it below.
        let first = unsafe { CellRc::<Counted>::in_place(at, Counted(drops.clone())) };
        assert_eq!(
            CellRc::as_ptr(&first).cast::<u8>(),
            at.as_ptr()
                .wrapping_add(value_at(Slot::<Counted>::PLACE))
                .cast_const(),
            "the value lies in the place, after its head"
        );
        let copy = first.clone();
        drop(first);
        assert_eq!(drops.get(), 0, "a clone keeps the value");
        drop(copy);
        assert_eq!(drops.get(), 1, "the last handle drops it once");
    }

    /// A value is placed in a cell of a table when one is lent, refused with the value handed back
    /// when the table has no cell left, and placed on the heap when no table is lent. Turned red by
    /// a lent table that is passed over for the heap, or a full one that is.
    #[test]
    fn a_value_goes_in_the_lent_table_or_on_the_heap_when_none_is_lent() {
        let cells = table(CellRc::<Counted>::cell_bytes());
        let drops = Rc::new(Cell::new(0));
        let first = CellRc::in_cells(Some(&cells), Counted(drops.clone()))
            .ok()
            .expect("a cell");
        let second = CellRc::in_cells(Some(&cells), Counted(drops.clone()))
            .ok()
            .expect("a cell");
        assert_eq!(cells.in_use(), 2, "both in the table");
        assert!(
            CellRc::in_cells(Some(&cells), Counted(drops.clone())).is_err(),
            "a full table refuses, and the heap is not asked"
        );
        let boxed = CellRc::in_cells(None, Counted(drops.clone()))
            .ok()
            .expect("the heap when no table is lent");
        assert_eq!(cells.in_use(), 2, "the heap's takes no cell");
        drop((first, second, boxed));
        assert_eq!((drops.get(), cells.in_use()), (4, 0));
    }

    /// Each source makes a cell where it says: a lent table claims of the table and refuses past
    /// it, the heap asked for none; no table lent, the heap; the heap's own source, the heap. Turned
    /// red by a source whose cells go elsewhere than it says, as a lent table passed over for the
    /// heap (`head_of` calling the heap's maker for a source that lends).
    #[test]
    fn each_source_makes_its_cells_where_it_says() {
        let cells = table(CellRc::<Counted>::cell_bytes());
        let drops = Rc::new(Cell::new(0));
        let lent = Some(cells);
        let first = CellRc::<Counted>::in_cells_of(&lent, Counted(drops.clone()))
            .ok()
            .expect("a cell");
        let second = CellRc::<Counted>::in_cells_of(&lent, Counted(drops.clone()))
            .ok()
            .expect("a cell");
        assert_eq!(cells.in_use(), 2, "both in the lent table");
        assert!(
            CellRc::<Counted>::in_cells_of(&lent, Counted(drops.clone())).is_err(),
            "a full table refuses, and the heap is not asked"
        );
        let none = CellRc::<Counted>::in_cells_of(&None::<LentByteCells>, Counted(drops.clone()))
            .ok()
            .expect("the heap when no table is lent");
        let heap = CellRc::<Counted>::in_cells_of(&HeapCells, Counted(drops.clone()))
            .ok()
            .expect("the heap's source");
        assert_eq!(cells.in_use(), 2, "the heap's cells take none of the table");
        drop((first, second, none, heap));
        assert_eq!((drops.get(), cells.in_use()), (5, 0));
    }

    /// A handle of a kind whose cells are the heap's is counted as the kind it wraps counts: a
    /// clone names the same value, the last handle drops it once, and a claim through the kind's
    /// source is a cell of the heap its value is made in. Turned red by `OnHeap` counting apart
    /// from the kind it wraps, or by its source making no cell.
    #[test]
    fn a_handle_whose_cells_are_the_heaps_counts_as_its_kind_does() {
        let drops = Rc::new(Cell::new(0));
        let source: <OnHeap<OneTask> as CountKind>::Cells = Default::default();
        let handle =
            CellRc::<Counted, OnHeap<OneTask>>::in_cells_of(&source, Counted(drops.clone()))
                .ok()
                .expect("the heap has room");
        let again = handle.clone();
        assert_eq!(
            CellRc::handles(&handle),
            2,
            "a clone counted as one task's is"
        );
        drop(handle);
        assert_eq!(drops.get(), 0, "a clone keeps the value");
        drop(again);
        assert_eq!(drops.get(), 1, "the last handle drops it once");
        let made = CellRc::<Counted, OnHeap<OneTask>>::claim_of(&source)
            .expect("a cell of the heap")
            .made(|place| place.write(Counted(drops.clone())))
            .expect("made in its cell");
        assert_eq!(made.name(), 7);
        drop(made);
        assert_eq!(drops.get(), 2);
    }

    /// A value made in a cell is made only once a cell is had for it: past the table's cells it is
    /// not made and what its maker holds is let go of, and with no table it is made on the heap.
    /// Turned red by a claim that calls a maker before its cell is had, or one kept past a refusal.
    #[test]
    fn a_value_is_made_in_its_cell_and_not_made_when_no_cell_takes_it() {
        let cells = table(CellRc::<Counted>::cell_bytes());
        let drops = Rc::new(Cell::new(0));
        fn make(
            made: &Cell<u32>,
            held: Counted,
        ) -> impl FnOnce(&mut MaybeUninit<Counted>) -> &mut Counted + '_ {
            move |place| {
                made.set(made.get().saturating_add(1));
                place.write(held)
            }
        }
        let made = Cell::new(0u32);
        let made_in = |cells: Option<&LentByteCells>, maker| {
            CellRc::<Counted>::claim(cells).and_then(|cell| cell.made(maker))
        };
        let first = made_in(Some(&cells), make(&made, Counted(drops.clone()))).expect("a cell");
        let second = made_in(Some(&cells), make(&made, Counted(drops.clone()))).expect("a cell");
        assert_eq!((made.get(), cells.in_use()), (2, 2));
        let refused = made_in(Some(&cells), make(&made, Counted(drops.clone())));
        assert!(refused.is_none(), "past the table's cells");
        assert_eq!(
            (made.get(), drops.get()),
            (2, 1),
            "the refused value was never made, and what its maker held is dropped"
        );
        let boxed = made_in(None, make(&made, Counted(drops.clone()))).expect("the heap");
        assert_eq!(
            (made.get(), cells.in_use()),
            (3, 2),
            "the heap's takes no cell"
        );
        assert_eq!(first.name(), 7);
        drop((first, second, boxed));
        assert_eq!((drops.get(), cells.in_use()), (4, 0));
    }

    /// A value is made in the place its handle names: the place its maker is handed, and lends
    /// back, is the value's. Turned red by a cell that hands its maker a place of a frame and
    /// moves what was written there into the cell.
    #[test]
    fn a_value_is_made_where_its_handle_names_it() {
        let cells = table(CellRc::<Counted>::cell_bytes());
        let drops = Rc::new(Cell::new(0));
        let mut handed: *const Counted = core::ptr::null();
        let made = CellRc::claim(Some(&cells))
            .expect("a cell")
            .made(|place| {
                handed = place.as_ptr();
                place.write(Counted(drops.clone()))
            })
            .expect("made in its cell");
        assert!(
            core::ptr::eq(handed, &*made),
            "made where its handle names it"
        );
        drop(made);
        assert_eq!((drops.get(), cells.in_use()), (1, 0));
    }

    /// A maker that lends back a place other than the one it was handed has not written its cell:
    /// it is refused, its cell given back, and nothing in the cell is dropped. Turned red by a cell
    /// that takes the maker's word for it.
    #[test]
    fn a_maker_that_lends_back_another_place_is_refused_and_its_cell_given_back() {
        let cells = table(CellRc::<Counted>::cell_bytes());
        let drops = Rc::new(Cell::new(0));
        let elsewhere: *mut Counted = Box::into_raw(Box::new(Counted(drops.clone())));
        // SAFETY: the box is this test's alone until it is taken back below, and nothing else
        // reaches it while the maker lends it.
        let refused = CellRc::claim(Some(&cells))
            .expect("a cell")
            .made(|_place| unsafe { &mut *elsewhere });
        assert!(refused.is_none(), "a value not written in its cell");
        assert_eq!(
            (drops.get(), cells.in_use()),
            (0, 0),
            "the cell is given back and nothing is dropped"
        );
        // SAFETY: the box came from `Box::into_raw` above, and nothing holds it now.
        drop(unsafe { Box::from_raw(elsewhere) });
        assert_eq!(drops.get(), 1);
    }

    /// A cell claimed and let go of before anything is made in it goes back to its table, and a
    /// table claimed full refuses one more. Turned red by a claim that keeps its cell when it is
    /// let go of unwritten.
    #[test]
    fn a_claim_let_go_of_unwritten_gives_its_cell_back() {
        let cells = table(CellRc::<Counted>::cell_bytes());
        let first = CellRc::<Counted>::claim(Some(&cells)).expect("a cell");
        let second = CellRc::<Counted>::claim(Some(&cells)).expect("a cell");
        assert_eq!(cells.in_use(), 2);
        assert!(
            CellRc::<Counted>::claim(Some(&cells)).is_none(),
            "past the table's cells"
        );
        drop(first);
        assert_eq!(cells.in_use(), 1, "the unwritten claim went back");
        drop(second);
        assert_eq!(cells.in_use(), 0);
    }

    /// A value larger than a cell is refused, with the value handed back, and takes no cell.
    #[test]
    fn a_value_larger_than_a_cell_is_refused() {
        let cells = table(ARENA_ALIGN);
        assert!(!CellRc::<[u64; 4]>::fits(ARENA_ALIGN));
        assert!(CellRc::place(&cells, [7u64; 4]).is_err());
        assert_eq!(cells.in_use(), 0);
    }

    /// A value lent no table whose cell the heap refuses is handed back and a claim of such a
    /// cell is none: the refusal is the caller's to answer, and the program goes on. Turned red by a heap cell that ends the program when the heap refuses it.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_cell_the_heap_refuses_hands_its_value_back() {
        let drops = Rc::new(Cell::new(0));
        let (one, claimed) = crate::table_tests::refused(|| {
            (
                CellRc::in_cells(None, Counted(drops.clone())),
                CellRc::<Counted>::claim(None).is_some(),
            )
        });
        let one = one.err().expect("the value handed back");
        assert_eq!((claimed, drops.get()), (false, 0));
        drop(one);
        assert_eq!(
            drops.get(),
            1,
            "the value is the caller's again, dropped once"
        );
        let placed = CellRc::in_cells(None, Counted(drops.clone()))
            .ok()
            .expect("a cell of the heap once it gives one");
        assert_eq!(placed.name(), 7);
    }

    /// A handle seen as a trait object names the same value, and its last handle drops the value
    /// as what it was placed as, from a table's cell or from the heap.
    #[test]
    fn a_handle_seen_as_a_trait_object_drops_its_value_once() {
        let cells = table(CellRc::<Counted>::cell_bytes());
        let drops = Rc::new(Cell::new(0));
        let placed = CellRc::place(&cells, Counted(drops.clone()))
            .ok()
            .expect("a cell");
        let boxed = CellRc::try_boxed(Counted(drops.clone())).expect("the heap has room");
        for handle in [placed, boxed] {
            // SAFETY: the closure is the unsizing coercion of the pointer it is handed.
            let named: CellRc<dyn Named> =
                unsafe { handle.unsize(|value| -> NonNull<dyn Named> { value }) };
            let again = named.clone();
            assert_eq!(again.name(), 7);
            drop(named);
            drop(again);
        }
        assert_eq!(drops.get(), 2, "each value dropped once");
        assert_eq!(cells.in_use(), 0, "and the table's cell given back");
    }

    /// A heap that refuses a cell of its own answers `None` and lets the value go, and the
    /// program goes on; a sink and a pump share the answer. Turned red by `try_boxed` making its
    /// cell with a maker that ends the program on a refused heap, or keeping the value past the
    /// refusal.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_cell_the_heap_refuses_is_none_and_lets_its_value_go() {
        let drops = Rc::new(Cell::new(0));
        let refused =
            crate::table_tests::refused(|| CellRc::try_boxed(Counted(drops.clone())).is_none());
        assert!(refused, "a refused heap makes no cell");
        assert_eq!(drops.get(), 1, "the value is let go of");
        let kept = CellRc::try_boxed(Counted(drops.clone())).expect("the heap has room");
        drop(kept);
        assert_eq!(
            drops.get(),
            2,
            "a heap with room holds the value until its last handle"
        );
    }

    /// One cell seen through two trait objects, as a link is by the session's actions and by its
    /// loop: the value lives while either view does and is dropped once, by whichever view goes
    /// last, and the cell is given back then, to its table or to the heap. Turned red by a last
    /// handle that does not drop the value through its view, or that keeps the cell.
    #[test]
    fn the_last_of_two_views_drops_the_value_once_and_gives_the_cell_back() {
        let cells = table(CellRc::<Counted>::cell_bytes());
        let drops = Rc::new(Cell::new(0));
        for named_goes_first in [true, false] {
            for lent in [Some(&cells), None] {
                let handle = CellRc::in_cells(lent, Counted(drops.clone()))
                    .ok()
                    .expect("a cell, or the heap");
                let before = drops.get();
                // SAFETY: each closure is the unsizing coercion of the pointer it is handed.
                let named: CellRc<dyn Named> = unsafe {
                    handle
                        .clone()
                        .unsize(|value| -> NonNull<dyn Named> { value })
                };
                // SAFETY: as above.
                let numbered: CellRc<dyn Numbered> =
                    unsafe { handle.unsize(|value| -> NonNull<dyn Numbered> { value }) };
                assert_eq!((named.name(), numbered.number()), (7, 9));
                assert_eq!(CellRc::handles(&named), 2, "two views, one count");
                if named_goes_first {
                    drop(named);
                    assert_eq!(drops.get(), before, "the other view keeps the value");
                    drop(numbered);
                } else {
                    drop(numbered);
                    assert_eq!(drops.get(), before, "the other view keeps the value");
                    drop(named);
                }
                assert_eq!(drops.get(), before + 1, "dropped once, by the last view");
                assert_eq!(cells.in_use(), 0, "the table's cell given back");
            }
        }
    }

    /// A value that asks for more alignment than a cell's head is placed on its alignment, in a
    /// table's cell and on the heap, and both are given back when its last handle goes.
    #[test]
    fn a_value_aligned_past_the_head_is_placed_on_its_alignment() {
        let cells = table(CellRc::<Wide>::cell_bytes());
        let drops = Rc::new(Cell::new(0));
        let placed = CellRc::place(&cells, Wide(Counted(drops.clone())))
            .ok()
            .expect("a cell");
        let boxed = CellRc::try_boxed(Wide(Counted(drops.clone()))).expect("the heap has room");
        for handle in [&placed, &boxed] {
            assert_eq!((CellRc::as_ptr(handle) as usize).checked_rem(16), Some(0));
            assert_eq!(handle.0.name(), 7);
        }
        assert_eq!(cells.in_use(), 1);
        drop((placed, boxed));
        assert_eq!((drops.get(), cells.in_use()), (2, 0));
    }

    /// A value aligned past the head, seen as a trait object, is dropped once by its last handle,
    /// from the place it lies at, in a table's cell and on the heap. Turned red by a head that
    /// hands its drop the place just past itself, where such a value does not lie.
    #[test]
    fn a_wide_value_seen_as_a_trait_object_is_dropped_where_it_lies() {
        let cells = table(CellRc::<Wide>::cell_bytes());
        let drops = Rc::new(Cell::new(0));
        for lent in [Some(&cells), None] {
            let handle = CellRc::in_cells(lent, Wide(Counted(drops.clone())))
                .ok()
                .expect("a cell, or the heap");
            // SAFETY: the closure is the unsizing coercion of the pointer it is handed.
            let named: CellRc<dyn Named> =
                unsafe { handle.unsize(|value| -> NonNull<dyn Named> { value }) };
            assert_eq!(named.name(), 7);
            drop(named);
        }
        assert_eq!((drops.get(), cells.in_use()), (2, 0));
    }

    /// The place a head keeps for its value is the one `repr(C)` lays the slot out with, for a
    /// value aligned as the head is and for one aligned past it, and the head with it is no larger
    /// than one with a count of a word. Turned red by a place counted otherwise, or by a head
    /// that grows every cell.
    #[test]
    fn a_heads_place_of_its_value_is_the_slots_and_costs_no_room() {
        assert_eq!(
            value_at(Slot::<Counted>::PLACE),
            core::mem::offset_of!(Slot<Counted>, value)
        );
        assert_eq!(
            value_at(Slot::<Wide>::PLACE),
            core::mem::offset_of!(Slot<Wide>, value)
        );
        // A value aligned past the head's whole size lies past padding after it.
        // Named for its layout alone, never made.
        #[allow(dead_code)]
        #[repr(align(64))]
        struct Widest(u8);
        assert_eq!(
            value_at(Slot::<Widest>::PLACE),
            core::mem::offset_of!(Slot<Widest>, value)
        );
        assert!(value_at(Slot::<Widest>::PLACE) > size_of::<CellHead>());
        assert_eq!(
            size_of::<CellHead>(),
            size_of::<(CountWord, Owner, DropWhole)>()
        );
        // A cell of a table keeps a claim of the table alone, its place the head's: no larger
        // than what a block of the heap keeps.
        assert_eq!(size_of::<Owner>(), size_of::<Layout>());
    }

    /// A value of several threads that counts its drops.
    struct DropsOnce(alloc::sync::Arc<AtomicUsize>);

    impl Drop for DropsOnce {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// A value either kind of count shares is reached by one holder at a time: a try inside a
    /// hold finds it held and does not run, and runs once the hold is let go. Turned red by a try
    /// that runs inside a hold, a second `&mut` of the value.
    #[test]
    fn a_shared_value_is_reached_by_one_holder_at_a_time() {
        fn one_at_a_time<N: CountKind>() {
            let local = N::new_local(0u32);
            N::with_local::<u32, ()>(&local, |value| {
                *value += 1;
                assert_eq!(
                    N::try_with_local::<u32, ()>(&local, |_| ()),
                    None,
                    "the value is held"
                );
            });
            assert_eq!(
                N::try_with_local::<u32, u32>(&local, |value| *value),
                Some(1)
            );
        }
        one_at_a_time::<OneTask>();
        #[cfg(target_has_atomic = "8")]
        one_at_a_time::<Atomic>();
    }

    /// Handles counted as an `Arc`'s are may cross threads, as handles counted for one task may
    /// not. Turned red by an atomic handle that is not `Send` or not `Sync`.
    #[test]
    fn an_atomic_handle_crosses_threads() {
        fn crosses<T: Send + Sync>() {}
        crosses::<CellRc<u32, Atomic>>();
        crosses::<CellRc<dyn Fn() + Send + Sync, Atomic>>();
    }

    /// The count of `handle`'s cell set to the most its word holds, its place kept.
    fn count_at_its_most<T: ?Sized>(handle: &CellRc<T>) {
        let word = &handle.head().word;
        word.store(
            !PLACE_MASK | (word.load(Ordering::Relaxed) & PLACE_MASK),
            Ordering::Relaxed,
        );
    }

    /// A count held at its most keeps its value for good: a handle let go of then does not count
    /// down, so no later handle drops the value under one the count missed. Turned red by a let go
    /// that counts down from the most.
    #[test]
    fn a_count_held_at_its_most_keeps_its_value() {
        let cells = table(CellRc::<Counted>::cell_bytes());
        let drops = Rc::new(Cell::new(0));
        let handle = CellRc::place(&cells, Counted(drops.clone()))
            .ok()
            .expect("a cell");
        let other = handle.clone();
        count_at_its_most(&handle);
        let most = CellRc::handles(&handle);
        assert_eq!(most, usize::MAX.wrapping_shr(PLACE_BITS));
        drop(handle);
        assert_eq!(
            (CellRc::handles(&other), drops.get(), other.name()),
            (most, 0, 7),
            "the count stays at its most and the value lives"
        );
        drop(other);
        assert_eq!((drops.get(), cells.in_use()), (0, 1), "kept for good");
    }

    /// A clone past the most a count holds is named in a test build. Turned red by a clone that
    /// passes the count in silence.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "a cell was held by more handles than its count holds")]
    fn a_clone_past_the_count_is_named_in_a_test_build() {
        let handle = CellRc::try_boxed(7u32).expect("the heap has room");
        count_at_its_most(&handle);
        let _ = handle.clone();
    }

    /// A clone past the most a count holds is counted, and the count stays at its most. Turned
    /// red by a clone that passes the count uncounted, or one that wraps it.
    #[cfg(not(debug_assertions))]
    #[test]
    fn a_clone_past_the_count_is_counted_and_keeps_the_count() {
        let handle = CellRc::try_boxed(7u32).expect("the heap has room");
        count_at_its_most(&handle);
        let before = held_past_count();
        let clone = handle.clone();
        assert_eq!(
            (held_past_count(), CellRc::handles(&clone)),
            (
                before.saturating_add(1),
                usize::MAX.wrapping_shr(PLACE_BITS)
            )
        );
    }

    /// A value written in place and named by a handle on a part of it: the handle names the part
    /// of the place the writer wrote, the cell keeps the whole value until the last handle on the
    /// part goes, which drops the whole and gives the cell back, and a lent table's cell takes no
    /// memory of the heap. With every cell taken the writer is not called. Turned red by a last
    /// handle that drops its part alone, by a cell given back while a handle on the part lives, or
    /// by a writer called with no cell to write in.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_handle_on_a_part_keeps_the_whole_value_written_in_place() {
        type Pair = (u32, Counted);
        fn first(whole: core::ptr::NonNull<Pair>) -> core::ptr::NonNull<u32> {
            // SAFETY: the first field of a live pair, whose place is never null.
            unsafe {
                core::ptr::NonNull::new_unchecked(core::ptr::addr_of_mut!((*whole.as_ptr()).0))
            }
        }
        let cells = table(CellRc::<Pair>::cell_bytes());
        let drops = Rc::new(Cell::new(0));
        let mut written = core::ptr::null_mut::<Pair>();
        let counted = Counted(drops.clone());
        let (placed, made) = crate::table_tests::allocations(|| {
            // SAFETY: the writer writes a whole pair, and the part is its first field.
            unsafe {
                CellRc::<Pair>::part_in_of(
                    &Some(cells),
                    |at: *mut Pair| {
                        at.write((7, counted));
                        written = at;
                    },
                    first,
                )
            }
        });
        let part = placed.expect("a cell");
        assert_eq!(
            made, 0,
            "a value written in a lent table takes no memory of the heap"
        );
        assert_eq!(
            CellRc::as_ptr(&part),
            // SAFETY: the place the writer wrote, which the cell still holds.
            unsafe { core::ptr::addr_of!((*written).0) },
            "the handle names the part of the place the writer wrote"
        );
        let other = part.clone();
        drop(part);
        assert_eq!(
            (*other, drops.get(), cells.in_use()),
            (7, 0, 1),
            "a handle on the part keeps the whole value and its cell"
        );
        drop(other);
        assert_eq!(
            (drops.get(), cells.in_use()),
            (1, 0),
            "the last handle drops the whole value and gives the cell back"
        );
        let take = |value: u32| {
            let counted = Counted(drops.clone());
            // SAFETY: as above.
            unsafe {
                CellRc::<Pair>::part_in_of(
                    &Some(cells),
                    |at: *mut Pair| at.write((value, counted)),
                    first,
                )
            }
        };
        let both = (take(8), take(9));
        let mut called = false;
        // SAFETY: as above.
        let refused = unsafe {
            CellRc::<Pair>::part_in_of(
                &Some(cells),
                |at: *mut Pair| {
                    called = true;
                    at.write((10, Counted(drops.clone())));
                },
                first,
            )
        };
        assert!(
            refused.is_none() && !called,
            "no cell left, the writer is not called"
        );
        assert_eq!(
            (both.0.map(|part| *part), both.1.map(|part| *part)),
            (Some(8), Some(9))
        );
        assert_eq!(
            (drops.get(), cells.in_use()),
            (3, 0),
            "each value written is dropped once, and the refused writer wrote none"
        );
    }

    /// The parts of a face in the tests below: two handles on one value.
    #[cfg(target_has_atomic = "8")]
    #[cfg_attr(
        not(feature = "model"),
        expect(dead_code, reason = "only a search of the threads reads the handles")
    )]
    struct Parts {
        first: CellRc<DropsOnce, OneFace>,
        second: CellRc<DropsOnce, OneFace>,
    }

    // SAFETY: the parts are two handles on one cell, which no other value holds, and nothing
    // bound to a thread.
    #[cfg(target_has_atomic = "8")]
    unsafe impl FaceParts for Parts {}

    /// A handle counted for one face does not cross threads alone: only the face's parts, whole,
    /// do. Turned red, at build, by a `Send` handle of one face (the call below is then
    /// ambiguous).
    #[cfg(target_has_atomic = "8")]
    #[test]
    fn a_faces_handle_crosses_threads_only_with_the_parts_it_is_held_in() {
        trait AmbiguousIfSend<A> {
            fn some_item() {}
        }
        impl<T: ?Sized> AmbiguousIfSend<()> for T {}
        impl<T: ?Sized + Send> AmbiguousIfSend<u8> for T {}
        <CellRc<u32, OneFace> as AmbiguousIfSend<_>>::some_item();
    }

    /// A source of the lent table alone makes no cell while no table is lent, where a source of
    /// the table or the heap makes one of the heap, and claims a cell of the table once one is.
    /// Turned red by a lent source that falls back on the heap (`CellOrigin::Table` made as
    /// `TableOrHeap` in `head_of`), or one that does not claim of the table it holds.
    #[test]
    fn a_lent_source_makes_no_cell_of_the_heap() {
        let unlent = LentCells::<Cell<bool>>::default();
        assert!(matches!(
            CellRc::<u32, OnLent<OneTask>>::in_cells_of(&unlent, 7),
            Err(7)
        ));
        let none: Option<LentByteCells<Cell<bool>>> = None;
        let heap = CellRc::<u32, OneTask>::in_cells_of(&none, 7)
            .expect("CONTROL: a source of the table or the heap makes a cell of the heap");
        assert_eq!(*heap, 7);
        let cells = table_of::<Cell<bool>>(CellRc::<u32>::cell_bytes());
        let lent = LentCells::from(Some(cells));
        let Ok(claimed) = CellRc::<u32, OnLent<OneTask>>::in_cells_of(&lent, 9) else {
            panic!("a free cell of the table");
        };
        assert_eq!(*claimed, 9);
        assert_eq!(cells.in_use(), 1, "claimed of the table");
        drop(claimed);
        assert_eq!(cells.in_use(), 0, "the cell is back in the table");
    }

    /// A claim that made no cell is refused for want of memory where the cell was to be a block of
    /// the heap, and as one past a table's cells where it was to be a table's, lent or not, so the
    /// open dials no more an endpoint the heap had no room for and dials again one whose table
    /// had no cell free. Turned red by `claim_refused` reading a table's source as the heap's, or
    /// the heap's as a table's, or by `try_claim_of` refusing a claim that made a cell.
    #[test]
    fn a_claim_that_made_no_cell_is_refused_by_where_the_cell_was_to_come_from() {
        let none: Option<LentByteCells<Cell<bool>>> = None;
        assert_eq!(
            claim_refused::<Cell<bool>, _>(&HeapCells),
            LinkOpenError::NoMemory
        );
        assert_eq!(claim_refused(&none), LinkOpenError::NoMemory);
        let cells = table_of::<Cell<bool>>(CellRc::<u32>::cell_bytes());
        assert_eq!(claim_refused(&Some(cells)), LinkOpenError::Exhausted);
        assert_eq!(
            claim_refused(&LentCells::<Cell<bool>>::default()),
            LinkOpenError::Exhausted
        );
        let lent = LentCells::from(Some(cells));
        assert_eq!(claim_refused(&lent), LinkOpenError::Exhausted);

        let first = CellRc::<u32, OnLent<OneTask>>::try_claim_of(&lent);
        let second = CellRc::<u32, OnLent<OneTask>>::try_claim_of(&lent);
        assert!(
            first.is_ok() && second.is_ok(),
            "CONTROL: the table's two cells"
        );
        assert!(matches!(
            CellRc::<u32, OnLent<OneTask>>::try_claim_of(&lent),
            Err(LinkOpenError::Exhausted)
        ));
        drop((first, second));
        assert_eq!(cells.in_use(), 0, "a claim let go of unwritten goes back");
        assert!(matches!(
            CellRc::<u32, OnLent<OneTask>>::try_claim_of(&LentCells::<Cell<bool>>::default()),
            Err(LinkOpenError::Exhausted)
        ));
    }

    /// Only a kind whose links stand in the tables a session lent alone, cells and buffers, meets
    /// no want of memory; a kind that takes either of the heap, always or while no table is lent,
    /// may. Turned red by `CountKind::MEMORY_REFUSES` reading a table's cells as the heap's, or
    /// by `LentBuffers` or a heap's source answering the other's `FROM_HEAP`.
    #[test]
    fn only_a_kind_of_lent_tables_alone_meets_no_want_of_memory() {
        fn refuses<N: CountKind>() -> bool {
            N::MEMORY_REFUSES
        }
        assert!(!refuses::<OnLent<OneTask>>());
        assert!(refuses::<OnHeap<OneTask>>());
        assert!(
            refuses::<OneTask>(),
            "cells of the heap while no table is lent"
        );
    }

    /// The two halves one maker writes lie each in a cell of its own on the heap, where the maker
    /// wrote them, and each handle names its own half and drops it once. Turned red by a half
    /// written anywhere but its cell, or by handles that name each other's half.
    #[test]
    fn two_halves_are_written_in_the_cells_their_handles_name() {
        let drops = Rc::new(Cell::new(0));
        let mut places: (*const Counted, *const u64) = (core::ptr::null(), core::ptr::null());
        // SAFETY: the maker writes a whole value at each place it is handed.
        let made = unsafe {
            <CountedHalves<OneTask> as HeapHalves>::both_written::<Counted, u64>(|one, other| {
                places = (one.cast_const(), other.cast_const());
                one.write(Counted(drops.clone()));
                other.write(0x5eed);
            })
        };
        let (one, other) = made.expect("the heap has room");
        assert!(
            core::ptr::eq(&*one, places.0),
            "the first half where it was written"
        );
        assert!(
            core::ptr::eq(&*other, places.1),
            "the second half where it was written"
        );
        assert_eq!((one.name(), *other), (7, 0x5eed));
        drop(other);
        assert_eq!(drops.get(), 0, "the second handle drops its own half");
        drop(one);
        assert_eq!(drops.get(), 1, "the first handle dropped its half once");
    }

    /// A heap with no room for the halves' cells has neither half written: the maker is not
    /// called and nothing is handed back. Turned red by a maker called before both cells are had.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn halves_the_heap_has_no_room_for_are_not_written() {
        let mut wrote = false;
        let made = crate::table_tests::refused(|| {
            // SAFETY: the maker writes a whole value at each place it is handed.
            unsafe {
                <CountedHalves<OneTask> as HeapHalves>::both_written::<u32, u64>(|one, other| {
                    wrote = true;
                    one.write(1);
                    other.write(2);
                })
            }
        });
        assert!(made.is_none(), "refused");
        assert!(!wrote, "the maker is not called");
        // SAFETY: as above.
        let made = unsafe {
            <CountedHalves<OneTask> as HeapHalves>::both_written::<u32, u64>(|one, other| {
                one.write(1);
                other.write(2);
            })
        };
        let (one, other) = made.expect("CONTROL: a heap with room makes both cells");
        assert_eq!((*one, *other), (1, 2));
    }

    /// The handles of several threads, every schedule of them run by the model checker.
    #[cfg(feature = "model")]
    mod searches {
        use super::*;
        use wz_host_sync::model::{check, scope};

        /// Clones of one atomic handle made and let go of on two threads at once keep one count:
        /// the value is dropped once, by the last handle, and not before. Turned red by a count
        /// changed with a load and a store, which loses a clone or a let go when two threads race.
        #[test]
        fn atomic_handles_let_go_on_several_threads_drop_the_value_once() {
            check(|| {
                let drops = alloc::sync::Arc::new(AtomicUsize::new(0));
                let handle = CellRc::<_, Atomic>::try_on_heap(DropsOnce(drops.clone()))
                    .expect("the heap has room");
                scope(|threads| {
                    for _ in 0..2 {
                        let mine = handle.clone();
                        threads.spawn(move || {
                            drop(mine.clone());
                            drop(mine);
                        });
                    }
                });
                assert_eq!(drops.load(Ordering::SeqCst), 0, "one handle is left");
                assert_eq!(CellRc::handles(&handle), 1);
                drop(handle);
                assert_eq!(
                    drops.load(Ordering::SeqCst),
                    1,
                    "the last handle dropped it once"
                );
            });
        }

        /// A handle counted as an `Arc`'s is, placed in a table of atomic flags, keeps its cell while
        /// a clone does, and the last handle, let go of on another thread than the one that placed it,
        /// drops the value once and gives the cell back to the table. Turned red by an atomic handle
        /// refused a table's cell, or a last let go that does not clear the cell's flag.
        #[test]
        fn an_atomic_handle_in_a_table_gives_its_cell_back_on_another_thread() {
            check(|| {
                let cells = table_of::<AtomicBool>(CellRc::<DropsOnce>::cell_bytes());
                let drops = alloc::sync::Arc::new(AtomicUsize::new(0));
                let Ok(handle) = CellRc::<DropsOnce, Atomic>::in_cells_of(
                    &Some(cells),
                    DropsOnce(drops.clone()),
                ) else {
                    panic!("a free cell of the table");
                };
                assert_eq!(cells.in_use(), 1);
                let theirs = handle.clone();
                scope(|threads| {
                    threads.spawn(move || drop(theirs));
                });
                assert_eq!(cells.in_use(), 1, "a handle is left");
                assert_eq!(drops.load(Ordering::SeqCst), 0);
                scope(|threads| {
                    threads.spawn(move || drop(handle));
                });
                assert_eq!(drops.load(Ordering::SeqCst), 1, "dropped once");
                assert_eq!(cells.in_use(), 0, "the cell is back in the table");
            });
        }

        /// The parts of a face moved to another thread whole, as its place moves them.
        struct Whole(Parts);

        // SAFETY: the parts' two handles are the only ones on their cell (`FaceParts`), and the
        // test reaches them on one thread at a time.
        unsafe impl Send for Whole {}

        /// Parts placed in a table of atomic flags move to another thread whole: a clone made
        /// there counts with the parts' handles and goes with its borrow, and the last handle, let
        /// go of on that thread, drops the value once and gives the cell back to the table. Turned
        /// red by a handle of the parts that outlives them, or a last let go that does not clear
        /// the cell's flag.
        #[test]
        fn a_faces_parts_move_whole_and_their_handles_stay_in_them() {
            check(|| {
                let cells = table_of::<AtomicBool>(CellRc::<DropsOnce>::cell_bytes());
                let drops = alloc::sync::Arc::new(AtomicUsize::new(0));
                let Ok(first) = CellRc::<DropsOnce, OneFace>::in_cells_of(
                    &Some(cells),
                    DropsOnce(drops.clone()),
                ) else {
                    panic!("a free cell of the table");
                };
                let second = first.clone();
                let held = Whole(Parts { first, second });
                assert_eq!(CellRc::handles(&held.0.first), 2);
                assert_eq!(cells.in_use(), 1);
                scope(|threads| {
                    threads.spawn(move || {
                        let counted = {
                            let third = held.0.first.clone();
                            CellRc::handles(&third)
                        };
                        assert_eq!(
                            counted, 3,
                            "a clone made there counts with the parts' handles"
                        );
                        assert_eq!(
                            CellRc::handles(&held.0.second),
                            2,
                            "and went with its borrow"
                        );
                        drop(held);
                    });
                });
                assert_eq!(
                    drops.load(Ordering::SeqCst),
                    1,
                    "dropped once, on the other thread"
                );
                assert_eq!(cells.in_use(), 0, "the cell is back in the table");
            });
        }
    }
}
