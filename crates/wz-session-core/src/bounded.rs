// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Capacity-generic backing seams (`BoundedVec<T, N, P>` +
//! `BoundedString<N, P>`) for the application-layer registries and the
//! owned-output value modules.
//!
//! ARCHITECTURE.md §2.4 mandates `static-first, dynamic-opt-in`: one
//! registry implementation that backs onto a heap-free bounded buffer
//! on MCU (`platform.class = mcu`, the no-heap permanent constraint
//! §2.3) and onto an unbounded `alloc::Vec` on AP (a general-purpose
//! machine with none of those constraints, §2.3 note). This module is
//! that seam: registry logic is written once against `BoundedVec`, and
//! only the storage backing swaps.
//!
//! # The storage policy
//!
//! The backing is a type parameter, a [`Storage`] policy, not a feature
//! that selects code, so heap or no heap is the instantiation and the algorithm exists once.
//! There are five policies, because "an allocator is linked", "the declared capacities are
//! hard", "the capacities are known when the session opens", "the build lays the session out" and
//! "a table takes its memory at its first value" are different facts about a build; when a table
//! takes its memory is stated by each policy ([`Taken`]):
//!
//! - `Heap` (needs `alloc`) -- backed by `alloc::vec::Vec<T>` and
//!   `alloc::string::String`. [`push`](crate::bounded::BoundedVec::push) refuses only
//!   when the heap has no room for the row, which it asks for, so a full heap is answered as
//!   a full table is and never ends the program; the declared capacity `N` is advisory (AP is
//!   the dynamic-opt-in side and may exceed it).
//! - [`Static`] -- backed by `heapless::Vec<T, N>` and
//!   `heapless::String<N>`. [`push`](crate::bounded::BoundedVec::push) returns
//!   [`CapacityFull`] when the declared
//!   capacity `N` is full. There is no silent drop: the caller decides what to
//!   do with the rejected value, mirroring zenoh-pico's table-full reject (and
//!   the §2.1 build-time-enforced bounded declared-subscription table).
//! - [`Lent`] -- backed by a span of an [`Arena`],
//!   the memory a session reserved when it opened, as many rows as the limit the open resolved,
//!   with `N` as their ceiling. [`push`](crate::bounded::BoundedVec::push) refuses past those
//!   rows as [`Static`] refuses past `N`. A C library whose limits come
//!   from its configuration document sizes its tables when a session opens, and allocates
//!   nothing after (`docs/c-abi-no-heap-pools.md`, section 2).
//! - [`Region`] -- a struct the build lays out, every table and row of it empty as the
//!   allocator's zeroed bytes ([`ZeroEmpty`]), each table lent its rows by its set's handle for
//!   each operation ([`SetHandle`]); a [`BoundedVec`] of it holds no row ([`NoRows`]).
//! - `OnUse` (needs `alloc`) -- a sequence of a stated count, its rows taken from the allocator at
//!   its first value, all of its count at once, and never moved after (`FirstUse`). A sequence
//!   never used takes nothing. No session's tables are of it.
//!
//! A container names its policy as its last parameter and defaults it to
//! [`Profile`], the policy this build's features choose (`alloc` on and
//! `bounded-heapless` off selects `Heap`; `alloc` off, or
//! `bounded-heapless` on, selects [`Static`]). Every existing
//! `BoundedVec<T, N>` is therefore the
//! build's profile and reads as before. No build's profile is [`Lent`]: a
//! lent table is made by the arena that lends it its rows, never by `Default`. A test that wants BOTH policies in one
//! build writes the algorithm once, generic over `P: Storage`, and runs it on
//! each (see the tests at the end of this file).
//!
//! `bounded-heapless` is what lets an MCU build keep `alloc` for the rest of the
//! session machinery and still get every [`crate::caps`] limit as a hard bound.
//! [`ENFORCES_CAPACITY`] states which policy the profile is,
//! for a consumer that must refuse to build on the wrong one.
//!
//! The fallible-push signature is identical on both policies, so the caller
//! writes one capacity-aware code path; the `Heap` build's `Ok(())` arm
//! is simply never taken on the failure side. `N` is the deploy-declared capacity.

use core::cell::Cell;
use core::fmt;
use core::marker::PhantomData;
use core::mem::MaybeUninit;
use core::ops::{Deref, DerefMut};
use core::ptr::NonNull;

use crate::byte_cells::{self, CellFlag, CountedByteCells, LentByteCells, CELL_HEAD};

#[cfg(feature = "alloc")]
use alloc::string::String;
#[cfg(feature = "alloc")]
use alloc::vec::Vec;

mod placed_rows;
pub use placed_rows::PlacedRows;
mod placed_text;
pub use placed_text::{PlacedBytes, PlacedText};

/// `N`, read as data: the room of a table whose storage the build sized `N`, loaded from memory
/// where the code that reads it runs, so that code is one body whatever `N` is (R4800: a
/// capacity is data, not code). A volatile read of the constant: the compiler neither folds it into
/// an instruction (a compare's immediate, whose encoding grows past 127) nor proves a bound of it
/// (a walk unrolled, or dropped, for a table of one), which a plain `N` lets it do. It costs one
/// load where a plain `N` costs an immediate.
#[inline(always)]
pub fn room<const N: usize>() -> usize {
    // SAFETY: a read of a `usize` in its place, aligned and valid: the constant `N`, promoted.
    unsafe { core::ptr::read_volatile(&N) }
}

/// The rows of `array`, as a slice whose length is its room read as data ([`room`]): what a walk
/// of a fixed array goes through, so the walk compiles to one body over a slice whatever `N` is,
/// where one over the array would compile once per width.
#[inline(always)]
pub fn rows_of<T, const N: usize>(array: &[T; N]) -> &[T] {
    // SAFETY: `room::<N>()` is `N`, the array's length, and the slice borrows the array shared.
    unsafe { core::slice::from_raw_parts(array.as_ptr(), room::<N>()) }
}

/// [`rows_of`], to change.
#[inline(always)]
pub fn rows_of_mut<T, const N: usize>(array: &mut [T; N]) -> &mut [T] {
    // SAFETY: as `rows_of`'s; the slice borrows the array exclusively.
    unsafe { core::slice::from_raw_parts_mut(array.as_mut_ptr(), room::<N>()) }
}

/// The `N` bytes of `place`, each made `0`, as a slice whose length is its room read as data
/// ([`room`]): a room on a caller's frame, whose zeroes an array of zeroes would have laid out as
/// one store for each few bytes of `N`.
#[inline(always)]
pub fn zeroed_room<const N: usize>(place: &mut MaybeUninit<[u8; N]>) -> &mut [u8] {
    let bytes = place.as_mut_ptr().cast::<u8>();
    // SAFETY: `room::<N>()` is `N`, the bytes `place` has, which the slice borrows exclusively and
    // which are written here before it is made.
    unsafe {
        bytes.write_bytes(0, room::<N>());
        core::slice::from_raw_parts_mut(bytes, room::<N>())
    }
}

/// Whether this build's [`Profile`] is the FIXED policy, on which every push past
/// the declared capacity `N` is refused. `false` means the `Heap` policy, on
/// which `N` is advisory and no push fails.
///
/// For a consumer whose code relies on one of the two: an AP crate whose tables
/// must not be held to an MCU image's capacities asserts `!ENFORCES_CAPACITY`
/// at compile time, so a build graph that unifies `bounded-heapless` into it
/// fails to build. No registration relies on it to be infallible: a table held
/// to a stated quota refuses on either backing, and every registration returns
/// that refusal.
pub const ENFORCES_CAPACITY: bool = <Profile as Storage>::ENFORCES_CAPACITY;

// The keyexpr matcher refuses a key deeper than its fixed bound on the backing this profile
// chooses, from the same two features, which this crate forwards to it.
const _: () = assert!(
    crate::keyexpr_match::REFUSES_DEEP_KEYS == ENFORCES_CAPACITY,
    "the keyexpr matcher's backing is not the storage profile's"
);

/// Error returned by [`BoundedVec::push`] when the fixed backing has
/// reached its declared capacity `N`. Carries the rejected value back
/// to the caller so it can be recovered, retried, or logged -- never
/// silently dropped.
pub struct CapacityFull<T>(pub T);

impl<T> fmt::Debug for CapacityFull<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The rejected value `T` is not required to be `Debug`, so the
        // formatter stays value-agnostic.
        f.write_str("CapacityFull")
    }
}

impl<T> fmt::Display for CapacityFull<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bounded collection at declared capacity")
    }
}

impl<T> core::error::Error for CapacityFull<T> {}

/// An integer a row keeps a key's length in ([`Storage::KeyLen`]).
pub trait KeyLength: Copy + core::fmt::Debug + 'static {
    /// The length of no bytes.
    const ZERO: Self;

    /// `len` in this integer, `None` past what it holds.
    fn of(len: usize) -> Option<Self>;

    /// The length.
    fn get(self) -> usize;
}

impl KeyLength for u16 {
    const ZERO: Self = 0;

    fn of(len: usize) -> Option<Self> {
        u16::try_from(len).ok()
    }

    fn get(self) -> usize {
        usize::from(self)
    }
}

impl KeyLength for u32 {
    const ZERO: Self = 0;

    fn of(len: usize) -> Option<Self> {
        u32::try_from(len).ok()
    }

    fn get(self) -> usize {
        // No target this crate builds for has a `usize` narrower than 32 bits.
        self as usize
    }
}

/// Whether the policies that may keep a delivery plan in each row of a peer's alias keep one
/// ([`Storage::PlanPresence`]): where the build carries the receive key plans (`rx-key-plans`), off
/// by default, a peer's message on a key it declared reaches the rows its key's plan names; else
/// every message walks the rows, its key matched against each, and no plan takes a byte.
#[cfg(feature = "rx-key-plans")]
pub(crate) type KeyPlans = crate::session_tables::Present;
#[cfg(not(feature = "rx-key-plans"))]
pub(crate) type KeyPlans = crate::session_tables::Absent;

/// How a container holds its elements: the storage policy, a type parameter of
/// the session shell rather than a feature. Implemented by `Heap` and
/// [`Static`]; a container is generic over it and the algorithm around the
/// container is written once.
///
/// A policy is a tag of types, never a borrow: `'static`, so a borrow of a table of any policy
/// is well formed for every lifetime the borrow is named by, and a signature generic over a policy
/// and a lifetime asks nothing more of the policy.
pub trait Storage: 'static {
    /// Whether a push past the declared capacity is refused (`true`) or the
    /// backing grows past it (`false`).
    const ENFORCES_CAPACITY: bool;

    /// Whether a table of this policy has rows only where its maker lent it some from an
    /// arena (`true`), so a sequence a table makes for itself by `Default` has none. Where a row
    /// lies is [`Self::ROWS_STAY_APART`]'s question, and when its memory is taken [`Self::TAKEN`]'s.
    const LENT_AT_OPEN: bool;

    /// Whether every table of this policy keeps its rows apart from itself, behind a pointer, where
    /// none moves while it stands: what a reader of a row where it lies, with the tables let go (a
    /// callback's call on another thread), needs of the policy, since no `&mut` of a table reaches
    /// such a row. The lent, the region and the on-use policies keep them so; the static policy
    /// keeps its rows inline in the table, and the growable one's sequences move theirs as they grow.
    const ROWS_STAY_APART: bool;

    /// Whether a table of what a peer writes keeps its rows in itself, a fixed count of them, so no
    /// pool of the session's counts what all its peers hold: such tables are held to the session's
    /// bound of a kind beside the peer's own (`PeerTables::limit_to`). The growable policy's rows
    /// are as many as the allocator grants, and the lent one's lie in the session's pools with
    /// `peer-row-pools`.
    const PEER_ROWS_INLINE: bool;

    /// When a table of this policy takes the memory its rows lie in ([`Taken`]).
    const TAKEN: Taken;

    /// The policy of a working buffer an algorithm over a table of this policy keeps while it
    /// runs (a key's chunks while it is canonized): this policy where it can make one for itself,
    /// the static policy, on the stack, where its rows are only ever lent.
    type Scratch: SeqsGrow;

    /// The element sequence of a [`BoundedVec<T, N, Self>`].
    type Seq<T, const N: usize>: SeqBacking<T>;

    /// Run `body` where the policy's sequences hold values ([`SeqsGrow`]), answering what it does,
    /// or hand it back unrun where they hold none (the region policy's, [`NoRows`]).
    fn when_grows<B: GrowsWith<Self>>(body: B) -> Result<B::Out, B>
    where
        Self: Sized;

    /// The two columns of a [`SlotMap`](crate::slot_map::SlotMap) of this policy, of at most `N`
    /// rows of `T`, in which a row stays where it was put while it stands: the policy's own
    /// sequences ([`OwnSlots`](crate::slot_map::OwnSlots)), the rows' one in chunks that are only
    /// ever added on the growable policy (`Chunked`, or a column no value has in a build that
    /// refuses that policy's tables, `heap-tables-refused`); on the lent and the region policies
    /// the count of slots made and the span they lie in, each its metadata and its row
    /// ([`SpanSlots`](crate::slot_map::SpanSlots)), whose rows the table's set lends it for each
    /// operation ([`Self::Lend`]).
    type SlotColumns<C: crate::slot_map::SlotCell, const N: usize>: crate::slot_map::SlotColumns<
        C,
        Lend = Self::Lend<crate::slot_map::CellRows<C, N>>,
        Layout = Self::Layout,
    >;

    /// How the rows of this policy's slot maps lie: each past its slot's metadata
    /// ([`InSlot`](crate::slot_map::InSlot): the lent and the region policies'), one place they
    /// follow one another from ([`Flat`](crate::slot_map::Flat)), or pages listed by their places
    /// (`slot_map::Paged`: the growable policy's chunks). One for every table of the policy, so a
    /// lend of any of them is read by the bodies of that layout.
    type Layout: crate::slot_map::RowLayout;

    /// The column of a list of at most `N` rows of `T` that a set of tables holds
    /// ([`VecColumn`]): the policy's own sequence where the list keeps its rows itself, and on the
    /// lent and the region policies the count of the rows that hold a value and the span of its
    /// rows ([`SpanVec`]), whose rows the list's set lends it for each operation ([`Self::Lend`]).
    type VecColumn<T, const N: usize>: VecColumn<T, Lend = Self::Lend<VecRows<T, N>>>;

    /// What a table set of this policy lends a table of it its rows by for one operation, `R` the
    /// rows the set's tables are lent: nothing where each table keeps its rows itself, and on the
    /// lent and the region policies the handle of the memory the set's rows lie in ([`SetHandle`]),
    /// so no pointer a table holds and no reference to the set reaches a row. All zero bytes are a
    /// set lent no rows.
    type Lend<R>: Copy + Default + ZeroEmpty;

    /// Whether a table set of this policy lends its tables their rows ([`Self::Lend`]) rather than
    /// each table keeping where its own lie: the lent and the region policies', whose open writes
    /// each set's handle and each column's span and no table.
    const ROWS_LENT_BY_SET: bool;

    /// What the set that lends `at` lends its table of rows `S`, the table `offset` bytes into the
    /// set's rows `R`: on the lent and the region policies the same handle, each column holding
    /// where its own rows lie from it ([`Span`]), so no code reads where a rows type lays a table
    /// out.
    fn lend_field<R, S>(at: Self::Lend<R>, offset: usize) -> Self::Lend<S>;

    /// The UTF-8 text of a [`BoundedString<N, Self>`].
    type Text<const N: usize>: TextBacking;

    /// The key a row of a table of this policy keeps: its own allocation on the growable policy,
    /// a buffer of [`MAX_KEYEXPR_BYTES`](crate::caps::MAX_KEYEXPR_BYTES) inline in the row on the
    /// static one, and on the lent one the place of a block of the session's key arena
    /// ([`KeyRef`](crate::key_arena::KeyRef)), a few words whatever the key's length.
    type Key: KeyBacking;

    /// The integer a declaration's row keeps the length of its key in
    /// ([`KeyexprHead`](crate::session_tables::KeyexprHead)): on the bounded policies the
    /// narrowest that holds the build's bound on a key's length ([`crate::caps::KeyLen`]), so a
    /// row is as small as its fields allow; on the growable one `u32`, the most a key's length is
    /// on the wire, as that policy bounds no key.
    type KeyLen: KeyLength;

    /// Where a table of this policy makes the keys its rows keep ([`Self::Key`]): nothing to hand
    /// a table where the key is its own text, and on the lent policy the session's key arena,
    /// which the table is handed with its rows. One made by `Default` was handed none, and refuses
    /// every key as a table at its limit refuses a row.
    type Keys: KeyMaker<Self::Key>;

    /// Whether a peer's tables of this policy keep a stage of the peer's queries, the replies the
    /// session's queryables answer them with and the Finals they owe
    /// (`PeerTables::finals`): every policy but the
    /// region's, whose session answers its peer's queries into a stage of its own and owes their
    /// Finals in the queryables' plane, so a face's tables there keep neither, in no byte.
    type PeerStages: crate::session_tables::Presence;

    /// Whether a table of the queries answered keeps the replies refused for want of room, which their
    /// makers make again, and the key of their prints ([`FinalHolds`](crate::query_rows::FinalHolds)):
    /// the lent policy's alone, whose engine refuses a reply so. Elsewhere they take no byte, and code that
    /// says one was refused is a type error.
    type RefusedReplies: crate::session_tables::Presence;

    /// Whether a peer's side of this policy may hold a handle on our own id space, which its host
    /// installs (`SubscriberPeer::set_own_mapping_space`): the policies of a session that owns
    /// its tables. A face of one session's tables holds none: it is handed that session's own
    /// space at each read.
    type OwnHandle: crate::session_tables::Presence;

    /// Whether a peer's side of this policy keeps a delivery plan in the row of each key its peer
    /// declared ([`crate::session_tables::KeyPlan`]), and its tables read one: `KeyPlans`, where
    /// the build carries the plans (`rx-key-plans`), for every policy but the static one, whose aliases' rows hold
    /// their keys' whole buffers inline. Where none is kept, a peer's message walks the rows.
    type PlanPresence: crate::session_tables::Presence;

    /// The integer a table of this policy addresses its own bytes with (a span
    /// into an arena). A policy that fixes its capacity in the type needs only as
    /// many bits as the capacity, and its rows are that much smaller; one that
    /// grows with the allocator needs the width of an allocation.
    type Offset: SpanOffset;

    /// A table of values by the `u64` id a peer gave them, of at most `N` ids where
    /// the policy enforces a capacity. A policy chooses the representation, not only
    /// the room: the growable policy keeps the hash map the registries always had
    /// (a lookup stays constant time however many ids a router's peers declare), and
    /// the static policy keeps `N` rows in an inline array whose lookup is a short
    /// scan, which is what a few dozen rows cost least in RAM and in code.
    ///
    /// A table is lent the owner's handle to where its rows lie ([`Self::Keys`]) for each operation
    /// ([`PeerIds::lend`](crate::id_map::PeerIds::lend)): the lent table is what answers
    /// [`IdMap`](crate::id_map::IdMap).
    type Ids<V, const N: usize>: crate::id_map::PeerIds<V, Self::Keys> + Default;

    /// [`Self::Ids`] of the key expressions a peer declared ([`crate::id_map::PeerAliases`]): of at
    /// most [`caps::MAX_PEER_KEYEXPR_ALIASES`](crate::caps::MAX_PEER_KEYEXPR_ALIASES), and no more
    /// than a table lays out in itself
    /// ([`caps::INLINE_KEY_ALIASES`](crate::caps::INLINE_KEY_ALIASES)) where its rows are inline.
    type KeyIds<V>: crate::id_map::PeerIds<V, Self::Keys> + Default;

    /// [`Self::Ids`] of what a peer declared of one kind ([`crate::id_map::PeerDeclarations`]): of
    /// at most [`caps::MAX_REMOTE_DECLS`](crate::caps::MAX_REMOTE_DECLS), and no more than a table
    /// lays out in itself ([`caps::INLINE_REMOTE_DECLS`](crate::caps::INLINE_REMOTE_DECLS)) where
    /// its rows are inline.
    type DeclIds<V>: crate::id_map::PeerIds<V, Self::Keys> + Default;

    /// [`Self::Pooled`] of the subscriber interests a peer asked: at most
    /// [`caps::MAX_INBOUND_SUB_INTERESTS`](crate::caps::MAX_INBOUND_SUB_INTERESTS), and no more than
    /// a table lays out in itself
    /// ([`caps::INLINE_SUB_INTERESTS`](crate::caps::INLINE_SUB_INTERESTS)) where its rows are inline.
    type Interests<T>: crate::row_pool::PeerSeq<T, Self::Keys>;

    /// A table a peer writes that is a sequence, of at most `N` rows: the policy's own sequence
    /// where it keeps its rows itself, and on the lent policy a list whose rows lie in a pool every
    /// face of the session shares ([`PooledRows`](crate::row_pool::PooledRows)), named by the
    /// session's directory of its pools.
    ///
    /// A table is lent the owner's handle to where its rows lie ([`Self::Keys`]) for each operation
    /// ([`PeerSeq::lend`](crate::row_pool::PeerSeq::lend)): the lent table is what answers
    /// [`RowList`](crate::row_pool::RowList).
    type Pooled<T, const N: usize>: crate::row_pool::PeerSeq<T, Self::Keys>;

    /// The aliases among a peer's declarations ([`DeclaredAliases`](crate::id_map::DeclaredAliases)),
    /// at most [`MAX_REMOTE_DECLS`](crate::caps::MAX_REMOTE_DECLS): the policy's sequence of a
    /// peer's rows (`Self::Pooled`), read in order, where the table keeps its rows itself; and on the
    /// lent policy whose peers' rows lie in pools the session's faces share, a table of a peer's ids
    /// in such a pool (`Self::Ids`), which finds and rebinds an alias by the walk the peer's
    /// declarations take, so the build carries no searches of the sequence's own for it.
    #[cfg(feature = "alloc")]
    type Aliases: crate::id_map::AliasTable<Self::Keys>;

    /// What a table of this policy moves after every change to it, for a reader that
    /// must not take the table's lock to ask "has anything changed since I looked": a
    /// shared counter where the policy can share one (the allocator, 64-bit atomics),
    /// and nothing where it cannot, so a table of the static policy carries no field
    /// for it.
    type Epoch: EpochCounter;

    /// What a form only the growable policy makes holds beside its own fields (a plain map of a
    /// peer's keys, our own table of declarations standing in a sender's half): nothing on the
    /// growable policy, and on a bounded one a type of no value, so the arm that reads such a form
    /// ends where it starts ([`HeapOnly::granted`]) and is not compiled into the policy's reads.
    type HeapForm: HeapOnly;

    /// Where a session whose own tables are of this policy composes a key of a peer's it cannot
    /// lend while it reads one of the peer's records (a mapping's literal with the record's suffix
    /// after it, or a literal of the session's own space): the reading call's own buffer on the
    /// growable and the static policy, and one row the session holds with its tables on every other
    /// ([`ComposeInline`](crate::wireexpr_resolve::ComposeInline)). Composing a key takes no memory
    /// after the open on every bounded policy.
    #[cfg(feature = "storage-profile")]
    type Compose: crate::wireexpr_resolve::ComposeRoom;
}

/// When a table of a [`Storage`] policy takes the memory its rows lie in ([`Storage::TAKEN`]): a
/// fact of its own, apart from whether the build links an allocator ([`Profile`]) and from where
/// the rows lie ([`Storage::ROWS_STAY_APART`]). An engine states the moment its session takes
/// its memory at, and the policy it lays its tables out by answers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// When the image is built: the rows lie in the table, at its build count.
    AtBuild,
    /// When the session opens, from the limits it resolved, and nothing after
    /// (`docs/upstream-parity.md`, D12).
    AtOpen,
    /// At a table's first value, all of its count's rows at once, and nothing after for that table.
    AtFirstUse,
    /// As a table grows.
    AsItGrows,
}

/// A policy's [`Storage::HeapForm`]: the unit on the growable policy, and a type of no value on a
/// bounded one.
pub trait HeapOnly: Copy + Send + Sync + 'static {
    /// Called first by an arm that reads a form only the growable policy makes: nothing there,
    /// and on a bounded policy never reached, its value being one that cannot be made, so the
    /// compiler drops the arm.
    fn granted(self);
}

impl HeapOnly for () {
    #[inline(always)]
    fn granted(self) {}
}

impl HeapOnly for core::convert::Infallible {
    #[inline(always)]
    fn granted(self) {
        match self {}
    }
}

/// A type whose value of all zero bytes is valid and is its empty state: a table of no rows, a count
/// of nothing, a key arena not yet opened. A region the build lays out holds only such types, so the
/// block the allocator hands zeroed is every table of a session empty, written by nothing and built
/// on no stack (`bytemuck`'s `Zeroable`, the emptiness stated besides).
///
/// # Safety
/// A value of the type whose every byte is zero is a valid value of it, and it holds nothing a drop
/// would give back.
pub unsafe trait ZeroEmpty {}

macro_rules! zero_empty_scalars {
    ($($ty:ty),* $(,)?) => {
        $(
            // SAFETY: zero is a valid value of every integer type, `false` of `bool`, and the unit is
            // no bytes; none holds anything to give back.
            unsafe impl ZeroEmpty for $ty {}
        )*
    };
}

zero_empty_scalars!(u8, u16, u32, u64, usize, i8, i16, i32, i64, isize, bool, ());

// SAFETY: an array of zero bytes is its elements' zero values, each valid and empty.
unsafe impl<T: ZeroEmpty, const N: usize> ZeroEmpty for [T; N] {}

// SAFETY: `MaybeUninit` is valid as any bytes, and dropping it drops nothing.
unsafe impl<T> ZeroEmpty for core::mem::MaybeUninit<T> {}

// SAFETY: a `Cell` has its value's layout, which zero bytes make its zero value.
unsafe impl<T: ZeroEmpty> ZeroEmpty for Cell<T> {}

// SAFETY: the null pointer is `None`, guaranteed for an `Option` of a `NonNull`.
unsafe impl<T> ZeroEmpty for Option<NonNull<T>> {}

// SAFETY: a `PhantomData` is no bytes.
unsafe impl<T: ?Sized> ZeroEmpty for PhantomData<T> {}

// SAFETY: an `AtomicBool` has the layout of a `bool`, whose zero byte is `false`.
unsafe impl ZeroEmpty for core::sync::atomic::AtomicBool {}
// SAFETY: the core's word, or a `u64` in a cell, each in a wrapper of its layout, whose zero is
// valid and holds nothing to give back.
unsafe impl ZeroEmpty for crate::atomic64::AtomicU64 {}
// SAFETY: the core's flag in a wrapper of its layout, whose zero byte is false, free; its drop
// tells the model's run alone.
#[cfg(all(feature = "model", any(unix, windows)))]
unsafe impl ZeroEmpty for wz_host_sync::atomic::AtomicBool {}
// SAFETY: as the flag's: the core's word in a wrapper of its layout, whose zero is valid.
#[cfg(all(feature = "model", any(unix, windows)))]
unsafe impl ZeroEmpty for wz_host_sync::atomic::AtomicU32 {}

macro_rules! zero_empty_atomics {
    ($($(#[$has:meta])? $ty:ident),* $(,)?) => {
        $(
            // SAFETY: an atomic has the layout of its integer, whose zero is valid and holds
            // nothing to give back.
            $(#[$has])?
            unsafe impl ZeroEmpty for core::sync::atomic::$ty {}
        )*
    };
}

// Every target the crate builds for loads and stores a word of its width or below, one with no
// compare-and-swap (`thumbv6m`), which has no `target_has_atomic`, among them.
zero_empty_atomics!(
    AtomicU8,
    AtomicU32,
    #[cfg(target_has_atomic = "64")]
    AtomicU64,
    AtomicUsize
);

// SAFETY: a word of portable-atomic has the size and the bytes of its integer, whose zero is valid
// and holds nothing to give back.
#[cfg(feature = "no_std")]
unsafe impl ZeroEmpty for portable_atomic::AtomicU8 {}
// SAFETY: as the byte's.
#[cfg(feature = "no_std")]
unsafe impl ZeroEmpty for portable_atomic::AtomicU32 {}

// SAFETY: an `UnsafeCell` has its value's layout, which zero bytes make its zero value.
unsafe impl<T: ZeroEmpty> ZeroEmpty for core::cell::UnsafeCell<T> {}

/// Leave the field at `_field`, of a value made in zeroed memory, as it is: empty, by its type's
/// contract, which a field whose empty state is not zero does not compile under.
pub const fn left_empty<T: ZeroEmpty>(_field: *const T) {}

/// Hold `_field`'s type to [`ZeroEmpty`]: what [`zero_empty!`] asks of each field it names.
#[doc(hidden)]
pub const fn zero_empty_field<T: ZeroEmpty>(_field: &T) {}

/// State that a struct is [`ZeroEmpty`] by its fields: the one checked way to implement the
/// trait. The struct's pattern names every field with no `..`, so a field added and not named
/// does not compile, and each field's type must be `ZeroEmpty` itself, so a field whose empty
/// value is not zero bytes (a `NonZero` integer, a `NonNull`, a reference) does not compile
/// either. A field that only some builds hold carries its `cfg` here as in the struct.
///
/// ```
/// struct Counts {
///     seen: u32,
///     open: bool,
/// }
/// wz_session_core::zero_empty!(Counts { seen, open });
///
/// struct Rows([u16; 4]);
/// wz_session_core::zero_empty!(Rows(rows));
/// ```
///
/// A field whose empty value is not zero is refused:
///
/// ```compile_fail
/// struct Counted {
///     next: core::num::NonZeroU32,
/// }
/// wz_session_core::zero_empty!(Counted { next });
/// ```
///
/// and so is a field left out:
///
/// ```compile_fail
/// struct Counts {
///     seen: u32,
///     open: bool,
/// }
/// wz_session_core::zero_empty!(Counts { seen });
/// ```
#[macro_export]
macro_rules! zero_empty {
    ($ty:ident { $($(#[$meta:meta])* $field:ident),* $(,)? }) => {
        // SAFETY: the pattern below names every field of the struct and each field's type is
        // `ZeroEmpty`, so all zero bytes are a valid value of each that holds nothing to give
        // back; the struct is its fields and its padding.
        unsafe impl $crate::bounded::ZeroEmpty for $ty {}
        const _: fn(&$ty) = |value| {
            let $ty { $($(#[$meta])* $field,)* } = value;
            $($(#[$meta])* $crate::bounded::zero_empty_field($field);)*
        };
    };
    ($ty:ident ( $($field:ident),* $(,)? )) => {
        // SAFETY: as for a struct of named fields: the pattern names every field and each is
        // `ZeroEmpty`.
        unsafe impl $crate::bounded::ZeroEmpty for $ty {}
        const _: fn(&$ty) = |value| {
            let $ty($($field),*) = value;
            $($crate::bounded::zero_empty_field($field);)*
        };
    };
}

/// A value or none, whose all zero bytes are none whatever the value's type: a flag and a place
/// for the value. An `Option<T>` is `None` at zero bytes only where `T` has a niche the language
/// guarantees (a reference, `NonNull`, a `NonZero` integer), so a field of a region that may hold
/// a counted handle, a transport or a generated value is one of these instead, and the region's
/// zeroed block holds none of them.
///
/// The flag lies first (`repr(C)`): none is written without a byte of the value's place
/// ([`Self::write_none`]), so a value that ends what is written as a session opens may lie past it.
///
/// `B` is what its holder keeps whether or not there is a value, between the flag and the value: in
/// the bytes the value's alignment leaves there, which a field of the holder's own would add.
#[repr(C)]
pub struct ZeroOption<T, B = ()> {
    held: bool,
    beside: B,
    value: core::mem::MaybeUninit<T>,
}

impl<T> ZeroOption<T> {
    /// No value, as all zero bytes are.
    pub const NONE: Self = Self {
        held: false,
        beside: (),
        value: core::mem::MaybeUninit::uninit(),
    };

    /// `value`, held.
    pub const fn some(value: T) -> Self {
        Self {
            held: true,
            beside: (),
            value: core::mem::MaybeUninit::new(value),
        }
    }

    /// The bytes ahead of the value's place: the flag's, which alone none is written in.
    pub const FLAG_BYTES: usize = core::mem::offset_of!(Self, value);

    /// Write none at `at`: the flag alone, the value's place left as it lies.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it; what it held is overwritten
    /// without being dropped.
    #[inline(always)]
    pub unsafe fn write_none(at: *mut Self) {
        // SAFETY: the caller's contract; one field's place is written.
        unsafe { core::ptr::addr_of_mut!((*at).held).write(false) }
    }
}

impl<T, B> ZeroOption<T, B> {
    /// No value, and `beside` in the bytes ahead of its place.
    pub const fn none_beside(beside: B) -> Self {
        Self {
            held: false,
            beside,
            value: core::mem::MaybeUninit::uninit(),
        }
    }

    /// What the holder keeps ahead of the value's place, which no step of the value moves.
    pub const fn beside(&self) -> &B {
        &self.beside
    }

    /// [`Self::beside`], to write it.
    pub fn beside_mut(&mut self) -> &mut B {
        &mut self.beside
    }

    /// Whether a value is held.
    pub const fn is_some(&self) -> bool {
        self.held
    }

    /// Whether no value is held.
    pub const fn is_none(&self) -> bool {
        !self.held
    }

    /// The value held, by reference.
    pub fn as_ref(&self) -> Option<&T> {
        if self.held {
            // SAFETY: `held` is set only once the value is written, and cleared before it is read
            // out, so the value is initialised.
            Some(unsafe { self.value.assume_init_ref() })
        } else {
            None
        }
    }

    /// The value held, by unique reference.
    pub fn as_mut(&mut self) -> Option<&mut T> {
        if self.held {
            // SAFETY: as `as_ref`; `&mut self` makes this the only borrow of the value.
            Some(unsafe { self.value.assume_init_mut() })
        } else {
            None
        }
    }

    /// What the value held points at.
    pub fn as_deref(&self) -> Option<&T::Target>
    where
        T: Deref,
    {
        self.as_ref().map(Deref::deref)
    }

    /// The value held, taken out, leaving none.
    pub fn take(&mut self) -> Option<T> {
        if self.held {
            self.held = false;
            // SAFETY: the value is initialised (`held` was set), and `held` is cleared first, so
            // the value is read out once and neither read nor dropped in place again.
            Some(unsafe { self.value.assume_init_read() })
        } else {
            None
        }
    }

    /// Let go of the value held where it lies, leaving none.
    pub fn clear(&mut self) {
        if core::mem::take(&mut self.held) {
            // SAFETY: the value is initialised (`held` was set), and `held` is cleared first, so
            // the value is dropped once.
            unsafe { self.value.assume_init_drop() }
        }
    }

    /// Hold `value`, the value held before let go of where it lay.
    pub fn put(&mut self, value: T) {
        self.clear();
        self.value.write(value);
        self.held = true;
    }

    /// Hold `value`, the value held before let go of where it lay, and lend it.
    pub fn insert(&mut self, value: T) -> &mut T {
        self.clear();
        self.held = true;
        self.value.write(value)
    }

    /// Hold `value`, answering the value held before.
    pub fn replace(&mut self, value: T) -> Option<T> {
        let before = self.take();
        self.value.write(value);
        self.held = true;
        before
    }

    /// Hold `value`, or none; the value held before is dropped.
    pub fn set(&mut self, value: Option<T>) {
        let before = match value {
            Some(value) => self.replace(value),
            None => self.take(),
        };
        drop(before);
    }
}

impl<T, B> Drop for ZeroOption<T, B> {
    fn drop(&mut self) {
        // A value with nothing to give back is left as it lies.
        if core::mem::needs_drop::<T>() {
            self.clear();
        }
    }
}

impl<T> Default for ZeroOption<T> {
    fn default() -> Self {
        Self::NONE
    }
}

impl<T> From<Option<T>> for ZeroOption<T> {
    fn from(value: Option<T>) -> Self {
        match value {
            Some(value) => Self::some(value),
            None => Self::NONE,
        }
    }
}

impl<T: fmt::Debug, B> fmt::Debug for ZeroOption<T, B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_ref().fmt(f)
    }
}

// SAFETY: `false` is a valid `bool` and says no value is held; what lies beside it is `ZeroEmpty`; a
// `MaybeUninit` is valid as any bytes; and dropping a value that holds none drops nothing.
unsafe impl<T, B: ZeroEmpty> ZeroEmpty for ZeroOption<T, B> {}

/// A policy each of whose sequences and texts is [`ZeroEmpty`] whatever it holds: a table of it is
/// empty at all zero bytes for every row type, which a bound on each sequence could state only by
/// naming the row's type, a private one of the table's own.
///
/// # Safety
/// For every `T` and `N`, `Self::Seq<T, N>`, `Self::SlotColumns<T, N>`, `Self::VecColumn<T, N>`
/// and `Self::Text<N>` are `ZeroEmpty`.
pub unsafe trait ZeroSeqs: Storage {}

/// A policy each of whose tables a peer writes is [`ZeroEmpty`] too: its tables of ids and its
/// pooled sequences, whatever they hold, its handle to the key arena and its epoch. A peer's tables
/// of it are empty at all zero bytes, so they are made by their place written zero, as a region's
/// are, and not field by field.
///
/// # Safety
/// `Self: ZeroSeqs`; for every `V`, `T` and `N`, `Self::Ids<V, N>` and `Self::Pooled<T, N>`
/// are `ZeroEmpty`; `Self::Keys` is `ZeroEmpty`, and `Self::Epoch` is zero-sized or `ZeroEmpty`.
pub unsafe trait ZeroTables: ZeroSeqs {}

// SAFETY: heapless 0.8's `Vec` is its length and an array of `MaybeUninit` rows; a length of zero is
// a sequence of no rows, which holds nothing to drop. The crate pins `heapless = "0.8"`.
unsafe impl<T, const N: usize> ZeroEmpty for heapless::Vec<T, N> {}

// SAFETY: heapless 0.8's `String` is a `Vec<u8, N>` of its bytes; of none, the empty text.
unsafe impl<const N: usize> ZeroEmpty for heapless::String<N> {}

// SAFETY: `wz_heap`'s `LateRows` is an `Option` of a `NonNull`, whose none is null, and two
// `u32`s; all zero is `LateRows::WHOLE`, a column committed whole, which holds nothing to drop.
#[cfg(wz_rows_late)]
unsafe impl ZeroEmpty for wz_heap::late_commit::LateRows {}

/// The counter of a table's changes; see [`Storage::Epoch`].
pub trait EpochCounter: Default {
    /// A change to the table has been made: move the counter after it.
    fn moved(&self);
}

impl EpochCounter for () {
    #[inline(always)]
    fn moved(&self) {}
}

#[cfg(all(feature = "alloc", target_has_atomic = "64"))]
impl EpochCounter for alloc::sync::Arc<core::sync::atomic::AtomicU64> {
    #[inline]
    fn moved(&self) {
        self.fetch_add(1, core::sync::atomic::Ordering::Release);
    }
}

/// An unsigned integer that addresses bytes of a table: the width a [`Storage`]
/// policy gives its spans.
pub trait SpanOffset: Copy {
    /// The largest byte offset this width can hold.
    const MAX: usize;

    /// The offset `n`, which the caller has checked against [`Self::MAX`].
    fn from_usize(n: usize) -> Self;

    /// This offset as a `usize`.
    fn to_usize(self) -> usize;
}

impl SpanOffset for u16 {
    const MAX: usize = u16::MAX as usize;

    #[inline(always)]
    fn from_usize(n: usize) -> Self {
        n as u16
    }

    #[inline(always)]
    fn to_usize(self) -> usize {
        usize::from(self)
    }
}

impl SpanOffset for u32 {
    const MAX: usize = u32::MAX as usize;

    #[inline(always)]
    fn from_usize(n: usize) -> Self {
        n as u32
    }

    #[inline(always)]
    fn to_usize(self) -> usize {
        self as usize
    }
}

/// The operations a [`BoundedVec`] needs of the sequence a [`Storage`] policy
/// holds. Each policy spells them with its own container; the container above
/// them is written once.
pub trait SeqBacking<T>: Sized + IntoIterator<Item = T> {
    /// The empty sequence. A function and not an associated constant: a constant
    /// of a type with an inline buffer is materialised, so every use of it
    /// writes the whole buffer (measured: a 260-byte clear in the keyexpr
    /// canonizer), where a call is inlined to a length of zero and nothing else.
    fn empty() -> Self;

    /// The elements, in order.
    fn as_slice(&self) -> &[T];

    /// The elements, in order, mutably.
    fn as_mut_slice(&mut self) -> &mut [T];

    /// The place of the element at `index`, if any, from which each element after it the length
    /// covers is reached by the elements' stride. A sequence whose rows lie apart from it answers
    /// it with no borrow of the other rows, so one of them may be read where it lies meanwhile.
    fn row_place(&mut self, index: usize) -> Option<NonNull<T>> {
        let rows = self.as_mut_slice();
        let len = rows.len();
        // Taken of the whole slice, not of its one element, so the rows after it are reached from it.
        let first = NonNull::from(rows).cast::<T>();
        // SAFETY: an element the length covers, inside the slice the place was taken of.
        (index < len).then(|| unsafe { first.add(index) })
    }

    /// How many more pushes are guaranteed to succeed.
    fn free_slots(&self) -> usize;

    /// Remove and return the last element, if any.
    fn pop(&mut self) -> Option<T>;

    /// Keep only the elements for which `keep` returns `true`, in order.
    fn retain<F: FnMut(&T) -> bool>(&mut self, keep: F);

    /// Remove every element.
    fn clear(&mut self);

    /// Shorten to `len`; a no-op when already shorter.
    fn truncate(&mut self, len: usize);
}

/// The growing half of a [`SeqBacking`]: what puts a value in a sequence, and takes one out by its
/// place. A sequence that holds no rows (the region policy's, [`NoRows`]) has none, so a table
/// that puts a value in one, or takes one out of it by a place it never had, is refused by the
/// compiler.
pub trait SeqGrow<T>: SeqBacking<T> {
    /// Remove and return the element at `index`, shifting the ones after it down so the
    /// order holds. Panics when `index` is out of bounds.
    fn remove(&mut self, index: usize) -> T;
    /// Whether the next push is taken, its room made now where the sequence takes its memory at
    /// its first value (`FirstUse`): what a caller that grows two
    /// sequences as one asks of each before it pushes to either, so a refusal of the second leaves
    /// the first as it was. A sequence whose rows are there already answers
    /// [`SeqBacking::free_slots`].
    fn make_room(&mut self) -> bool {
        self.free_slots() != 0
    }
    /// Append `value`, or hand it back when the policy's capacity is full.
    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>>;
    /// Append the value `make` returns, built where it is kept, or `false` when the policy's
    /// capacity is full (and `make` is not called). A fixed sequence writes the value into its
    /// slot, so a large element is not a value of its own in the frame of the caller as it is
    /// when passed to [`Self::push`].
    fn push_with<F: FnOnce() -> T>(&mut self, make: F) -> bool;
    /// The next row, for `write` to build a value in where the sequence keeps it, counted as held
    /// once `write` returns, and the value built; `None`, `write` not called, where the policy's
    /// capacity is full or its memory refused the row. For a value too large to be one of its own
    /// in a frame, which [`Self::push_with`] does not promise.
    ///
    /// # Safety
    /// `write` leaves a whole `T` in the row it is handed, and does not unwind.
    unsafe fn push_in_place(
        &mut self,
        write: impl FnOnce(&mut core::mem::MaybeUninit<T>),
    ) -> Option<&mut T>;
    /// Grow or shorten to `len`, filling new slots with `fill`. The refusal is
    /// the policy's declared capacity, not whatever the backing happens to have
    /// room for.
    fn resize(&mut self, len: usize, fill: T) -> Result<(), CapacityFull<()>>
    where
        T: Clone;
    /// Append every element of `src` in one copy, all or nothing. `Copy`, so a fixed or lent
    /// backing copies the slice whole where an element loop would be inlined, and vectorised, at
    /// each caller.
    fn extend_from_slice(&mut self, src: &[T]) -> Result<(), CapacityFull<()>>
    where
        T: Copy;
}

/// The operations a [`BoundedString`] needs of the text a [`Storage`] policy
/// holds.
pub trait TextBacking: Sized + Clone + core::ops::Deref<Target = str> + AsRef<str> {
    /// The empty text. A function for the reason [`SeqBacking::empty`] is.
    fn empty() -> Self;

    /// The contents.
    fn as_str(&self) -> &str;

    /// Append `s`, leaving the text unchanged when it is refused.
    fn push_str(&mut self, s: &str) -> Result<(), CapacityFull<()>>;

    /// Append one `char`, leaving the text unchanged when it is refused.
    fn push(&mut self, c: char) -> Result<(), CapacityFull<char>>;

    /// Remove every byte.
    fn clear(&mut self);
}

/// What a [`Storage`] policy keeps bytes in where it keeps its keys ([`KeyMaker::bytes`]): the
/// one holding of them, which a key is a view of ([`KeyBacking::Bytes`]), and which bytes no one
/// reads as text (an entity's schema) are held as.
pub trait ByteBacking: fmt::Debug {
    /// The bytes.
    fn as_bytes(&self) -> &[u8];

    /// Where the bytes lie, for the one holder of bytes [`KeyMaker::room`] made to read and write
    /// for as long as it holds them, whether or not this value moves but where the bytes are the
    /// value's own ([`Static`]): the holder then moves it no more.
    #[cfg(feature = "filter-room")]
    fn room(&mut self) -> core::ptr::NonNull<[u8]>;
}

/// The operations a row needs of the key a [`Storage`] policy keeps ([`Storage::Key`]): it reads
/// as its text, a clone of it is the same key for another row, and two keys are equal exactly when
/// their texts are: where the policy's keys are shared ones, by being one key.
pub trait KeyBacking: Clone + fmt::Debug + Deref<Target = str> + AsRef<str> + PartialEq {
    /// The bytes the key is a view of, as the policy holds them.
    type Bytes: ByteBacking;

    /// The key's text.
    fn as_str(&self) -> &str;

    /// The key of the session's key arena this is, when the policy keeps its keys there: what a
    /// holder that reads the key past the call may hold a count of
    /// ([`KeyRef::hold_apart`](crate::key_arena::KeyRef::hold_apart)). `None`, the provided
    /// answer, for a key that is its own text.
    fn held(&self) -> Option<&crate::key_arena::KeyRef> {
        None
    }
}

/// Why a table kept no key ([`KeyMaker::key`]). Nothing was taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyUnkept {
    /// The key is longer than a row of the policy holds,
    /// [`MAX_KEYEXPR_BYTES`](crate::caps::MAX_KEYEXPR_BYTES).
    TooLong,
    /// No room is left where the policy keeps its keys: the session's key arena has none, or the
    /// table was handed no key arena.
    NoRoom,
}

/// What a policy finds of a text before any key of it is made ([`KeyMaker::lookup`]): what a find
/// of the text's row compares each row's key with, and what a new row's key of the text is made
/// of ([`KeyMaker::key_found`]).
pub trait KeyFound<K> {
    /// Whether `key`, a row's, is a key of the text looked up.
    fn holds(&self, key: &K) -> bool;

    /// Whether no row holds the text: the policy's keys are shared ones and none is of it.
    fn held_by_none(&self) -> bool;
}

/// The text itself, as a policy whose keys are each their own copy of their text looks it up:
/// a row of it holds that text, and a new row makes its own copy.
impl<K: KeyBacking> KeyFound<K> for &str {
    fn holds(&self, key: &K) -> bool {
        KeyBacking::as_str(key) == *self
    }

    fn held_by_none(&self) -> bool {
        false
    }
}

/// Where a table of a [`Storage`] policy makes the keys its rows keep ([`Storage::Keys`]).
pub trait KeyMaker<K: KeyBacking>: Clone + Default + fmt::Debug {
    /// Whether a table may hold a row lent through this handle: `false` for one that names no
    /// space, whose tables have nothing to give back through it.
    fn lends_rows(&self) -> bool;

    /// `bytes` no one reads as text (a schema) as a row keeps them, or why they are not kept:
    /// nothing is ever cut short. Never a key: a key is made by [`Self::key`] alone, under the
    /// same bounds.
    fn bytes(&self, bytes: &[u8]) -> Result<K::Bytes, KeyUnkept>;

    /// `len` zero bytes for one row to hold and write ([`ByteBacking::room`]), or why there are
    /// none: taken where the policy keeps its keys, under the room that has and, where a row is no
    /// buffer of its own, under no bound of a key's length.
    #[cfg(feature = "filter-room")]
    fn room(&self, len: usize) -> Result<K::Bytes, KeyUnkept>;

    /// `len` bytes that are no key's, unwritten, where the policy keeps its keys, until they are given
    /// back ([`Self::give_apart`]): what a table keeps there that no row of its own holds. `None`
    /// where there are none to spare, and on every policy whose keys lie in their rows.
    #[cfg(feature = "storage-profile")]
    fn apart(&self, _len: usize) -> Option<core::ptr::NonNull<u8>> {
        None
    }

    /// Give back bytes [`Self::apart`] handed out.
    ///
    /// # Safety
    /// `_at` is what `apart` of the same keys handed out, given back once, and read no more.
    #[cfg(feature = "storage-profile")]
    unsafe fn give_apart(&self, _at: core::ptr::NonNull<u8>) {}

    /// Whether a key of any length the policy is sure to keep has room now, so that neither
    /// [`Self::key`] nor [`Self::peer_key`] refuses one for want of it until another is made.
    /// `false` may be said of a policy that has room still, as the room between its keys is not looked
    /// through. Takes nothing and counts no refusal.
    #[cfg(wz_owes_interest)]
    fn holds_any(&self) -> bool {
        true
    }

    /// `text` as a row keeps it as a key, or why it is not kept, under the bounds
    /// [`Self::bytes`] keeps bytes under. Each policy makes its keys itself: where its keys are
    /// shared ones, a text it keeps already is that one key, whoever holds it, so a key is never
    /// made of bytes kept for something else.
    fn key(&self, text: &str) -> Result<K, KeyUnkept>;

    /// [`Self::key`] of a text a peer declares or asks for: where the policy keeps a key at its own
    /// length, one past the session's own bound is kept too, and one of any length only while a part of
    /// the room is left to the session's own keys, a quarter past four times their bound.
    fn peer_key(&self, text: &str) -> Result<K, KeyUnkept> {
        self.key(text)
    }

    /// The key a peer names by `base`, the key of an id, and `rest`, what its message says after the
    /// id, at its own length where the policy keeps its keys, until it is given back
    /// ([`Self::give_back`]). `None` where there is no room, and on every policy whose keys lie in
    /// their rows.
    fn joined(&self, _base: &str, _rest: &str) -> Option<crate::key_arena::LongKey> {
        None
    }

    /// Give back a key [`Self::joined`] made of the same keys.
    fn give_back(&self, _key: crate::key_arena::LongKey) {}

    /// What the policy finds of a text ([`Self::lookup`]): of its own type, so a find compares
    /// each row's key as the policy's keys are compared, and by nothing else.
    type Found<'t>: KeyFound<K>;

    /// What a row of `text` holds, found and not made: taking no room and refusing nothing.
    fn lookup<'t>(&self, text: &'t str) -> Self::Found<'t>;

    /// The key a new row of a text holds, made of what [`Self::lookup`] found of it, as
    /// [`Self::key`] makes it and under its bounds: the key the policy keeps of the text already,
    /// or else a new one. Where the policy's keys are shared ones the lookup was the one search of
    /// them the making needs, so a text is not looked for twice; nothing makes or lets go of a key
    /// of the policy between the two.
    fn key_found(&self, found: Self::Found<'_>) -> Result<K, KeyUnkept>;
}

/// The keys of the policies whose key is its own text (`Heap`, [`Static`]): nothing to hand a
/// table, and a key refused only when a row cannot hold it.
#[derive(Clone, Copy, Debug, Default)]
pub struct InlineKeys;

// SAFETY: a type of no bytes is valid at any, and drops nothing.
unsafe impl ZeroEmpty for InlineKeys {}

#[cfg(feature = "alloc")]
impl ByteBacking for Vec<u8> {
    fn as_bytes(&self) -> &[u8] {
        self.as_slice()
    }

    #[cfg(feature = "filter-room")]
    fn room(&mut self) -> core::ptr::NonNull<[u8]> {
        core::ptr::NonNull::from(self.as_mut_slice())
    }
}

impl<const N: usize> ByteBacking for heapless::Vec<u8, N> {
    fn as_bytes(&self) -> &[u8] {
        self.as_slice()
    }

    #[cfg(feature = "filter-room")]
    fn room(&mut self) -> core::ptr::NonNull<[u8]> {
        core::ptr::NonNull::from(self.as_mut_slice())
    }
}

#[cfg(feature = "alloc")]
impl KeyBacking for String {
    type Bytes = Vec<u8>;

    fn as_str(&self) -> &str {
        String::as_str(self)
    }
}

impl<const N: usize> KeyBacking for heapless::String<N> {
    type Bytes = heapless::Vec<u8, N>;

    fn as_str(&self) -> &str {
        heapless::String::as_str(self)
    }
}

#[cfg(feature = "alloc")]
impl KeyMaker<String> for InlineKeys {
    fn lends_rows(&self) -> bool {
        false
    }

    fn bytes(&self, bytes: &[u8]) -> Result<Vec<u8>, KeyUnkept> {
        Ok(bytes.to_vec())
    }

    #[cfg(feature = "filter-room")]
    fn room(&self, len: usize) -> Result<Vec<u8>, KeyUnkept> {
        let mut held = Vec::new();
        held.try_reserve_exact(len).map_err(|_| KeyUnkept::NoRoom)?;
        held.resize(len, 0);
        Ok(held)
    }

    fn key(&self, text: &str) -> Result<String, KeyUnkept> {
        Ok(String::from(text))
    }

    type Found<'t> = &'t str;

    fn lookup<'t>(&self, text: &'t str) -> &'t str {
        text
    }

    fn key_found(&self, found: &str) -> Result<String, KeyUnkept> {
        self.key(found)
    }
}

impl<const N: usize> KeyMaker<heapless::String<N>> for InlineKeys {
    fn lends_rows(&self) -> bool {
        false
    }

    fn bytes(&self, bytes: &[u8]) -> Result<heapless::Vec<u8, N>, KeyUnkept> {
        let mut held = heapless::Vec::new();
        push_bytes(&mut held, bytes).map_err(|_| KeyUnkept::TooLong)?;
        Ok(held)
    }

    #[cfg(feature = "filter-room")]
    fn room(&self, len: usize) -> Result<heapless::Vec<u8, N>, KeyUnkept> {
        let mut held = heapless::Vec::new();
        held.resize(len, 0).map_err(|()| KeyUnkept::NoRoom)?;
        Ok(held)
    }

    fn key(&self, text: &str) -> Result<heapless::String<N>, KeyUnkept> {
        let mut held = heapless::String::new();
        push_text(&mut held, text).map_err(|_| KeyUnkept::TooLong)?;
        Ok(held)
    }

    type Found<'t> = &'t str;

    fn lookup<'t>(&self, text: &'t str) -> &'t str {
        text
    }

    fn key_found(&self, found: &str) -> Result<heapless::String<N>, KeyUnkept> {
        self.key(found)
    }
}

/// The growable policy: the allocator. `N` is advisory; a row is refused only when the heap has
/// no room for it.
#[cfg(feature = "alloc")]
pub struct Heap;

#[cfg(feature = "alloc")]
impl Storage for Heap {
    const ENFORCES_CAPACITY: bool = false;
    const LENT_AT_OPEN: bool = false;
    const ROWS_STAY_APART: bool = false;
    const PEER_ROWS_INLINE: bool = false;
    const TAKEN: Taken = Taken::AsItGrows;
    type Scratch = Heap;
    type Seq<T, const N: usize> = Vec<T>;
    #[cfg(not(feature = "heap-tables-refused"))]
    type SlotColumns<C: crate::slot_map::SlotCell, const N: usize> =
        crate::slot_map::OwnSlots<C, N, Heap, crate::slot_map::Chunked<C>>;
    #[cfg(not(feature = "heap-tables-refused"))]
    type Layout = crate::slot_map::Paged;
    #[cfg(feature = "heap-tables-refused")]
    type SlotColumns<C: crate::slot_map::SlotCell, const N: usize> =
        crate::slot_map::OwnSlots<C, N, Heap, crate::slot_map::HeapRowsRefused<C>>;
    #[cfg(feature = "heap-tables-refused")]
    type Layout = crate::slot_map::Flat;
    type VecColumn<T, const N: usize> = BoundedVec<T, N, Heap>;
    type Lend<R> = ();
    const ROWS_LENT_BY_SET: bool = false;
    fn lend_field<R, S>(_: (), _: usize) {}
    type Text<const N: usize> = String;
    type Key = String;
    type KeyLen = u32;
    type Keys = InlineKeys;
    type PeerStages = crate::session_tables::Present;
    type RefusedReplies = crate::session_tables::Absent;
    type OwnHandle = crate::session_tables::Present;
    type PlanPresence = KeyPlans;
    type Offset = u32;
    type Ids<V, const N: usize> = crate::id_map::GrowableIdMap<V>;
    type KeyIds<V> = crate::id_map::GrowableIdMap<V>;
    type DeclIds<V> = crate::id_map::GrowableIdMap<V>;
    type Interests<T> = Self::Pooled<T, { crate::caps::MAX_INBOUND_SUB_INTERESTS }>;
    type Pooled<T, const N: usize> = BoundedVec<T, N, Heap>;
    type Aliases =
        crate::id_map::SeqAliases<Self::Pooled<(u64, u64), { crate::caps::MAX_REMOTE_DECLS }>>;
    #[cfg(target_has_atomic = "64")]
    type Epoch = alloc::sync::Arc<core::sync::atomic::AtomicU64>;
    #[cfg(not(target_has_atomic = "64"))]
    type Epoch = ();
    type HeapForm = ();
    #[cfg(feature = "storage-profile")]
    type Compose = crate::wireexpr_resolve::ComposeInFrame;

    #[inline(always)]
    fn when_grows<B: GrowsWith<Self>>(body: B) -> Result<B::Out, B> {
        Ok(body.run())
    }
}

/// The static policy: a capacity fixed in the type and no allocator. A push past
/// `N` is refused and hands the value back.
pub struct Static;

impl Static {
    /// An empty table of a peer's ids of this policy (`Storage::Ids`), `const` so a session slot
    /// that holds one can be a `static`: the one place outside the policy's type selection that
    /// makes one, so every holder reaches the table through the policy and [`IdMap`] alone.
    ///
    /// [`IdMap`]: crate::id_map::IdMap
    pub const fn ids<V, const N: usize>() -> <Self as Storage>::Ids<V, N> {
        crate::id_map::FixedIdMap::new()
    }
}

impl Storage for Static {
    const ENFORCES_CAPACITY: bool = true;
    const LENT_AT_OPEN: bool = false;
    const ROWS_STAY_APART: bool = false;
    const PEER_ROWS_INLINE: bool = true;
    const TAKEN: Taken = Taken::AtBuild;
    type Scratch = Static;
    type Seq<T, const N: usize> = heapless::Vec<T, N>;
    type SlotColumns<C: crate::slot_map::SlotCell, const N: usize> =
        crate::slot_map::OwnSlots<C, N, Static>;
    type Layout = crate::slot_map::Flat;
    type VecColumn<T, const N: usize> = BoundedVec<T, N, Static>;
    type Lend<R> = ();
    const ROWS_LENT_BY_SET: bool = false;
    fn lend_field<R, S>(_: (), _: usize) {}
    type Text<const N: usize> = PlacedText<N>;
    type Key = heapless::String<{ crate::caps::MAX_KEYEXPR_BYTES }>;
    type KeyLen = crate::caps::KeyLen;
    type Keys = InlineKeys;
    type PeerStages = crate::session_tables::Present;
    type RefusedReplies = crate::session_tables::Absent;
    type OwnHandle = crate::session_tables::Present;
    type PlanPresence = crate::session_tables::Absent;
    type Offset = u16;
    type Ids<V, const N: usize> = crate::id_map::FixedIdMap<V, N>;
    type KeyIds<V> = Self::Ids<V, { crate::caps::INLINE_KEY_ALIASES }>;
    type DeclIds<V> = Self::Ids<V, { crate::caps::INLINE_REMOTE_DECLS }>;
    type Interests<T> = Self::Pooled<T, { crate::caps::INLINE_SUB_INTERESTS }>;
    type Pooled<T, const N: usize> = BoundedVec<T, N, Static>;
    #[cfg(feature = "alloc")]
    type Aliases =
        crate::id_map::SeqAliases<Self::Pooled<(u64, u64), { crate::caps::INLINE_REMOTE_DECLS }>>;
    type Epoch = ();
    type HeapForm = core::convert::Infallible;
    #[cfg(feature = "storage-profile")]
    type Compose = crate::wireexpr_resolve::ComposeInFrame;

    #[inline(always)]
    fn when_grows<B: GrowsWith<Self>>(body: B) -> Result<B::Out, B> {
        Ok(body.run())
    }
}

/// The policy of storage lent at open: a table whose rows are a span of an [`Arena`], the memory a
/// session reserved when it opened, as many rows as the limit the open resolved, the build's `N`
/// being their ceiling. The algorithm, the refusal and its error are [`Static`]'s; only where
/// the rows lie differs.
///
/// A row keeps its key as the place of a block of the session's key arena
/// ([`KeyRef`](crate::key_arena::KeyRef)), which the table is handed with its rows
/// ([`LentKeys`](crate::key_arena::LentKeys)), and not a buffer of the longest key: a key takes
/// the bytes it has, and gives them back when its row goes (`docs/c-abi-no-heap-pools.md`,
/// section 9.4). With `peer-row-pools`, a table a peer writes, keyed by the peer's ids or not, keeps
/// its rows where the session's open put them ([`RowSpace`](crate::row_pool::RowSpace)): in a pool
/// every face of the session shares, a session of one face among them, the table a list of the rows
/// it holds, at most its build capacity, so a face holds the rows its peer declared and not the most
/// it could (section 4.5). Without
/// it, a build of one face, those tables are inline at their build capacity, as the static
/// policy's are. A sequence a row holds of its own is lent from the arena by the row's maker: one
/// made by `Default` under this policy has no rows, no pool and no key arena, as a table the arena
/// lent nothing has none.
///
/// A set of tables keeps its columns as [`Region`]'s does: each a [`Span`] of the arena from the
/// set's handle, the arena's first byte ([`SetHandle`]), both written by the walk of the set's
/// description ([`lend_seqs`]), so one column body serves both policies and no column holds a
/// pointer. The set drops the values its columns hold, where they lie.
pub struct Lent;

impl Storage for Lent {
    const ENFORCES_CAPACITY: bool = true;
    const LENT_AT_OPEN: bool = true;
    const ROWS_STAY_APART: bool = true;
    const PEER_ROWS_INLINE: bool = !cfg!(feature = "peer-row-pools");
    const TAKEN: Taken = Taken::AtOpen;
    type Scratch = Static;
    type Seq<T, const N: usize> = LentSeq<T>;
    type SlotColumns<C: crate::slot_map::SlotCell, const N: usize> =
        crate::slot_map::SpanSlots<C, N>;
    type Layout = crate::slot_map::InSlot;
    type VecColumn<T, const N: usize> = SpanVec<T, N>;
    type Lend<R> = SetHandle;
    const ROWS_LENT_BY_SET: bool = true;
    fn lend_field<R, S>(at: SetHandle, _offset: usize) -> SetHandle {
        at
    }
    // A working text (a key being canonized) is on the stack; what a row keeps is its `Key`.
    type Text<const N: usize> = PlacedText<N>;
    type Key = crate::key_arena::KeyRef;
    type KeyLen = crate::caps::KeyLen;
    type Keys = crate::key_arena::LentKeys;
    type PeerStages = crate::session_tables::Present;
    type RefusedReplies = crate::session_tables::Present;
    #[cfg(not(test))]
    type OwnHandle = crate::session_tables::Absent;
    type PlanPresence = KeyPlans;
    // This crate's tests hand a lent side its own space by a handle, the tables they deliver into
    // keeping none of their own.
    #[cfg(test)]
    type OwnHandle = crate::session_tables::Present;
    // A span of a lent table addresses rows of an arena a host session may size past 64 KiB.
    type Offset = u32;
    #[cfg(feature = "peer-row-pools")]
    type Ids<V, const N: usize> = crate::id_map::PooledIdMap<V, N>;
    #[cfg(feature = "peer-row-pools")]
    type KeyIds<V> = Self::Ids<V, { crate::caps::MAX_PEER_KEYEXPR_ALIASES }>;
    #[cfg(feature = "peer-row-pools")]
    type DeclIds<V> = Self::Ids<V, { crate::caps::MAX_REMOTE_DECLS }>;
    #[cfg(feature = "peer-row-pools")]
    type Interests<T> = Self::Pooled<T, { crate::caps::MAX_INBOUND_SUB_INTERESTS }>;
    #[cfg(not(feature = "peer-row-pools"))]
    type Ids<V, const N: usize> = crate::id_map::FixedIdMap<V, N>;
    #[cfg(not(feature = "peer-row-pools"))]
    type KeyIds<V> = Self::Ids<V, { crate::caps::INLINE_KEY_ALIASES }>;
    #[cfg(not(feature = "peer-row-pools"))]
    type DeclIds<V> = Self::Ids<V, { crate::caps::INLINE_REMOTE_DECLS }>;
    #[cfg(not(feature = "peer-row-pools"))]
    type Interests<T> = Self::Pooled<T, { crate::caps::INLINE_SUB_INTERESTS }>;
    #[cfg(feature = "peer-row-pools")]
    type Pooled<T, const N: usize> = crate::row_pool::PooledRows<crate::row_pool::Seq<T>, N>;
    #[cfg(not(feature = "peer-row-pools"))]
    type Pooled<T, const N: usize> = BoundedVec<T, N, Static>;
    #[cfg(all(feature = "alloc", feature = "peer-row-pools"))]
    type Aliases = crate::id_map::IdAliases;
    #[cfg(all(feature = "alloc", not(feature = "peer-row-pools")))]
    type Aliases =
        crate::id_map::SeqAliases<Self::Pooled<(u64, u64), { crate::caps::INLINE_REMOTE_DECLS }>>;
    type Epoch = ();
    type HeapForm = core::convert::Infallible;
    #[cfg(feature = "storage-profile")]
    type Compose = crate::wireexpr_resolve::ComposeInline;

    #[inline(always)]
    fn when_grows<B: GrowsWith<Self>>(body: B) -> Result<B::Out, B> {
        Ok(body.run())
    }
}

/// The policy of storage a region the build laid out places: [`Lent`]'s rows, where the build's
/// layout puts them rather than an arena's walk. A session whose shape the build fixes is one
/// struct of its layers' tables and their rows, zeroed by the allocator in one block
/// ([`ZeroEmpty`]); each table set lends its tables the rows beside them for each operation
/// ([`SetHandle`]), written with each column's span by one walk of the session's description
/// ([`write_laid_out`]), at each table's bound. A [`BoundedVec`] of the policy holds no row
/// ([`NoRows`]).
///
/// The rows of a table lie outside the table, as [`Lent`]'s do, so a call that reads its row where
/// it lies, with the tables let go, is not reached by a `&mut` of the table. A row keeps its key in
/// the region's [`KeyArena`](crate::key_arena::KeyArena), as [`Lent`]'s does in the arena's. A table
/// a peer writes keeps its rows inline at its build capacity, as the static policy's do: the
/// region holds one face, so there is no pool to share. A key composed while a peer's message is
/// delivered is composed in the one row the session holds for it beside its own tables
/// (`ComposeInline`).
pub struct Region;

impl Storage for Region {
    const ENFORCES_CAPACITY: bool = true;
    const LENT_AT_OPEN: bool = true;
    const ROWS_STAY_APART: bool = true;
    const PEER_ROWS_INLINE: bool = true;
    const TAKEN: Taken = Taken::AtOpen;
    type Scratch = Static;
    type Seq<T, const N: usize> = NoRows<T>;
    type SlotColumns<C: crate::slot_map::SlotCell, const N: usize> =
        crate::slot_map::SpanSlots<C, N>;
    type Layout = crate::slot_map::InSlot;
    type VecColumn<T, const N: usize> = SpanVec<T, N>;
    type Lend<R> = SetHandle;
    const ROWS_LENT_BY_SET: bool = true;
    fn lend_field<R, S>(at: SetHandle, _offset: usize) -> SetHandle {
        at
    }
    type Text<const N: usize> = PlacedText<N>;
    type Key = crate::key_arena::KeyRef;
    type KeyLen = crate::caps::KeyLen;
    type Keys = crate::key_arena::LentKeys;
    type PeerStages = crate::session_tables::Absent;
    type RefusedReplies = crate::session_tables::Absent;
    type OwnHandle = crate::session_tables::Absent;
    type PlanPresence = KeyPlans;
    type Offset = u32;
    type Ids<V, const N: usize> = crate::id_map::FixedIdMap<V, N>;
    type KeyIds<V> = Self::Ids<V, { crate::caps::INLINE_KEY_ALIASES }>;
    type DeclIds<V> = Self::Ids<V, { crate::caps::INLINE_REMOTE_DECLS }>;
    type Interests<T> = Self::Pooled<T, { crate::caps::INLINE_SUB_INTERESTS }>;
    type Pooled<T, const N: usize> = BoundedVec<T, N, Static>;
    #[cfg(feature = "alloc")]
    type Aliases =
        crate::id_map::SeqAliases<Self::Pooled<(u64, u64), { crate::caps::INLINE_REMOTE_DECLS }>>;
    type Epoch = ();
    type HeapForm = core::convert::Infallible;
    #[cfg(feature = "storage-profile")]
    type Compose = crate::wireexpr_resolve::ComposeInline;

    #[inline(always)]
    fn when_grows<B: GrowsWith<Self>>(body: B) -> Result<B::Out, B> {
        Err(body)
    }
}

/// The handle a set of tables holds to the memory its tables' rows were lent in: what a set of the
/// [`Lent`] and the [`Region`] policies lends its tables their rows by ([`Storage::Lend`]). Its
/// first byte, of that memory's provenance (an arena's, the whole arena's, or a region's rows'),
/// written by the walk of the set's description ([`lend_seqs`], [`write_laid_out`]) and never made
/// from a reference to the set or to anything that holds it, so a row it reaches lies apart from
/// every `&mut` of a table: a call that reads its row where it lies, with the tables let go, is
/// reached by none. Each column holds where its rows lie from it ([`Span`]). All zero bytes are a
/// set lent nothing, whose tables hold no row and refuse every one.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SetHandle(Option<NonNull<u8>>);

impl SetHandle {
    /// The first byte of the memory the set's rows lie in, or none for a set lent nothing.
    pub fn get(self) -> Option<NonNull<u8>> {
        self.0
    }
}

// SAFETY: the handle reaches the rows its set's columns own, as a `Vec` owns its buffer; each
// column carries the type of its rows, so a set moves to another thread, or is shared, as its rows
// may be.
unsafe impl Send for SetHandle {}
// SAFETY: as `Send`.
unsafe impl Sync for SetHandle {}

// SAFETY: an `Option` of a `NonNull`, whose null is `None`: a set lent nothing.
unsafe impl ZeroEmpty for SetHandle {}

/// The policy of a sequence whose memory is taken from the allocator at its first value: made with
/// its count and no memory ([`BoundedVec::counted`]), it takes all its count's rows in
/// one allocation ([`FirstUse`](crate::on_use::FirstUse)), which never grows nor moves. So a row
/// stays where it was put, and a value past the count, or one the allocator refuses, is handed
/// back as one past [`Static`]'s `N` is. A sequence never used takes nothing.
///
/// Its holders are sequences of their own beside a session's tables: the queries a session of the
/// host runtime owes their Finals, and the reassembly chains of a table that grows with its peers.
/// A session's tables take their memory at the open ([`Lent`]).
#[cfg(feature = "alloc")]
pub struct OnUse;

#[cfg(feature = "alloc")]
impl Storage for OnUse {
    const ENFORCES_CAPACITY: bool = true;
    const LENT_AT_OPEN: bool = false;
    const ROWS_STAY_APART: bool = true;
    const PEER_ROWS_INLINE: bool = true;
    const TAKEN: Taken = Taken::AtFirstUse;
    type Scratch = Static;
    type Seq<T, const N: usize> = crate::on_use::FirstUse<T, N>;
    type SlotColumns<C: crate::slot_map::SlotCell, const N: usize> =
        crate::slot_map::OwnSlots<C, N, OnUse>;
    type Layout = crate::slot_map::Flat;
    type VecColumn<T, const N: usize> = BoundedVec<T, N, OnUse>;
    type Lend<R> = ();
    const ROWS_LENT_BY_SET: bool = false;
    fn lend_field<R, S>(_: (), _: usize) {}
    type Text<const N: usize> = PlacedText<N>;
    type Key = String;
    type KeyLen = u32;
    type Keys = InlineKeys;
    type PeerStages = crate::session_tables::Present;
    type RefusedReplies = crate::session_tables::Absent;
    type OwnHandle = crate::session_tables::Absent;
    type PlanPresence = KeyPlans;
    type Offset = u32;
    type Ids<V, const N: usize> = crate::id_map::FixedIdMap<V, N>;
    type KeyIds<V> = Self::Ids<V, { crate::caps::INLINE_KEY_ALIASES }>;
    type DeclIds<V> = Self::Ids<V, { crate::caps::INLINE_REMOTE_DECLS }>;
    type Interests<T> = Self::Pooled<T, { crate::caps::INLINE_SUB_INTERESTS }>;
    type Pooled<T, const N: usize> = BoundedVec<T, N, OnUse>;
    type Aliases =
        crate::id_map::SeqAliases<Self::Pooled<(u64, u64), { crate::caps::INLINE_REMOTE_DECLS }>>;
    type Epoch = ();
    type HeapForm = core::convert::Infallible;
    #[cfg(feature = "storage-profile")]
    type Compose = crate::wireexpr_resolve::ComposeInline;

    #[inline(always)]
    fn when_grows<B: GrowsWith<Self>>(body: B) -> Result<B::Out, B> {
        Ok(body.run())
    }
}

/// A policy whose tables put values in their own sequences: every policy but [`Region`], whose
/// sequences hold no row ([`NoRows`]). What a table that puts a value in a [`BoundedVec`] asks of
/// its policy, so a table of the region policy that would put one is refused by the compiler.
pub trait SeqsGrow: Storage {
    /// The policy's sequence, to put values in: [`Storage::Seq`] itself.
    type GrowSeq<T, const N: usize>: SeqGrow<T>;

    /// The sequence `seq`, to put values in.
    fn grow<T, const N: usize>(seq: &mut Self::Seq<T, N>) -> &mut Self::GrowSeq<T, N>;
}

/// A body that puts values in sequences of the policy `P`, or takes them out by their place, run
/// only where `P`'s sequences hold values ([`Storage::when_grows`]): what a body written once for every policy hands its policy
/// where it grows a table that only some policies fill (a match memory, a reply stage), so the
/// growing is written where the compiler knows `P` is [`SeqsGrow`].
pub trait GrowsWith<P: Storage>: Sized {
    /// What the body answers.
    type Out;

    /// Run the body.
    fn run(self) -> Self::Out
    where
        P: SeqsGrow;
}

/// The entry at `index` of `seq`, taken out ([`BoundedVec::take`]); the caller has checked that
/// the sequence holds one there.
struct TakeAt<'a, T, const N: usize, P: Storage> {
    seq: &'a mut P::Seq<T, N>,
    index: usize,
}

impl<T, const N: usize, P: Storage> GrowsWith<P> for TakeAt<'_, T, N, P> {
    type Out = T;

    fn run(self) -> T
    where
        P: SeqsGrow,
    {
        P::grow(self.seq).remove(self.index)
    }
}

#[cfg(feature = "alloc")]
impl SeqsGrow for Heap {
    type GrowSeq<T, const N: usize> = Vec<T>;

    #[inline(always)]
    fn grow<T, const N: usize>(seq: &mut Vec<T>) -> &mut Vec<T> {
        seq
    }
}

impl SeqsGrow for Static {
    type GrowSeq<T, const N: usize> = heapless::Vec<T, N>;

    #[inline(always)]
    fn grow<T, const N: usize>(seq: &mut heapless::Vec<T, N>) -> &mut heapless::Vec<T, N> {
        seq
    }
}

impl SeqsGrow for Lent {
    type GrowSeq<T, const N: usize> = LentSeq<T>;

    #[inline(always)]
    fn grow<T, const N: usize>(seq: &mut LentSeq<T>) -> &mut LentSeq<T> {
        seq
    }
}

#[cfg(feature = "alloc")]
impl SeqsGrow for OnUse {
    type GrowSeq<T, const N: usize> = crate::on_use::FirstUse<T, N>;

    #[inline(always)]
    fn grow<T, const N: usize>(
        seq: &mut crate::on_use::FirstUse<T, N>,
    ) -> &mut crate::on_use::FirstUse<T, N> {
        seq
    }
}

// SAFETY: heapless 0.8's `Vec` and `String`, both `ZeroEmpty`.
unsafe impl ZeroSeqs for Static {}
// SAFETY: a `LentSeq`, a `SpanVec` and a `SpanSlots`, spans and counts of no rows, and a
// `PlacedText`, all `ZeroEmpty`.
unsafe impl ZeroSeqs for Lent {}
// SAFETY: a `NoRows`, of no bytes, a `PlacedText`, as `Lent`'s, and a `SpanVec`, a span and a
// count of no rows.
unsafe impl ZeroSeqs for Region {}
// SAFETY: a `FirstUse` column, whose zero bytes are an empty column of the build's bound, and a
// `PlacedText`, both `ZeroEmpty`.
#[cfg(feature = "alloc")]
unsafe impl ZeroSeqs for OnUse {}
// SAFETY: its ids are a `FixedIdMap` and its pooled sequences a `BoundedVec` of the static policy,
// both `ZeroEmpty`; its key handle a `LentKeys` of none (`ZeroEmpty`); its epoch `()`.
unsafe impl ZeroTables for Region {}
// SAFETY: with `peer-row-pools` its ids and its aliases are each a `PooledIdMap` and its pooled
// sequences `PooledRows`, whose zero head is a table of a shared pool holding none (`ZeroEmpty`);
// without it, as `Region`'s. Its key handle and its epoch as `Region`'s.
unsafe impl ZeroTables for Lent {}

/// The policy this build's features choose, and the default of every container's
/// policy parameter: [`Heap`] when `alloc` is on and `bounded-heapless` is off.
#[cfg(all(feature = "alloc", not(feature = "bounded-heapless")))]
pub type Profile = Heap;

/// The policy this build's features choose, and the default of every container's
/// policy parameter: [`Static`] when `alloc` is off, or `bounded-heapless` is on.
#[cfg(any(not(feature = "alloc"), feature = "bounded-heapless"))]
pub type Profile = Static;

#[cfg(feature = "alloc")]
impl<T> SeqBacking<T> for Vec<T> {
    #[inline(always)]
    fn empty() -> Self {
        Vec::new()
    }

    fn as_slice(&self) -> &[T] {
        Vec::as_slice(self)
    }

    fn as_mut_slice(&mut self) -> &mut [T] {
        Vec::as_mut_slice(self)
    }

    fn free_slots(&self) -> usize {
        usize::MAX
    }

    fn pop(&mut self) -> Option<T> {
        Vec::pop(self)
    }

    fn retain<F: FnMut(&T) -> bool>(&mut self, keep: F) {
        Vec::retain(self, keep);
    }

    fn clear(&mut self) {
        Vec::clear(self);
    }

    fn truncate(&mut self, len: usize) {
        Vec::truncate(self, len);
    }
}

#[cfg(feature = "alloc")]
/// The heap's sequence asks the heap for each row's room, so a heap with none refuses the row as
/// a fixed sequence refuses one past its capacity, and the sequence is left as it was.
impl<T> SeqGrow<T> for Vec<T> {
    fn remove(&mut self, index: usize) -> T {
        Vec::remove(self, index)
    }
    fn make_room(&mut self) -> bool {
        self.try_reserve(1).is_ok()
    }
    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>> {
        push_heap_row_or_back(self, value)
    }
    fn push_with<F: FnOnce() -> T>(&mut self, make: F) -> bool {
        if self.try_reserve(1).is_err() {
            return false;
        }
        push_heap_row(self, make()).is_ok()
    }
    unsafe fn push_in_place(
        &mut self,
        write: impl FnOnce(&mut core::mem::MaybeUninit<T>),
    ) -> Option<&mut T> {
        if self.try_reserve(1).is_err() {
            return None;
        }
        let len = self.len();
        write(self.spare_capacity_mut().first_mut()?);
        // SAFETY: the caller's contract: `write` left a whole value in the first cell past the
        // length.
        unsafe { self.set_len(len.saturating_add(1)) };
        self.last_mut()
    }
    fn resize(&mut self, len: usize, fill: T) -> Result<(), CapacityFull<()>>
    where
        T: Clone,
    {
        if len <= self.len() {
            self.truncate(len);
            return Ok(());
        }
        // All the room first, so a refusal leaves the sequence as it was.
        self.try_reserve(len.saturating_sub(self.len()))
            .map_err(|_| CapacityFull(()))?;
        while self.len() < len {
            push_heap_row(self, fill.clone())?;
        }
        Ok(())
    }
    fn extend_from_slice(&mut self, src: &[T]) -> Result<(), CapacityFull<()>>
    where
        T: Copy,
    {
        self.try_reserve(src.len()).map_err(|_| CapacityFull(()))?;
        let len = self.len();
        // SAFETY: room for `src.len()` rows past the length was reserved above; they are copied
        // there and the length set after them, and a `Copy` row needs no drop.
        unsafe {
            core::ptr::copy_nonoverlapping(src.as_ptr(), self.as_mut_ptr().add(len), src.len());
            self.set_len(len.saturating_add(src.len()));
        }
        Ok(())
    }
}

impl<T, const N: usize> SeqBacking<T> for heapless::Vec<T, N> {
    #[inline(always)]
    fn empty() -> Self {
        heapless::Vec::new()
    }

    fn as_slice(&self) -> &[T] {
        heapless::Vec::as_slice(self)
    }

    fn as_mut_slice(&mut self) -> &mut [T] {
        heapless::Vec::as_mut_slice(self)
    }

    fn free_slots(&self) -> usize {
        // A `heapless::Vec` never holds more than `N`.
        N.wrapping_sub(self.len())
    }

    fn pop(&mut self) -> Option<T> {
        heapless::Vec::pop(self)
    }

    fn retain<F: FnMut(&T) -> bool>(&mut self, keep: F) {
        heapless::Vec::retain(self, keep);
    }

    fn clear(&mut self) {
        heapless::Vec::clear(self);
    }

    fn truncate(&mut self, len: usize) {
        heapless::Vec::truncate(self, len);
    }
}

impl<T, const N: usize> SeqGrow<T> for heapless::Vec<T, N> {
    fn remove(&mut self, index: usize) -> T {
        heapless::Vec::remove(self, index)
    }
    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>> {
        heapless::Vec::push(self, value).map_err(CapacityFull)
    }
    unsafe fn push_in_place(
        &mut self,
        write: impl FnOnce(&mut core::mem::MaybeUninit<T>),
    ) -> Option<&mut T> {
        let len = self.len();
        if len == N {
            return None;
        }
        // SAFETY: `len < N`, so the slot at `len` is inside the buffer and holds no value; a
        // `MaybeUninit<T>` has the layout of `T`.
        write(unsafe {
            &mut *self
                .as_mut_ptr()
                .add(len)
                .cast::<core::mem::MaybeUninit<T>>()
        });
        // SAFETY: the caller's contract: `write` left a whole value in the slot.
        unsafe { self.set_len(len.wrapping_add(1)) };
        self.last_mut()
    }
    fn push_with<F: FnOnce() -> T>(&mut self, make: F) -> bool {
        let len = self.len();
        if len == N {
            return false;
        }
        // SAFETY: `len < N`, so the slot at `len` is inside the buffer and holds no value; it is
        // written whole before the length covers it, and `make` panicking leaves both as they were.
        unsafe {
            self.as_mut_ptr().add(len).write(make());
            self.set_len(len.wrapping_add(1));
        }
        true
    }
    fn resize(&mut self, len: usize, fill: T) -> Result<(), CapacityFull<()>>
    where
        T: Clone,
    {
        // Checked here rather than left to `resize`, so the refusal is the
        // declared bound `N` and not whatever the backing happens to have room
        // for.
        if len > N {
            return Err(CapacityFull(()));
        }
        heapless::Vec::resize(self, len, fill).map_err(|_| CapacityFull(()))
    }
    fn extend_from_slice(&mut self, src: &[T]) -> Result<(), CapacityFull<()>>
    where
        T: Copy,
    {
        let len = self.len();
        let Some(end) = append_end::<N>(len, src.len()) else {
            return Err(CapacityFull(()));
        };
        // SAFETY: the values are written into the buffer's room past its length, checked above,
        // and the length is set after them; `T: Copy` has no drop and is copied bitwise.
        unsafe {
            core::ptr::copy_nonoverlapping(src.as_ptr(), self.as_mut_ptr().add(len), src.len());
            self.set_len(end);
        }
        Ok(())
    }
}

#[cfg(feature = "alloc")]
impl TextBacking for String {
    #[inline(always)]
    fn empty() -> Self {
        String::new()
    }

    fn as_str(&self) -> &str {
        String::as_str(self)
    }

    fn push_str(&mut self, s: &str) -> Result<(), CapacityFull<()>> {
        push_heap_text(self, s)
    }

    fn push(&mut self, c: char) -> Result<(), CapacityFull<char>> {
        push_heap_text(self, c.encode_utf8(&mut [0u8; 4])).map_err(|_| CapacityFull(c))
    }

    fn clear(&mut self) {
        String::clear(self);
    }
}

/// Append `s` to `text` with one copy, all or nothing: refused, `text` is left as it was.
/// heapless's own `push_str` appends a byte at a time, a loop each caller inlines; every heapless
/// text of the crate appends through this instead.
#[inline]
pub fn push_text<const N: usize>(
    text: &mut heapless::String<N>,
    s: &str,
) -> Result<(), CapacityFull<()>> {
    // SAFETY: what is appended is a whole `str`, so the text stays UTF-8, and `push_bytes` writes
    // all of it or none.
    push_bytes(unsafe { text.as_mut_vec() }, s.as_bytes())
}

/// Where an append of `add` bytes to a heapless buffer of capacity `N` that holds `len` ends, or
/// `None` when the buffer has no room for it: the one room check of [`push_bytes`], which a reader
/// that refuses what such a buffer would not keep asks too.
#[inline]
pub const fn append_end<const N: usize>(len: usize, add: usize) -> Option<usize> {
    match len.checked_add(add) {
        Some(end) if end <= N => Some(end),
        _ => None,
    }
}

/// Append `s` to `bytes` with one copy, all or nothing: refused, `bytes` is left as it was.
/// heapless's own `extend_from_slice` and `from_slice` copy a byte at a time, a loop each caller
/// inlines; every heapless byte buffer of the crate, and every heapless text through
/// [`push_text`], appends through this instead.
#[inline]
pub fn push_bytes<const N: usize>(
    bytes: &mut heapless::Vec<u8, N>,
    s: &[u8],
) -> Result<(), CapacityFull<()>> {
    let len = bytes.len();
    let Some(end) = append_end::<N>(len, s.len()) else {
        return Err(CapacityFull(()));
    };
    // SAFETY: the bytes are written into the buffer's room past its length, checked above, and
    // the length is set after them; `u8` needs no drop, so nothing is lost if the length is not.
    unsafe {
        core::ptr::copy_nonoverlapping(s.as_ptr(), bytes.as_mut_ptr().add(len), s.len());
        bytes.set_len(end);
    }
    Ok(())
}

/// Append `s` to `bytes` on the heap with one copy, all or nothing: refused, `bytes` is left as
/// it was. The room is asked of the heap with `try_reserve`, so a full heap is a refusal the caller
/// answers, where `Vec::extend_from_slice` would end the program; every heap text and byte buffer
/// of the crate that a door appends to appends through this.
#[cfg(feature = "alloc")]
// Out of line: each heap text and buffer a door appends to inlined the reserve and the copy.
#[inline(never)]
pub fn push_heap_bytes(bytes: &mut Vec<u8>, s: &[u8]) -> Result<(), CapacityFull<()>> {
    bytes.try_reserve(s.len()).map_err(|_| CapacityFull(()))?;
    let len = bytes.len();
    // SAFETY: room for `s.len()` bytes past the length was reserved above; the bytes are written
    // there and the length set after them, and `u8` needs no drop.
    unsafe {
        core::ptr::copy_nonoverlapping(s.as_ptr(), bytes.as_mut_ptr().add(len), s.len());
        bytes.set_len(len.saturating_add(s.len()));
    }
    Ok(())
}

/// [`push_heap_bytes`] for a heap text: `s` appended whole, or refused with `text` as it was.
#[cfg(feature = "alloc")]
pub fn push_heap_text(text: &mut String, s: &str) -> Result<(), CapacityFull<()>> {
    // SAFETY: what is appended is a whole `str`, so the text stays UTF-8, and `push_heap_bytes`
    // writes all of it or none.
    push_heap_bytes(unsafe { text.as_mut_vec() }, s.as_bytes())
}

/// A copy of `s` on the heap of its own, or `None` when the heap has no room for it.
#[cfg(feature = "alloc")]
// Out of line: every text and buffer a door copies inlined an empty one and its refusal.
#[inline(never)]
pub fn heap_copy(s: &[u8]) -> Option<Vec<u8>> {
    let mut copy = Vec::new();
    push_heap_bytes(&mut copy, s).ok()?;
    Some(copy)
}

/// [`heap_copy`] of a text: a heap text of its own holding `s`, or `None` when the heap has no
/// room for it.
#[cfg(feature = "alloc")]
pub fn heap_text_copy(s: &str) -> Option<String> {
    // SAFETY: the bytes of a whole `str`, all of them.
    heap_copy(s.as_bytes()).map(|copy| unsafe { String::from_utf8_unchecked(copy) })
}

/// Overwrite `text`, and all the room it was given, and leave it empty: a secret's last holder's
/// act on it, before its memory is given back.
#[cfg(feature = "alloc")]
pub fn wipe_text(text: &mut String) {
    zeroize::Zeroize::zeroize(text);
}

/// Append `value` to `rows` on the heap, or drop it when the heap has no room for one more row.
/// The room is asked with `try_reserve` and the row written into it, so the append has no path that
/// ends the program, where `Vec::push` growing would; every heap sequence of the crate that a door
/// grows by a row grows through this, or through [`push_heap_row_or_back`].
// A refused row is dropped here, where it stands: handed back, each type's body kept a second way
// out for the whole row, and each caller a place for it and a drop of it.
#[cfg(feature = "alloc")]
pub fn push_heap_row<T>(rows: &mut Vec<T>, value: T) -> Result<(), CapacityFull<()>> {
    rows.try_reserve(1).map_err(|_| CapacityFull(()))?;
    // SAFETY: room for one more row was reserved above.
    unsafe { write_next_row(rows, value) };
    Ok(())
}

/// [`push_heap_row`] for a caller that has an act to make on a row the heap has no room for, such
/// as the wipe of a secret: the row is handed back.
#[cfg(feature = "alloc")]
pub fn push_heap_row_or_back<T>(rows: &mut Vec<T>, value: T) -> Result<(), CapacityFull<T>> {
    if rows.try_reserve(1).is_err() {
        return Err(CapacityFull(value));
    }
    // SAFETY: room for one more row was reserved above.
    unsafe { write_next_row(rows, value) };
    Ok(())
}

/// Write `value` past the last of `rows`, in the room reserved for it.
///
/// # Safety
/// `rows` has room for one more row than it holds.
#[cfg(feature = "alloc")]
#[inline(always)]
unsafe fn write_next_row<T>(rows: &mut Vec<T>, value: T) {
    let len = rows.len();
    // SAFETY: the caller's contract: the cell at the length is within the allocation and holds no
    // row, and the length covers it once it is written.
    unsafe {
        rows.as_mut_ptr().add(len).write(value);
        rows.set_len(len.saturating_add(1));
    }
}

/// `text` as a C string on the heap, its NUL laid in the one block it takes: `None` where the heap
/// has no room for it, or where `text` holds a NUL, which ends a C string.
#[cfg(feature = "alloc")]
pub fn heap_c_string(text: &[u8]) -> Option<alloc::ffi::CString> {
    let mut held = heap_rows(text.len().saturating_add(1)).ok()?;
    push_heap_bytes(&mut held, text).ok()?;
    push_heap_bytes(&mut held, &[0]).ok()?;
    alloc::ffi::CString::from_vec_with_nul(held).ok()
}

/// Place `value` at `at` in `rows` on the heap, the rows from `at` moved one down, or hand it
/// back when the heap has no room for one more row or `at` is past the last row. A sorted heap
/// sequence takes a row in its place through this, where `Vec::insert` would end the program on
/// a refusal and assert the index.
#[cfg(feature = "alloc")]
pub fn insert_heap_row<T>(rows: &mut Vec<T>, at: usize, value: T) -> Result<(), CapacityFull<T>> {
    let len = rows.len();
    if at > len || rows.try_reserve(1).is_err() {
        return Err(CapacityFull(value));
    }
    // SAFETY: `at <= len` and room for one more row was reserved above, so the rows from `at` are
    // moved within the allocation to free the cell at `at`, which `value` is written into, and
    // the length then covers the one row more.
    unsafe {
        let cell = rows.as_mut_ptr().add(at);
        core::ptr::copy(cell, cell.add(1), len.wrapping_sub(at));
        core::ptr::write(cell, value);
        rows.set_len(len.saturating_add(1));
    }
    Ok(())
}

/// No rows yet and room for `rows` of them, so as many pushes ask the heap for nothing:
/// `Vec::with_capacity` with no path that ends the program.
#[cfg(feature = "alloc")]
pub fn heap_rows<T>(rows: usize) -> Result<Vec<T>, CapacityFull<()>> {
    let block = rows_block(core::alloc::Layout::new::<T>(), rows).ok_or(CapacityFull(()))?;
    // SAFETY: the block is the global heap's, of `rows` rows of `T`'s own layout, or an aligned
    // address of none where those rows are of no bytes; none of them is written, as the length says.
    Ok(unsafe { Vec::from_raw_parts(block.cast::<T>().as_ptr(), 0, rows) })
}

/// A block of the heap for `rows` rows, each laid out as `row`, the layout of a type: `None` where
/// the heap refuses it or the rows are more than an address space holds, and an address that is
/// aligned and of no block where they are of no bytes.
// The layout is a value and this stands out of line, so every type's rows are asked for by one body.
#[cfg(feature = "alloc")]
#[inline(never)]
fn rows_block(row: core::alloc::Layout, rows: usize) -> Option<NonNull<u8>> {
    // A type's size is a multiple of its alignment, so its rows lie side by side with no gap.
    let bytes = row.size().checked_mul(rows)?;
    let layout = core::alloc::Layout::from_size_align(bytes, row.align()).ok()?;
    if bytes == 0 {
        return Some(row.dangling_ptr());
    }
    wz_heap::take_block(layout, false)
}

/// What `make` answers in a box of its own: `Box::new` with no path that ends the program. The
/// box's place is taken first, so a refusal runs no `make` and what it answers is written where it
/// stays.
#[cfg(feature = "alloc")]
#[inline]
pub fn heap_box<T>(make: impl FnOnce() -> T) -> Result<alloc::boxed::Box<T>, CapacityFull<()>> {
    let layout = core::alloc::Layout::new::<T>();
    let place = if layout.size() == 0 {
        NonNull::dangling()
    } else {
        wz_heap::take_block(layout, false)
            .ok_or(CapacityFull(()))?
            .cast::<T>()
    };
    // SAFETY: the place is a `T`'s, aligned and held by nothing else, written here before the box
    // reads it; a block is the global allocator's at that layout, as a box's is, and a value of no
    // bytes has none.
    unsafe {
        place.as_ptr().write(make());
        Ok(alloc::boxed::Box::from_raw(place.as_ptr()))
    }
}

impl<const N: usize> TextBacking for heapless::String<N> {
    #[inline(always)]
    fn empty() -> Self {
        heapless::String::new()
    }

    fn as_str(&self) -> &str {
        heapless::String::as_str(self)
    }

    fn push_str(&mut self, s: &str) -> Result<(), CapacityFull<()>> {
        push_text(self, s)
    }

    fn push(&mut self, c: char) -> Result<(), CapacityFull<char>> {
        heapless::String::push(self, c).map_err(|_| CapacityFull(c))
    }

    fn clear(&mut self) {
        heapless::String::clear(self);
    }
}

/// Capacity-generic owned sequence. See the [module docs](self) for the
/// `Heap` vs [`Static`] policy contract.
// Transparent, so a layout's description finds a table's sequence where it finds the table.
#[repr(transparent)]
pub struct BoundedVec<T, const N: usize, P: Storage = Profile> {
    inner: P::Seq<T, N>,
}

// SAFETY: a `BoundedVec` is its policy's sequence alone, whose zero bytes are a sequence of no rows.
unsafe impl<T, const N: usize, P: Storage> ZeroEmpty for BoundedVec<T, N, P> where
    P::Seq<T, N>: ZeroEmpty
{
}

impl<T, const N: usize> BoundedVec<T, N, Lent> {
    /// The `room` rows at `base`, a span an arena lent, none of them holding a value yet: the
    /// table `Arena::lend` hands out, made by the caller that lent the span itself.
    ///
    /// # Safety
    /// `base` is aligned for `T`, and the `room` rows of `T` from it are valid for reads and
    /// writes, hold no value and are used by nothing else for as long as the table lives.
    pub(crate) const unsafe fn lent_over(base: NonNull<T>, room: u32) -> Self {
        // SAFETY: the caller's contract, which is `LentSeq::lent`'s.
        let inner = unsafe { LentSeq::lent(base, room) };
        Self { inner }
    }

    /// The table over the `M` rows at `places`, rows a region the build lays out keeps beside
    /// the table instead of an arena's span: `room` of them, at most the rows there, the build's
    /// ceiling `N` and what a lent table counts.
    ///
    /// # Safety
    /// `places` is aligned and valid for reads and writes, holds no value, and is reached by
    /// nothing but the table for as long as it lives.
    pub unsafe fn placed_over<const M: usize>(
        places: NonNull<[core::mem::MaybeUninit<T>; M]>,
        room: usize,
    ) -> Self {
        let room = room.min(M).min(N).min(u32::MAX as usize) as u32;
        // SAFETY: the caller's contract, for no more rows than lie at `places`: an array of
        // `MaybeUninit<T>` is laid out as as many rows of `T`.
        unsafe { Self::lent_over(places.cast::<T>(), room) }
    }
}

/// Where one pin of a table puts the calls it begins (`SessionTables::pin_subscribers`): how
/// many more fit, and each one put after the last.
pub trait PinRoom<T> {
    /// How many more values are guaranteed to fit.
    fn room_left(&self) -> usize;

    /// Put `value` after the last; handed back where none fits.
    fn put(&mut self, value: T) -> Result<(), T>;
}

impl<T, const N: usize, P: SeqsGrow> PinRoom<T> for BoundedVec<T, N, P> {
    fn room_left(&self) -> usize {
        self.free_slots()
    }

    fn put(&mut self, value: T) -> Result<(), T> {
        self.push(value).map_err(|CapacityFull(value)| value)
    }
}

/// Room for at most `N` calls one pin begins, taken in the order it put them ([`Self::take`]) as
/// the walk that makes them goes: a table of the static policy whose rows are written only as calls
/// are put in. Made in the frame of every delivery, so its rows are left unwritten where a
/// `heapless::Vec` of the same rows is written whole by its empty value: a hundred calls of sixteen
/// bytes, about 100 instructions of `memset` for every sample handed.
///
/// Its counts lie first and every walk reads the calls through them, so no walk is compiled against
/// `N`: only [`PinRoom::put`] asks the room, as a value read from memory ([`room`]). A table of one
/// call is walked by the code a table of a hundred is (R4800: a capacity is data, not code).
// `repr(C)`: the counts lie first, at the same offsets for every `N`.
#[repr(C)]
pub struct PinnedCalls<T, const N: usize> {
    /// The calls put since the walk last took them all: the first rows of the storage.
    put: usize,
    /// How many of those the walk took, the first of them.
    taken: usize,
    rows: [core::mem::MaybeUninit<T>; N],
}

impl<T, const N: usize> PinnedCalls<T, N> {
    /// The calls the room holds, read off its type: what a bound derived from the storage reads.
    pub const ROWS: usize = N;

    /// No calls, with nothing of the rows written.
    #[inline(always)]
    pub fn new() -> Self {
        Self {
            put: 0,
            taken: 0,
            rows: [const { core::mem::MaybeUninit::uninit() }; N],
        }
    }

    /// How many calls it holds: put and not yet taken.
    pub fn len(&self) -> usize {
        self.put.saturating_sub(self.taken)
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The call it holds, where it holds one alone.
    pub fn only(&self) -> Option<&T> {
        if self.len() != 1 {
            return None;
        }
        self.first()
    }

    /// The first call put and not yet taken, left in the room: read while the call is made, so a
    /// call begun and not yet ended is one the room holds, whatever its maker comes to.
    pub fn first(&self) -> Option<&T> {
        if self.taken >= self.put {
            return None;
        }
        // SAFETY: the rows from `taken` to `put` were written by `put` and not taken since, as
        // `Self::take` reads them, and `taken` is one of them, being below `put`.
        Some(unsafe { &*self.rows.as_ptr().cast::<T>().add(self.taken) })
    }

    /// Take the first call put and not yet taken, in the order the pin put them; `None` once every
    /// call is taken. The one taken last leaves the storage empty again for the next pin.
    pub fn take(&mut self) -> Option<T> {
        if self.taken >= self.put {
            return None;
        }
        let at = self.taken;
        self.taken = at.saturating_add(1);
        if self.taken == self.put {
            self.put = 0;
            self.taken = 0;
        }
        // SAFETY: `at` was below `put`, which is at most the room `put` was checked against, `N`,
        // so the row lies in the storage; the rows from `taken` to `put` were written by `put`
        // and not taken since, and the counts cover this one no more, so it is read once and
        // dropped by nothing else.
        Some(unsafe { self.rows.as_ptr().cast::<T>().add(at).read() })
    }
}

impl<T, const N: usize> Default for PinnedCalls<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, const N: usize> PinRoom<T> for PinnedCalls<T, N> {
    fn room_left(&self) -> usize {
        room::<N>().saturating_sub(self.put)
    }

    fn put(&mut self, value: T) -> Result<(), T> {
        if self.put >= room::<N>() {
            return Err(value);
        }
        // SAFETY: `put` is below the room, `N`, so the row lies in the storage, and it holds no
        // value: the rows from `put` on were never written or were taken.
        unsafe {
            self.rows
                .as_mut_ptr()
                .cast::<T>()
                .add(self.put)
                .write(value)
        };
        // Below `N`, checked above.
        self.put = self.put.saturating_add(1);
        Ok(())
    }
}

impl<T, const N: usize> Drop for PinnedCalls<T, N> {
    fn drop(&mut self) {
        if !core::mem::needs_drop::<T>() {
            return;
        }
        let held = self.len();
        let first = self.taken;
        self.put = 0;
        self.taken = 0;
        // SAFETY: the `held` rows from `first` were written by `put` and not taken, `size_of::<T>()`
        // apart, and no count covers them now, so each is dropped once, by `drop_row::<T>`.
        unsafe {
            drop_rows(
                self.rows.as_mut_ptr().cast::<T>().add(first).cast::<u8>(),
                held,
                core::mem::size_of::<T>(),
                drop_row::<T>,
            );
        }
    }
}

// The `const` constructors are written per concrete policy, because a `const fn`
// cannot call a trait function and a trait constant would be materialised at every
// use (see [`SeqBacking::empty`]). Generic code constructs through `Default`.
impl<T, const N: usize> BoundedVec<T, N, Static> {
    /// An empty table of the static policy. `const`, so a registry may hold it in
    /// a `const`/`static` slot.
    pub const fn new_static() -> Self {
        Self {
            inner: heapless::Vec::new(),
        }
    }
}

#[cfg(feature = "alloc")]
impl<T, const N: usize> BoundedVec<T, N, OnUse> {
    /// A table of at most `rows` values, held to the build's `N`, that takes no memory until its
    /// first value and then all of its rows at once. `Default` makes one of `N`.
    pub const fn counted(rows: usize) -> Self {
        Self {
            inner: crate::on_use::FirstUse::counted(rows),
        }
    }

    /// Whether the table took its rows.
    pub fn holds_rows(&self) -> bool {
        self.inner.holds_rows()
    }

    /// The most values the table holds: the rows it was counted with, held to the build's `N`.
    pub fn count(&self) -> usize {
        self.inner.count()
    }
}

#[cfg(feature = "alloc")]
impl<T, const N: usize> BoundedVec<T, N, Heap> {
    /// An empty table of the heap policy. `const`, as [`Self::new_static`] is.
    pub const fn new_heap() -> Self {
        Self { inner: Vec::new() }
    }

    /// The table of the heap policy over `rows`, the heap's room they hold kept: a table whose
    /// rows are reserved before it is made.
    pub fn from_heap(rows: Vec<T>) -> Self {
        Self { inner: rows }
    }

    /// The rows the heap holds room for, held or not.
    #[cfg(test)]
    pub(crate) fn heap_room(&self) -> usize {
        self.inner.capacity()
    }
}

impl<T, const N: usize> BoundedVec<T, N, Profile> {
    /// An empty table of this build's profile. `const` on both policies so a
    /// registry may hold a `BoundedVec` in a `const`/`static` slot. Defined for
    /// the profile alone, so `BoundedVec::new()` names its policy by itself.
    #[cfg(all(feature = "alloc", not(feature = "bounded-heapless")))]
    pub const fn new() -> Self {
        Self::new_heap()
    }

    /// An empty table of this build's profile. See the heap form.
    #[cfg(any(not(feature = "alloc"), feature = "bounded-heapless"))]
    pub const fn new() -> Self {
        Self::new_static()
    }
}

impl<T, const N: usize, P: Storage> BoundedVec<T, N, P> {
    /// The rows the list is sized for, read off its type: what a bound derived from the storage
    /// reads.
    pub const ROWS: usize = N;

    /// The declared logical capacity `N`. Advisory on `Heap` (AP may exceed
    /// it); the hard limit `push` enforces on [`Static`]; on [`Lent`] the ceiling of the rows the
    /// table was lent, which `push` enforces.
    pub const fn capacity(&self) -> usize {
        N
    }

    /// How many more pushes are guaranteed to succeed: `N - len` on [`Static`],
    /// the rows lent less `len` on [`Lent`], and `usize::MAX` on `Heap`, where no push fails.
    ///
    /// For a caller that stages a group of entries which is only correct
    /// WHOLE (a reply chain and its terminating `Final`): checking room for
    /// the whole group first is what lets it refuse the group instead of
    /// staging half of it.
    pub fn free_slots(&self) -> usize {
        self.inner.free_slots()
    }

    /// Whether the next push is taken, its room made now where the policy takes a table's memory at
    /// its first value ([`SeqGrow::make_room`]).
    pub fn make_room(&mut self) -> bool
    where
        P: SeqsGrow,
    {
        P::grow(&mut self.inner).make_room()
    }

    /// Append `value`. On `Heap` this returns `Err(CapacityFull(value))` only when the heap
    /// has no room for the row; on [`Static`] once `N` entries are present.
    pub fn push(&mut self, value: T) -> Result<(), CapacityFull<T>>
    where
        P: SeqsGrow,
    {
        P::grow(&mut self.inner).push(value)
    }

    /// Append the value `make` returns, built where the table keeps it, and say whether there
    /// was room (`make` is not called when there is none). For an element that is large: handed
    /// to [`Self::push`] it is a value in the caller's frame and then a second one in `push`'s.
    pub fn push_with<F: FnOnce() -> T>(&mut self, make: F) -> bool
    where
        P: SeqsGrow,
    {
        P::grow(&mut self.inner).push_with(make)
    }

    /// The next row, for `write` to build a value in where the table keeps it, counted as held
    /// once `write` returns, and the value built; `None`, `write` not called, when the table holds
    /// every row it may, or its policy takes its rows now and the allocator refuses them. For a
    /// value too large to be one of its own in a frame, which [`Self::push_with`] does not promise.
    ///
    /// # Safety
    /// `write` leaves a whole `T` in the row it is handed, and does not unwind.
    pub unsafe fn push_in_place(
        &mut self,
        write: impl FnOnce(&mut core::mem::MaybeUninit<T>),
    ) -> Option<&mut T>
    where
        P: SeqsGrow,
    {
        // SAFETY: the caller's contract, which is the sequence's.
        unsafe { P::grow(&mut self.inner).push_in_place(write) }
    }

    /// Remove and return the last entry, if any.
    pub fn pop(&mut self) -> Option<T> {
        self.inner.pop()
    }

    /// Remove and return the entry at `index`, the entries after it moving down so the order
    /// holds. A table whose index is its declaration order (a replay walks it by position) keeps
    /// it. Panics when `index` is out of bounds, as `Vec::remove` does. Only a policy whose
    /// sequences hold values has a place to take one from ([`SeqsGrow`]).
    pub fn remove(&mut self, index: usize) -> T
    where
        P: SeqsGrow,
    {
        P::grow(&mut self.inner).remove(index)
    }

    /// [`Self::remove`] for a table of any policy: the entry at `index`, taken out with the entries
    /// after it moving down, or `None` where there is none, past the end and in a table of the
    /// region policy, which holds none ([`NoRows`]).
    pub fn take(&mut self, index: usize) -> Option<T> {
        if index >= self.len() {
            return None;
        }
        P::when_grows(TakeAt::<T, N, P> {
            seq: &mut self.inner,
            index,
        })
        .ok()
    }

    /// Retain only the entries for which `keep` returns `true`,
    /// preserving order. The registries use this for `undeclare`
    /// (drop the entry whose id matches).
    pub fn retain<F>(&mut self, keep: F)
    where
        F: FnMut(&T) -> bool,
    {
        self.inner.retain(keep);
    }

    /// Remove all entries, keeping the allocated/declared capacity.
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    /// Take the next element for which `extract` is true out of the table, scanning from
    /// `*at`: the element is removed from `self` and returned, and `*at` stays where it
    /// was, since the element after it now stands there; `None` once the scan has passed
    /// the last element. `extract` receives `&mut T`, so it may mutate an element before
    /// deciding (e.g. decrement a counter and extract on reaching zero), and an element it
    /// declines keeps what it did to it. Order is the table's.
    ///
    /// This is the no-alloc *take-then-fire* seam the pending-table registries share (the
    /// reply and liveliness-get `sweep_timed_out` / `fire_final_for` / `finish_all` bodies):
    /// the borrow checker forbids firing a captured callback while a `&mut self.pending`
    /// iteration is live, so the caller takes one entry out here, fires it, and asks for the
    /// next. The entry is out of the table before its callback runs, so a panicking callback
    /// cannot leave a half-swept entry behind.
    ///
    /// ONE ENTRY AT A TIME, which is the point of the shape. The form this replaced
    /// (`drain_partition`) returned every extracted entry as a table of its own, by value,
    /// and the caller moved each of them out again to fire it: the frame of the function held
    /// the table, the copy being built and the entry, a few times the size of the table. A
    /// table of entries that each hold a sink and a keyexpr is kilobytes, and the frame sat on
    /// the path of every event of a node that asks (3,696 bytes on the kit's asking client,
    /// the largest frame of its stack chain). A scan that keeps one entry holds one.
    ///
    /// In place: the rest of the table stays where it is, so it keeps the storage it has (a
    /// heap table is not rebuilt, and its next push does not allocate).
    pub fn take_next_where<F>(&mut self, at: &mut usize, mut extract: F) -> Option<T>
    where
        F: FnMut(&mut T) -> bool,
    {
        while let Some(entry) = self.inner.as_mut_slice().get_mut(*at) {
            if extract(entry) {
                return self.take(*at);
            }
            // Below the table's length, so the next place does not wrap.
            *at = at.wrapping_add(1);
        }
        None
    }
}

/// Byte-specific, because the caller is a FILLER rather than a pusher.
impl<const N: usize, P: Storage> BoundedVec<u8, N, P> {
    /// Shorten to `len`, dropping the tail. No-op when already shorter.
    ///
    /// The counterpart to [`Self::grow_for_fill`]: a filler that used less
    /// than it reserved gives the remainder back through here, so the two
    /// calls together leave exactly what was written.
    pub fn truncate(&mut self, len: usize) {
        self.inner.truncate(len);
    }

    /// Materialise `want` more bytes at the end and hand back exactly those,
    /// for a writer that fills them IN PLACE -- a socket read, a DMA
    /// completion -- rather than pushing one byte at a time.
    ///
    /// This is the shape [`Self::push`] cannot be. A filler that writes
    /// through a `&mut [u8]` needs the bytes to EXIST before it runs and
    /// reports how many it actually used only afterwards, so the sequence is
    /// grow -> fill -> truncate rather than push-per-byte. It is the same seam
    /// `wz-link-lwip`'s `RxSlots::buf` opens over a pool slot; this is the
    /// heap-backed half, so one staging trait can serve both.
    ///
    /// TAKES A LENGTH rather than handing back the declared capacity, and that
    /// is the load-bearing choice: this type's contract is that a live
    /// collection costs what it actually staged, and returning an `N`-wide
    /// slice would force zero-filling to `N` and break exactly the property
    /// that makes the heap backing cheap. The cost here is `want`.
    ///
    /// The two policies differ the same way [`Self::push`] documents: `N` is
    /// advisory on `Heap` (AP may exceed it) and a hard limit on [`Static`],
    /// where passing it returns `CapacityFull` rather than growing.
    pub fn grow_for_fill(&mut self, want: usize) -> Result<&mut [u8], CapacityFull<()>>
    where
        P: SeqsGrow,
    {
        let start = self.inner.as_slice().len();
        let end = start.checked_add(want).ok_or(CapacityFull(()))?;
        P::grow(&mut self.inner).resize(end, 0)?;
        self.inner
            .as_mut_slice()
            .get_mut(start..end)
            .ok_or(CapacityFull(()))
    }

    /// Append every byte of `src` in one operation.
    ///
    /// R3365 -- the bulk form of [`Self::push`]. A caller that appends a slice by
    /// pushing its bytes one at a time pays a capacity check and a store per byte
    /// and keeps the compiler from turning the loop into a copy: measured on the
    /// reassembly path, one function that did exactly that was 85% of the
    /// instructions a subscriber executed for a 64 KiB message, about ten per byte.
    ///
    /// All or nothing on [`Static`]: `src` is refused whole when it does not fit,
    /// where a push loop would have staged a prefix first. `Heap` refuses it whole
    /// only when the heap has no room for it, `N` being advisory there.
    pub fn extend_from_slice(&mut self, src: &[u8]) -> Result<(), CapacityFull<()>>
    where
        P: SeqsGrow,
    {
        P::grow(&mut self.inner).extend_from_slice(src)
    }
}

/// The [`Heap`] policy's own buffer, moved out: no copy. What lets a collection
/// that was filled in place be handed on as storage of its own (a completed
/// reassembly chain, lent up to the application). Only [`Heap`] has a `Vec` to
/// give; the static policy's bytes are inline.
#[cfg(feature = "alloc")]
impl<const N: usize> BoundedVec<u8, N, Heap> {
    /// The buffer, moved out.
    pub fn into_vec(self) -> Vec<u8> {
        self.inner
    }
}

impl<T, const N: usize, P: Storage> Default for BoundedVec<T, N, P> {
    #[inline(always)]
    fn default() -> Self {
        Self {
            inner: <P::Seq<T, N> as SeqBacking<T>>::empty(),
        }
    }
}

// By-value `IntoIterator` consumes the backing into an owning iterator on both
// policies. Registries that must remove-then-fire under the static policy (the
// reply registry's `fire_final_for` / `sweep_timed_out` drain-partition-fire
// pattern) take the table with `core::mem::take` and iterate it by value into
// bounded `keep` / `fired` partitions -- no heap temporary on the MCU profile.
impl<T, const N: usize, P: Storage> IntoIterator for BoundedVec<T, N, P> {
    type Item = T;
    type IntoIter = <P::Seq<T, N> as IntoIterator>::IntoIter;

    fn into_iter(self) -> Self::IntoIter {
        self.inner.into_iter()
    }
}

// Deref to the element slice gives `len` / `is_empty` / `iter` / `get` /
// indexing / `as_slice` for free on both policies, so the registry read paths
// are policy-agnostic without a hand-forwarded method per accessor.
impl<T, const N: usize, P: Storage> Deref for BoundedVec<T, N, P> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        self.inner.as_slice()
    }
}

impl<T, const N: usize, P: Storage> DerefMut for BoundedVec<T, N, P> {
    fn deref_mut(&mut self) -> &mut [T] {
        self.inner.as_mut_slice()
    }
}

// A table is its rows: two are equal when they hold equal rows in the same order, and one reads
// as the list of them, whatever room each was given. Through the slice, so a type that holds a
// table derives its own equality and its own reading with no field written out by hand.
impl<T: PartialEq, const N: usize, P: Storage> PartialEq for BoundedVec<T, N, P> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<T: Eq, const N: usize, P: Storage> Eq for BoundedVec<T, N, P> {}

impl<T: fmt::Debug, const N: usize, P: Storage> fmt::Debug for BoundedVec<T, N, P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// The sequence of a [`BoundedVec`] of the [`Region`] policy: one that holds no row and takes
/// no byte. A table of a region the build lays out reaches its rows through its set
/// ([`Storage::Lend`]), as [`Region`]'s slot and list columns do; a `BoundedVec` of the region
/// policy is a column a type keeps for the other policies, and none of its values can be put in it:
/// it has no [`SeqGrow`], so a call that would put one is refused by the compiler:
///
/// ```compile_fail
/// use wz_session_core::bounded::{BoundedVec, Region};
/// let mut table = BoundedVec::<u32, 4, Region>::default();
/// let _ = table.push(1);
/// ```
///
/// and so is one that would take a value out by its place, which such a table never has:
///
/// ```compile_fail
/// use wz_session_core::bounded::{BoundedVec, Region};
/// let mut table = BoundedVec::<u32, 4, Region>::default();
/// let _ = table.remove(0);
/// ```
///
/// where the same call on a policy whose sequences hold values is taken:
///
/// ```
/// use wz_session_core::bounded::{BoundedVec, Static};
/// let mut table = BoundedVec::<u32, 4, Static>::default();
/// assert!(table.push(1).is_ok());
/// ```
pub struct NoRows<T>(PhantomData<T>);

// SAFETY: a type of no bytes, whose one value is the empty sequence.
unsafe impl<T> ZeroEmpty for NoRows<T> {}

impl<T> SeqBacking<T> for NoRows<T> {
    fn empty() -> Self {
        Self(PhantomData)
    }

    fn as_slice(&self) -> &[T] {
        &[]
    }

    fn as_mut_slice(&mut self) -> &mut [T] {
        &mut []
    }

    fn free_slots(&self) -> usize {
        0
    }

    fn pop(&mut self) -> Option<T> {
        None
    }

    fn retain<F: FnMut(&T) -> bool>(&mut self, _keep: F) {}

    fn clear(&mut self) {}

    fn truncate(&mut self, _len: usize) {}
}

impl<T> IntoIterator for NoRows<T> {
    type Item = T;
    type IntoIter = core::iter::Empty<T>;

    fn into_iter(self) -> Self::IntoIter {
        core::iter::empty()
    }
}

// ---- The lent policy's rows, and the arena that lends them ---------------------------------

/// The rows of a table of the [`Lent`] policy: a span of an [`Arena`], its values at the start.
/// It owns its values and not its memory: dropped, it drops what it holds and gives no memory
/// back, the memory being the arena's owner's to release whole.
// `repr(C)`: the same three words for every `T`, so a description lends the rows of any table
// through one body (`write_seq`).
#[repr(C)]
pub struct LentSeq<T> {
    /// The first row, as [`BiasedBase`] keeps it: all zero bytes, a table made by `Default` or
    /// of all zero bytes, read as a table lent none, which is no table to put a value in
    /// (`refuse_unlent`).
    base: BiasedBase,
    /// The rows that hold values, and the rows the arena lent, the most the table holds: each
    /// under `u32::MAX`, which [`Arena::lend`] holds a table to, so a table is a pointer and two
    /// words of 32 bits on every target.
    len: u32,
    room: u32,
    _owns: PhantomData<T>,
}

// SAFETY: a lent table owns its values and the rows it was lent, which nothing else reaches, as a
// `Vec` owns its buffer: it may move to another thread when its values may, and be shared when
// they may be.
unsafe impl<T: Send> Send for LentSeq<T> {}
// SAFETY: as `Send`: a shared table hands out shared references to its values only.
unsafe impl<T: Sync> Sync for LentSeq<T> {}

impl<T> LentSeq<T> {
    /// The `room` rows at `base`, none of them holding a value yet.
    ///
    /// # Safety
    /// `base` is aligned for `T`, and the `room` rows of `T` from it are valid for reads and
    /// writes, hold no value and are used by nothing else for as long as the table lives.
    const unsafe fn lent(base: NonNull<T>, room: u32) -> Self {
        Self {
            base: BiasedBase::encode(base),
            len: 0,
            room,
            _owns: PhantomData,
        }
    }

    /// The `room` rows at `base`, the first `len` of them holding values: a list's rows its set
    /// lends it for one operation ([`SpanVec`]).
    ///
    /// # Safety
    /// As [`Self::lent`], but for the first `len` rows, at most `room`, each holding a value of
    /// `T` the table owns.
    const unsafe fn holding(base: NonNull<T>, len: u32, room: u32) -> Self {
        Self {
            base: BiasedBase::encode(base),
            len,
            room,
            _owns: PhantomData,
        }
    }

    /// The rows that hold values.
    #[inline(always)]
    fn len(&self) -> usize {
        self.len as usize
    }

    /// The first row: aligned and non-null even for a table lent none, whose `room` of zero keeps
    /// every write away from it.
    #[inline(always)]
    fn rows(&self) -> NonNull<T> {
        const {
            assert!(
                core::mem::align_of::<T>() <= ROW_BIAS,
                "a lent table's rows are aligned no wider than the place a table lent none reads"
            );
        }
        self.base.decode().cast()
    }

    /// The rows the arena lent.
    #[inline(always)]
    fn room(&self) -> usize {
        self.room as usize
    }

    /// Stop a debug build at a value put in a table no arena lent rows to. Such a table refuses
    /// every value as a full one does, so a release build refuses it; but it is a defect of the
    /// table's maker, not a table at its limit, and a refusal that looks like the limit would hide
    /// it.
    #[inline(always)]
    fn refuse_unlent(&self) {
        debug_assert!(
            self.base.is_lent(),
            "a value was put in a lent table no arena lent rows to: a table of this policy is \
             made by `Arena::lend`, and a working buffer takes the policy's `Storage::Scratch`"
        );
    }

    /// Drop the values from `len` on. The length is shortened first, so a value whose drop
    /// panics leaks the ones after it rather than letting them be dropped twice. A row type that
    /// needs a drop is cut by the one body of every such type (`drop_tail_erased`).
    fn drop_from(&mut self, len: usize) {
        if core::mem::needs_drop::<T>() {
            // SAFETY: the table is a live `LentSeq` of rows of `T`, `size_of::<T>()` bytes apart,
            // reached by this borrow alone, and `drop_row::<T>` drops a `T`.
            unsafe {
                drop_tail_erased(self.erased(), len, core::mem::size_of::<T>(), drop_row::<T>);
            }
        } else if len < self.len() {
            // Below the length, which is a `u32`.
            self.len = len as u32;
        }
    }

    /// The table apart from its rows' type, for the bodies every row type shares, which find a
    /// row by its stride.
    fn erased(&mut self) -> NonNull<LentSeq<u8>> {
        NonNull::from(self).cast::<LentSeq<u8>>()
    }
}

/// Drop `len` rows `stride` bytes apart from `first`, each by `drop_one`: the walk over the rows of
/// a lent table, one body for every row type, which hands each row to the drop of its own type.
///
/// # Safety
/// The `len` rows from `first` each hold a value `drop_one` drops, which nothing reads after.
#[inline(never)]
pub(crate) unsafe fn drop_rows(
    first: *mut u8,
    len: usize,
    stride: usize,
    drop_one: unsafe fn(*mut u8),
) {
    let mut row = first;
    for _ in 0..len {
        // SAFETY: the caller's contract: `row` is one of the `len` rows, each a value to drop.
        unsafe { drop_one(row) };
        row = row.wrapping_add(stride);
    }
}

/// Drop the `T` at `row`.
///
/// # Safety
/// `row` holds a value of `T`, aligned for it, which nothing reads after.
pub(crate) unsafe fn drop_row<T>(row: *mut u8) {
    // SAFETY: the caller's contract.
    unsafe { core::ptr::drop_in_place(row.cast::<T>()) }
}

// SAFETY: `LentSeq` is `repr(C)` of a `BiasedBase`, whose all zero bytes are a table lent none
// (`BiasedBase::NONE`), two `u32`s and a `PhantomData`: all zero bytes are a table lent no rows
// and holding no value, which drops nothing.
unsafe impl<T> ZeroEmpty for LentSeq<T> {}

/// What [`BiasedBase`] holds a first row below it by: a power of two no row type's alignment
/// exceeds (`LentSeq::rows` asserts it), and no larger than one signed byte, so the read of a
/// first row is a load and the add of an immediate byte.
const ROW_BIAS: usize = 64;
const _: () = assert!(ROW_BIAS.is_power_of_two() && ROW_BIAS >= ARENA_ALIGN && ROW_BIAS <= 127);

/// A lent table's first row, held `ROW_BIAS` bytes below itself. All zero bytes, a table lent
/// none, read as the address `ROW_BIAS`: not null and aligned for every row type, a place a
/// slice of no rows may start at, which a room of zero keeps every read and write away from. So a
/// first row is read with no test of whether one was lent. Only [`Self::encode`] and
/// [`Self::decode`] know the bias; every reader, the erased bodies included, decodes.
#[repr(transparent)]
#[derive(Clone, Copy)]
struct BiasedBase(*mut u8);

impl BiasedBase {
    /// A table lent none: all zero bytes.
    const NONE: Self = Self(core::ptr::null_mut());

    /// The first row `rows`. Its provenance is kept: the bias is taken off by a wrapping
    /// offset, which [`Self::decode`] puts back.
    const fn encode<T>(rows: NonNull<T>) -> Self {
        Self(rows.as_ptr().cast::<u8>().wrapping_sub(ROW_BIAS))
    }

    /// The first row: the one encoded, or the address `ROW_BIAS` for a table lent none.
    #[inline(always)]
    fn decode(self) -> NonNull<u8> {
        // SAFETY: held is either null, which reads as `ROW_BIAS`, not zero, or a first row less
        // `ROW_BIAS` by a wrapping offset, which reads as that row, not null.
        unsafe { NonNull::new_unchecked(self.0.wrapping_add(ROW_BIAS)) }
    }

    /// Whether a first row was encoded: read by a debug build's check (`LentSeq::refuse_unlent`)
    /// and a test's reading of a description ([`seq_rows`]), never by a table's own path, which
    /// decodes without asking.
    fn is_lent(self) -> bool {
        !self.0.is_null()
    }
}

/// The rows of a list of at most `N` rows of `T` that a set of tables lends it: what names, as a
/// type, the rows a set's handle lends a list ([`Storage::Lend`]).
pub type VecRows<T, const N: usize> = [core::mem::MaybeUninit<T>; N];

/// The column of a list a set of tables holds ([`Storage::VecColumn`]), lent for one operation as
/// the sequence the operation reads and changes. A column that keeps its rows itself is lent
/// nothing (`Lend = ()`) and is its own sequence; one whose set lends it its rows reaches them
/// only through what it is lent, never through itself, so no reference to the list or to its set
/// reaches a row.
pub trait VecColumn<T> {
    /// What the list's set lends the column its rows by ([`Storage::Lend`]).
    type Lend: Copy;

    /// The sequence an operation reads and changes.
    type Seq: SeqGrow<T>;

    /// The column lent its rows for one operation.
    type Lent<'a>: DerefMut<Target = Self::Seq>
    where
        Self: 'a;

    /// Where in the column a description's line of it names ([`SeqPlace::seq`]): its sequence, or
    /// its span ([`Described::SET_COLUMN`]).
    const LINE_AT: usize;

    /// The rows the column is lent at most: what a description of it lends it.
    const ROWS: usize;

    /// A column of no rows.
    fn empty() -> Self;

    /// The rows that hold a value.
    fn len(&self) -> usize;

    /// Whether no row holds a value.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The column as its sequence for one operation, the set lending `lend`.
    fn lent(&mut self, lend: Self::Lend) -> Self::Lent<'_>;

    /// The values the column holds, to read, the set lending `lend`.
    fn as_slice(&self, lend: Self::Lend) -> &[T];

    /// How many more values the column takes, the set lending `lend`: none where it is lent no
    /// rows.
    fn free_slots(&self, lend: Self::Lend) -> usize;

    /// Drop every value the column holds, where it lies, the set lending `lend`, for a column
    /// whose rows its own drop does not reach (the lent and the region policies'); nothing for the
    /// others.
    ///
    /// # Safety
    /// `lend` is what the column's set lends it, and no row is reached after.
    unsafe fn drop_lent_rows(&mut self, lend: Self::Lend) {
        let _ = lend;
    }
}

impl<T, const N: usize, P: SeqsGrow> VecColumn<T> for BoundedVec<T, N, P> {
    type Lend = ();
    type Seq = P::GrowSeq<T, N>;
    type Lent<'a>
        = &'a mut P::GrowSeq<T, N>
    where
        Self: 'a;
    const LINE_AT: usize = core::mem::offset_of!(Self, inner);
    const ROWS: usize = N;

    fn empty() -> Self {
        Self::default()
    }

    fn len(&self) -> usize {
        self.inner.as_slice().len()
    }

    fn lent(&mut self, (): ()) -> &mut P::GrowSeq<T, N> {
        P::grow(&mut self.inner)
    }

    fn as_slice(&self, (): ()) -> &[T] {
        self.inner.as_slice()
    }

    fn free_slots(&self, (): ()) -> usize {
        self.inner.free_slots()
    }
}

/// The column of a list whose set lends it its rows (the lent and the region policies'): the span
/// its rows lie in from its set's handle ([`Span`]) and how many of them hold a value. The list
/// holds no pointer to them and no capacity of its type: its room is its span's, data its set's
/// description wrote, so no reference to the list reaches a row and no code of it reads `N`. Its
/// set drops the values it holds ([`VecColumn::drop_lent_rows`]).
#[repr(C)]
pub struct SpanVec<T, const N: usize> {
    span: Span,
    len: u32,
    kind: PhantomData<T>,
}

// SAFETY: a span of no rows and a count of none, and the marker is no bytes.
unsafe impl<T, const N: usize> ZeroEmpty for SpanVec<T, N> {}

impl<T, const N: usize> SpanVec<T, N> {
    /// The list's first row, from `lend`, its set's handle; none where the set was lent nothing.
    fn first(&self, lend: SetHandle) -> Option<NonNull<T>> {
        let Some(base) = lend.get() else {
            debug_assert_eq!(self.len, 0, "a list lent no rows holds a value");
            return None;
        };
        // SAFETY: `base` is the list's set's handle, written by the open that wrote the list's
        // span with it, inside the block it starts.
        Some(unsafe { self.span.first(base) }.cast::<T>())
    }
}

impl<T, const N: usize> VecColumn<T> for SpanVec<T, N> {
    type Lend = SetHandle;
    type Seq = LentSeq<T>;
    type Lent<'a>
        = SpanLent<'a, T>
    where
        Self: 'a;
    const LINE_AT: usize = core::mem::offset_of!(Self, span);
    const ROWS: usize = N;

    fn empty() -> Self {
        Self {
            span: Span::default(),
            len: 0,
            kind: PhantomData,
        }
    }

    fn len(&self) -> usize {
        self.len as usize
    }

    fn lent(&mut self, lend: SetHandle) -> SpanLent<'_, T> {
        let seq = match self.first(lend) {
            // SAFETY: the span's rows are places of `T` its set's description lent this list
            // alone, on `ARENA_ALIGN`, which is at least `T`'s alignment; its first `len` hold its
            // values and the others none; their pointer has the provenance of the set's handle.
            Some(rows) => unsafe { LentSeq::holding(rows, self.len, self.span.room()) },
            None => LentSeq::empty(),
        };
        SpanLent {
            seq: core::mem::ManuallyDrop::new(seq),
            len: &mut self.len,
        }
    }

    fn as_slice(&self, lend: SetHandle) -> &[T] {
        match self.first(lend) {
            // SAFETY: as `lent`'s: the first `len` of the span's rows hold the list's values, and
            // the list borrowed shared lends no row to be changed meanwhile.
            Some(rows) => unsafe { core::slice::from_raw_parts(rows.as_ptr(), self.len as usize) },
            None => &[],
        }
    }

    fn free_slots(&self, lend: SetHandle) -> usize {
        match self.first(lend) {
            Some(_) => self.span.room().saturating_sub(self.len) as usize,
            None => 0,
        }
    }

    unsafe fn drop_lent_rows(&mut self, lend: SetHandle) {
        self.lent(lend).clear();
    }
}

/// A list whose set lends it its rows, lent them for one operation ([`SpanVec`]): its rows as a
/// sequence, whose count is written back to the list when the lend ends, unwinding or not. The
/// sequence owns no value: the list's set drops them, where they lie.
pub struct SpanLent<'a, T> {
    seq: core::mem::ManuallyDrop<LentSeq<T>>,
    len: &'a mut u32,
}

impl<T> Deref for SpanLent<'_, T> {
    type Target = LentSeq<T>;

    fn deref(&self) -> &LentSeq<T> {
        &self.seq
    }
}

impl<T> DerefMut for SpanLent<'_, T> {
    fn deref_mut(&mut self) -> &mut LentSeq<T> {
        &mut self.seq
    }
}

impl<T> Drop for SpanLent<'_, T> {
    fn drop(&mut self) {
        *self.len = self.seq.len;
    }
}

/// A list that keeps, beside its column, the place it is lent its rows by ([`Storage::Lend`]): a
/// table that is a set of its own, as a staging of one peer's answers is. Every read and change
/// reaches the rows through that place and never through the list, so on the lent and the region
/// policies, whose place is its set's handle, no reference to the list reaches a row; on the
/// others the place is nothing and the column keeps its rows itself. A list of those two policies
/// lent no rows holds none and refuses every value.
pub struct SetVec<T, const N: usize, P: Storage = Profile> {
    column: P::VecColumn<T, N>,
    rows: P::Lend<VecRows<T, N>>,
}

/// A [`SetVec`] lent its rows for one operation ([`SetVec::rows`]).
pub type SetVecLent<'a, T, const N: usize, P> =
    <<P as Storage>::VecColumn<T, N> as VecColumn<T>>::Lent<'a>;

impl<T, const N: usize, P: Storage> SetVec<T, N, P> {
    /// The list as its sequence for one operation, lent its rows by the place it keeps.
    pub fn rows(&mut self) -> SetVecLent<'_, T, N, P> {
        self.column.lent(self.rows)
    }

    /// The values the list holds, to read.
    pub fn as_slice(&self) -> &[T] {
        self.column.as_slice(self.rows)
    }

    /// How many values the list holds.
    pub fn len(&self) -> usize {
        self.column.len()
    }

    /// Whether the list holds no value.
    pub fn is_empty(&self) -> bool {
        self.column.len() == 0
    }

    /// How many more values the list takes.
    pub fn free_slots(&self) -> usize {
        self.column.free_slots(self.rows)
    }
}

impl<T, const N: usize, P: Storage> Default for SetVec<T, N, P> {
    fn default() -> Self {
        Self {
            column: VecColumn::empty(),
            rows: Default::default(),
        }
    }
}

impl<T, const N: usize, P: Storage> Drop for SetVec<T, N, P> {
    fn drop(&mut self) {
        // SAFETY: the place is the list's own, and no row is reached after the list's drop.
        unsafe { self.column.drop_lent_rows(self.rows) }
    }
}

impl<T, const N: usize, P: Storage> Deref for SetVec<T, N, P> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        self.as_slice()
    }
}

impl<T: fmt::Debug, const N: usize, P: Storage> fmt::Debug for SetVec<T, N, P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.as_slice()).finish()
    }
}

// SAFETY: a column of a policy whose columns are empty at all zero bytes (`ZeroSeqs`), and a place
// of none (`Storage::Lend` is `ZeroEmpty`).
unsafe impl<T, const N: usize, P: ZeroSeqs> ZeroEmpty for SetVec<T, N, P> {}

impl<T, const N: usize> SetVec<T, N, Static> {
    /// An empty list of the static policy. `const`, as [`BoundedVec::new_static`] is.
    pub const fn new_static() -> Self {
        Self {
            column: BoundedVec::new_static(),
            rows: (),
        }
    }
}

/// The lines a description holds for one [`SetVec`]: its handle's and its column's.
pub const SET_VEC_LINES: usize = 2;

impl<T, const N: usize, P: Described> SetVec<T, N, P> {
    /// The description of the list at `at`, a set of its own: its handle, where its set lends its
    /// rows by one, and the line that lends its column its `N` rows.
    pub const fn places(at: usize) -> RegionLines<SET_VEC_LINES> {
        let column = at
            .wrapping_add(core::mem::offset_of!(Self, column))
            .wrapping_add(<P::VecColumn<T, N> as VecColumn<T>>::LINE_AT);
        RegionLines::EMPTY
            .set_handle::<P>(at.wrapping_add(core::mem::offset_of!(Self, rows)))
            .seq(set_column::<P, T>(column, N))
    }
}

/// A policy whose every table of its own, one no set lends its rows, keeps them in a [`LentSeq`], so
/// a description of such a table's sequences, written once over this bound, is what a plan lends
/// ([`lend_seqs`]): [`Lent`]'s. A description holds its sets' columns beside them, as the spans
/// their handles reach ([`Described`], [`Shape::Column`]), and those lines no [`LentSeq`].
/// [`Region`] is not one: its tables keep no row of their own ([`NoRows`]), so a description of a
/// region's table of its own does not compile:
///
/// ```compile_fail
/// use wz_session_core::bounded::Region;
/// use wz_session_core::reply::ReplyRegistry;
/// use wz_session_core::reply_sink::NoReplies;
/// let _ = ReplyRegistry::<NoReplies, Region>::places(0);
/// ```
///
/// where a lent table's does:
///
/// ```
/// use wz_session_core::bounded::Lent;
/// use wz_session_core::reply::ReplyRegistry;
/// use wz_session_core::reply_sink::NoReplies;
/// assert_eq!(ReplyRegistry::<NoReplies, Lent>::places(0).seq_lines().len(), 1);
/// ```
///
/// # Safety
/// For every `T` and `N`, `Self::Seq<T, N>` is `LentSeq<T>`; a set's column is no `Seq` and is
/// described by its own line (`Described`).
pub unsafe trait LaidOut: Storage {}

// SAFETY: `Lent`'s `Storage` states its sequences as `LentSeq`.
unsafe impl LaidOut for Lent {}

/// A policy whose sets' columns a description lends ([`lend_seqs`], [`write_laid_out`]), each by
/// its column's own line: [`Lent`]'s and [`Region`]'s, whose columns are [`Span`]s their sets'
/// handles reach ([`Shape::Column`]). A description of a set is where its capacities live, as
/// data: no code of a column reads one.
///
/// ```
/// use wz_session_core::bounded::{Region, Shape};
/// use wz_session_core::slot_map::SlotMap;
/// let line = SlotMap::<u8, u32, 4, Region>::place(0);
/// assert_eq!((line.shape, line.room), (Shape::Column, 4));
/// ```
///
/// # Safety
/// For every `T` and `N`, what `Self::SET_COLUMN` names lies at `LINE_AT` of
/// `Self::VecColumn<T, N>` and at `ROWS_AT` of `Self::SlotColumns<T, N>`; and where
/// `Self::ROWS_LENT_BY_SET`, `Self::Lend<R>` is a [`SetHandle`] for every `R`.
pub unsafe trait Described: Storage {
    /// What a line of a set's column writes.
    const SET_COLUMN: Shape;
}

// SAFETY: `Lent`'s columns are `SpanVec` and `SpanSlots`, each line at a `Span`; its `Lend` is a
// `SetHandle`.
unsafe impl Described for Lent {
    const SET_COLUMN: Shape = Shape::Column;
}

// SAFETY: `Region`'s columns are `SpanVec` and `SpanSlots`, each line at a `Span`; its `Lend` is a
// `SetHandle`.
unsafe impl Described for Region {
    const SET_COLUMN: Shape = Shape::Column;
}

/// The line of a column of a set of the policy `P` at `at`, of rows of `T`, at most `room`.
pub const fn set_column<P: Described, T>(at: usize, room: usize) -> SeqPlace {
    SeqPlace {
        shape: P::SET_COLUMN,
        ..SeqPlace::of::<T>(at, room)
    }
}

/// Why a description is no region's layout ([`fold_laid_out`]): what the `const` that folds it
/// fails the build with ([`Self::reason`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutRefused {
    /// Its rows would pass the address space.
    PastAddressSpace,
    /// A column would start past what a span's 32 bits address, or its room is a handle's.
    PastSpan,
    /// A line names a table's own sequence ([`Shape::Seq`]), which a region's set holds none of.
    OwnSequence,
    /// Its writes are not of its lines' count: more lines than their room, or an `out` of another
    /// length.
    PastRoom,
}

impl LayoutRefused {
    /// What the build that folds the description is stopped with.
    pub const fn reason(self) -> &'static str {
        match self {
            Self::PastAddressSpace => "a layout's rows lie within the address space",
            Self::PastSpan => "a span addresses its rows in 32 bits",
            Self::OwnSequence => "a region's set holds no table's own sequence",
            Self::PastRoom => "a description's writes fit their room",
        }
    }

    /// What `folded` was refused for, empty where it was not: the message of the constant
    /// assertion a `const` that folds a description fails the build with.
    pub const fn of<T>(folded: &Result<T, Self>) -> &'static str {
        match folded {
            Ok(_) => "",
            Err(refused) => refused.reason(),
        }
    }
}

/// The bytes the walk of `lines` at each line's bound takes ([`write_laid_out`]): what a build
/// lays out for the rows of the sets `lines` describes, the slot maps that may lie beside one
/// another so where `beside` says it ([`fold_laid_out`]). Refused past the address space, which the
/// `const` of a build turns into a failed build.
pub const fn laid_out_bytes(lines: &[SeqPlace], beside: bool) -> Result<usize, LayoutRefused> {
    let mut bytes = 0usize;
    let mut rest = lines;
    while let [line, tail @ ..] = rest {
        if !(beside && line.slots.lies_beside()) {
            bytes = match Arena::stride_bytes(line.room as usize, line.stride as usize) {
                Some(span) => match bytes.checked_add(span) {
                    Some(bytes) => bytes,
                    None => return Err(LayoutRefused::PastAddressSpace),
                },
                None => return Err(LayoutRefused::PastAddressSpace),
            };
        }
        rest = tail;
    }
    if beside {
        let (stride, room) = beside_slots(lines);
        return past_beside(bytes, stride, room);
    }
    Ok(bytes)
}

/// The slot maps of `lines` that lie beside one another ([`SlotsLie::Beside`]): the bytes of a slot
/// of each together, on an arena's alignment, and the most slots one of them has.
const fn beside_slots(lines: &[SeqPlace]) -> (usize, usize) {
    let (mut stride, mut room) = (0usize, 0usize);
    let mut rest = lines;
    while let [line, tail @ ..] = rest {
        if line.slots.lies_beside() {
            stride = stride.saturating_add(line.stride as usize);
            if line.room as usize > room {
                room = line.room as usize;
            }
        }
        rest = tail;
    }
    let stride = match Arena::span(stride) {
        Some(stride) => stride,
        None => usize::MAX,
    };
    (stride, room)
}

/// `bytes` and `room` slots of `stride` bytes past them.
const fn past_beside(bytes: usize, stride: usize, room: usize) -> Result<usize, LayoutRefused> {
    match Arena::stride_bytes(room, stride) {
        Some(span) => match bytes.checked_add(span) {
            Some(end) => Ok(end),
            None => Err(LayoutRefused::PastAddressSpace),
        },
        None => Err(LayoutRefused::PastAddressSpace),
    }
}

/// One write a region's open makes over its sets: a line of their description folded by the
/// compiler at the build's bound ([`laid_out`]), a column's span, or its set's handle where its
/// room is [`LaidLine::HANDLE`]. A region's layout is the build's, so every span is a constant and
/// the open computes none ([`write_laid_out`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaidLine {
    seq: u32,
    at: u32,
    room: u32,
    /// The bytes from one slot to the next of a slot map's column, below zero where they lie down
    /// from the first; zero for any other line.
    step: i32,
}

impl LaidLine {
    /// The room of a handle's line: no column's, as a span of that many rows of a byte or more
    /// would pass what a span's 32 bits address, which the fold refuses.
    pub const HANDLE: u32 = u32::MAX;

    /// A line that writes a span of no rows at the description's start: what a table of lines is
    /// filled with before it is folded.
    pub const EMPTY: Self = Self {
        seq: 0,
        at: 0,
        room: 0,
        step: 0,
    };

    /// This write `bytes` further from the description's start: how a test walks tables of two
    /// blocks as one set.
    #[cfg(all(test, feature = "commit-rows"))]
    pub(crate) fn move_seq(&mut self, bytes: usize) {
        self.seq = u32::try_from(self.seq as usize + bytes).expect("blocks near one another");
    }
}

/// Fold `lines` into the writes `out` holds, one for each, each column lent its room at the build's
/// bound from the rows' first byte in the lines' order, as the walk of a plan lends them
/// ([`lend_seqs`] at [`RowCounts::BOUND`]), and answer the bytes they take
/// ([`laid_out_bytes`]). Refused at a line of a table's own sequence ([`Shape::Seq`]), which a
/// region's set holds none of, at a column past what a span addresses, past the address space,
/// and at `out` not of the lines' length; the `const` of a build that folds it turns a refusal
/// into a failed build, and the fold itself stops nothing.
///
/// With `beside`, a slot map whose first slot lies beside the next line's first row
/// ([`SlotsLie::Down`]) lies down from the end of its own run where others lie beside one another, and
/// the slot maps that may lie beside one another ([`SlotsLie::Beside`]) lie past every
/// other line's rows, a slot of each and then the next of each, down from the end of the bytes. So
/// what a session's first declarations write is one run, which ends where the rows do, whatever its
/// tables' bounds; a slot past the bound of the shorter tables leaves their places in it unused, so
/// only a host whose untouched pages cost nothing asks for it.
pub const fn fold_laid_out(
    lines: &[SeqPlace],
    out: &mut [LaidLine],
    beside: bool,
) -> Result<usize, LayoutRefused> {
    if lines.len() != out.len() {
        return Err(LayoutRefused::PastRoom);
    }
    let (mut whole, mut step) = (0usize, 0usize);
    if beside {
        whole = match laid_out_bytes(lines, true) {
            Ok(whole) => whole,
            Err(refused) => return Err(refused),
        };
        (step, _) = beside_slots(lines);
        if step > i32::MAX as usize {
            return Err(LayoutRefused::PastSpan);
        }
    }
    // Where the next of the slot maps beside one another puts its first slot.
    let mut first = whole.saturating_sub(step);
    let mut bytes = 0usize;
    let mut rest = lines;
    let mut writes = out;
    while let [line, lines_after @ ..] = rest {
        let [write, writes_after @ ..] = writes else {
            return Err(LayoutRefused::PastRoom);
        };
        *write = match line.shape {
            Shape::Handle => LaidLine {
                seq: line.seq,
                at: 0,
                room: LaidLine::HANDLE,
                step: 0,
            },
            Shape::Column if beside && line.slots.lies_beside() => {
                if first > u32::MAX as usize {
                    return Err(LayoutRefused::PastSpan);
                }
                let at = first as u32;
                first = first.saturating_add(line.stride as usize);
                LaidLine {
                    seq: line.seq,
                    at,
                    room: line.room,
                    step: (step as i32).wrapping_neg(),
                }
            }
            Shape::Column => {
                if bytes > u32::MAX as usize || line.room == LaidLine::HANDLE {
                    return Err(LayoutRefused::PastSpan);
                }
                let start = bytes;
                bytes = match Arena::stride_bytes(line.room as usize, line.stride as usize) {
                    Some(span) => match bytes.checked_add(span) {
                        Some(end) => end,
                        None => return Err(LayoutRefused::PastAddressSpace),
                    },
                    None => return Err(LayoutRefused::PastAddressSpace),
                };
                // The commit of the rows tells a run down from the slot maps beside one another by
                // where they lie ([`commit_laid_out`]), so it lies up where there are none.
                let (at, step) = if step > 0 && matches!(line.slots, SlotsLie::Down) {
                    let last = (line.room as usize).saturating_sub(1);
                    let down = last.saturating_mul(line.stride as usize);
                    (
                        start.saturating_add(down),
                        line.slots.step(line.stride).wrapping_neg(),
                    )
                } else {
                    (start, line.slots.step(line.stride))
                };
                if at > u32::MAX as usize || line.stride > i32::MAX as u32 {
                    return Err(LayoutRefused::PastSpan);
                }
                LaidLine {
                    seq: line.seq,
                    at: at as u32,
                    room: line.room,
                    step,
                }
            }
            Shape::Seq => return Err(LayoutRefused::OwnSequence),
        };
        rest = lines_after;
        writes = writes_after;
    }
    Ok(if beside { whole } else { bytes })
}

/// Where the rows of a slot map that lie down from the end of their run ([`SlotsLie::Down`]) meet
/// those of the line after it, in the rows a fold lays out ([`first_rows_meet`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FirstRowsMeet {
    /// The bytes of the rows past the place they meet at.
    pub past: usize,
    /// The bytes of one row under the place, the slot map's first.
    pub under: usize,
    /// The bytes of one row over it, the next line's first.
    pub over: usize,
    /// The bytes of a slot of each table that lies beside others, at the rows' end.
    pub beside: usize,
}

/// Where two lines' first rows meet in the rows `lines` fold to with their slot maps beside one
/// another ([`fold_laid_out`]): what the place of those rows is chosen by, so the two lie in one
/// page. `None` where no slot map lies down before another line's rows, or for lines no fold takes.
pub const fn first_rows_meet(lines: &[SeqPlace]) -> Option<FirstRowsMeet> {
    let whole = match laid_out_bytes(lines, true) {
        Ok(whole) => whole,
        Err(_) => return None,
    };
    let (beside, _) = beside_slots(lines);
    if beside == 0 {
        return None;
    }
    let (mut bytes, mut under) = (0usize, 0usize);
    let mut rest = lines;
    while let [line, tail @ ..] = rest {
        rest = tail;
        if !matches!(line.shape, Shape::Column) || line.slots.lies_beside() {
            continue;
        }
        if under > 0 {
            return Some(FirstRowsMeet {
                past: whole.saturating_sub(bytes),
                under,
                over: line.stride as usize,
                beside,
            });
        }
        if matches!(line.slots, SlotsLie::Down) {
            under = line.stride as usize;
        }
        bytes = match Arena::stride_bytes(line.room as usize, line.stride as usize) {
            Some(span) => bytes.saturating_add(span),
            None => return None,
        };
    }
    None
}

/// The writes of a region's open for the sets `lines` describes ([`fold_laid_out`]), each table's
/// slots in a run of their own: a
/// constant of the build, `L` the lines' count.
pub const fn laid_out<const L: usize>(lines: &[SeqPlace]) -> Result<[LaidLine; L], LayoutRefused> {
    let mut out = [LaidLine::EMPTY; L];
    match fold_laid_out(lines, &mut out, false) {
        Ok(_) => Ok(out),
        Err(refused) => Err(refused),
    }
}

/// The writes of a region's open for the sets `lines` describes, at most `L` of them
/// ([`fold_laid_out`]): a constant of a build whose description's length is not one of its own,
/// as a description generic over a type is, `L` the room its lines have
/// ([`RegionLines`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaidLines<const L: usize> {
    lines: [LaidLine; L],
    len: usize,
}

impl<const L: usize> LaidLines<L> {
    /// No writes: what a `const` whose fold the build refused holds while its assertion fails the
    /// build.
    pub const EMPTY: Self = Self {
        lines: [LaidLine::EMPTY; L],
        len: 0,
    };

    /// The writes `lines` fold to, `beside` as the fold reads it. Refused where the fold refuses, and
    /// at more than `L` lines; the `const` of a build turns a refusal into a failed build.
    pub const fn of(lines: &[SeqPlace], beside: bool) -> Result<Self, LayoutRefused> {
        let mut laid = Self {
            lines: [LaidLine::EMPTY; L],
            len: lines.len(),
        };
        let folded = match laid.lines.split_at_mut_checked(lines.len()) {
            Some((out, _)) => fold_laid_out(lines, out, beside),
            None => Err(LayoutRefused::PastRoom),
        };
        match folded {
            Ok(_) => Ok(laid),
            Err(refused) => Err(refused),
        }
    }

    /// The writes, one for each line: in a `const` of a `'static` room, a `'static` slice, so an
    /// open reads its writes where the build put them.
    pub const fn as_slice(&self) -> &[LaidLine] {
        match self.lines.split_at_checked(self.len) {
            Some((lines, _)) => lines,
            None => &self.lines,
        }
    }
}

/// Write `laid` over the sets at `base`: each column's span and each set's handle, `rows`, the
/// first byte of the rows the build laid out for them. The one body every region's open runs,
/// whatever its sets: a span is written as the line states it, never computed.
///
/// # Safety
/// `laid` is folded from the description of the sets at `base`: each line's `seq` from `base`
/// is, aligned, the span of a column that holds no value or the handle of a set, reached by
/// nothing else during the call. The `rows` are at least the bytes the fold answered, aligned to
/// [`ARENA_ALIGN`], of the provenance of the memory they lie in, made of no reference to a set,
/// and reached by nothing but the sets, unmoved, while those stand. They need not be zero: a
/// column writes each row before it reads it.
#[inline(never)]
pub unsafe fn write_laid_out(base: NonNull<u8>, laid: &[LaidLine], rows: NonNull<u8>) {
    for line in laid {
        let at = base.as_ptr().wrapping_add(line.seq as usize);
        if line.room == LaidLine::HANDLE {
            // SAFETY: the caller's contract: a set's handle, written through the raw pointer, so
            // no reference to the set is made.
            unsafe { at.cast::<Option<NonNull<u8>>>().write(Some(rows)) };
        } else {
            let span = Span {
                at: line.at,
                room: line.room,
            };
            // SAFETY: the caller's contract: a column's span, written as the handle is.
            unsafe { write_column(at, span, line.step) };
        }
    }
}

/// Write `span` over the column at `at`, and beside it `step` where the column is a slot map's.
///
/// # Safety
/// `at` is the [`Span`] of a column that holds no value, aligned and reached by nothing else during
/// the call: a slot map's columns where `step` is not zero, whose slots lie so
/// ([`write_slot_span`](crate::slot_map::write_slot_span)).
unsafe fn write_column(at: *mut u8, span: Span, step: i32) {
    // SAFETY: the caller's contract.
    unsafe {
        if step == 0 {
            at.cast::<Span>().write(span);
        } else {
            crate::slot_map::write_slot_span(at, span, step);
        }
    }
}

/// Commit the rows `laid` lends its sets, by `walk`, which has walked to the first of them: each
/// slot map's column its first `kept` rows and what it
/// keeps of the rest written beside its span, every other column whole, and each in its place, so
/// the walk is at the last late column's end; the slot maps that lie beside one another are one
/// column, the last. `false`, the walk stopped there, when the memory has no
/// page to give. Run once after [`write_laid_out`], before any table makes a slot.
///
/// # Safety
/// As [`write_laid_out`]'s of `base` and `laid`, and `rows` lie `rows_at` bytes into the block
/// `walk` commits.
#[cfg(feature = "commit-rows")]
#[inline(never)]
pub unsafe fn commit_laid_out(
    base: NonNull<u8>,
    laid: &[LaidLine],
    rows_at: usize,
    kept: usize,
    walk: &mut wz_heap::late_commit::OpenCommit,
) -> bool {
    // The slot maps beside one another have their first slots in the rows' last stride, each past the
    // first of a table that lies down from the end of a run of its own.
    let last = laid.iter().filter(|line| line.step < 0);
    let last = last.map(|line| (line.at, line.step.unsigned_abs())).max();
    let (last, stride) = last.unwrap_or((0, 0));
    let beside = |line: &LaidLine| line.step < 0 && last.wrapping_sub(line.at) < stride;
    // The end of those slots and the most one table has.
    let (mut end, mut room) = (0, 0);
    for line in laid {
        if line.step == 0 {
            continue;
        }
        let at = rows_at.saturating_add(line.at as usize);
        let step = line.step.unsigned_abs() as usize;
        if beside(line) {
            // The first table's first slot is the last whole stride of the rows.
            if end == 0 {
                end = at.saturating_add(step);
            }
            room = room.max(line.room as usize);
            continue;
        }
        // SAFETY: the caller's contract: the columns lie in the block in the lines' order, each on
        // a span's alignment.
        let late = unsafe {
            if line.step < 0 {
                walk.column_down(at.saturating_add(step), step, line.room as usize, kept)
            } else {
                walk.column(at, step, line.room as usize, kept)
            }
        };
        let Some(late) = late else {
            return false;
        };
        // SAFETY: the caller's contract: a slot map's columns.
        unsafe { write_late(base, line, late) };
    }
    if stride == 0 {
        return true;
    }
    // SAFETY: as above: the slots beside one another lie past every other column.
    let Some(late) = (unsafe { walk.column_shared(end, stride as usize, room, kept) }) else {
        return false;
    };
    for line in laid {
        if beside(line) {
            // SAFETY: as above.
            unsafe { write_late(base, line, late) };
        }
    }
    true
}

/// Write how far the rows of the slot map `line` names from `base` are committed, `late`.
///
/// # Safety
/// The line's `seq` from `base` is the rows' span of a slot map's columns, which keep what is written
/// here beside it, reached by nothing else during the call.
#[cfg(feature = "commit-rows")]
unsafe fn write_late(base: NonNull<u8>, line: &LaidLine, late: wz_heap::late_commit::LateRows) {
    let place = base
        .as_ptr()
        .wrapping_add(line.seq as usize)
        .wrapping_add(crate::slot_map::LATE_AFTER_ROWS);
    // SAFETY: the caller's contract, through the raw pointer.
    unsafe { place.cast::<wz_heap::late_commit::LateRows>().write(late) };
}

/// The most rows `laid` lends a column whose rows may be committed late: none of them waits
/// under a guarantee of so many.
#[cfg(feature = "commit-rows")]
pub const fn late_room(laid: &[LaidLine]) -> usize {
    let mut most = 0;
    let mut rest = laid;
    while let [line, tail @ ..] = rest {
        if line.step != 0 && line.room > most {
            most = line.room;
        }
        rest = tail;
    }
    most as usize
}

/// `BYTES` bytes a build lays out for the rows of its sets ([`laid_out_bytes`]), aligned as an
/// arena's spans are, zero as a zeroed block hands them: what a region holds its sets' rows in.
#[repr(C, align(16))]
pub struct LaidRows<const BYTES: usize>([core::mem::MaybeUninit<u8>; BYTES]);

const _: () = assert!(core::mem::align_of::<LaidRows<0>>() == ARENA_ALIGN);

// SAFETY: `MaybeUninit` bytes, which hold no value.
unsafe impl<const BYTES: usize> ZeroEmpty for LaidRows<BYTES> {}

impl<const BYTES: usize> LaidRows<BYTES> {
    /// The first byte of the rows at `at`, of `at`'s provenance.
    pub fn first(at: NonNull<Self>) -> NonNull<u8> {
        at.cast::<u8>()
    }
}

/// A test's empty value in a block of its own, made where it lies: the rows of a host's bounds are
/// more than a test thread's stack holds.
#[cfg(test)]
pub(crate) fn boxed_empty<T: ZeroEmpty>() -> std::boxed::Box<T> {
    let layout = std::alloc::Layout::new::<T>();
    assert_ne!(layout.size(), 0, "a value of some bytes");
    // SAFETY: the layout is of some bytes; the zeroed block is a whole value of the type
    // (`ZeroEmpty`), given back by the box as it was taken.
    unsafe {
        let block = std::alloc::alloc_zeroed(layout).cast::<T>();
        assert!(!block.is_null(), "the test allocator answers");
        std::boxed::Box::from_raw(block)
    }
}

/// Rows a test lays out for the sets a description names, in a zeroed block of their own, as a
/// region's build lays them out at each line's bound; given back when dropped, after the sets.
#[cfg(test)]
pub(crate) struct TestRows {
    block: NonNull<u8>,
    layout: std::alloc::Layout,
}

#[cfg(test)]
impl TestRows {
    /// Lend the sets `lines` describes at `base` their rows, as a region's open does
    /// ([`write_laid_out`]).
    ///
    /// # Safety
    /// As [`write_laid_out`]'s for `lines` folded, at `base`; the sets are dropped before the
    /// rows.
    pub(crate) unsafe fn lend(base: NonNull<u8>, lines: &[SeqPlace]) -> Self {
        let mut laid = std::vec![LaidLine::EMPTY; lines.len()];
        let bytes = fold_laid_out(lines, &mut laid, false).expect("a region's description");
        assert_eq!(
            Ok(bytes),
            laid_out_bytes(lines, false),
            "the fold takes the walk's bytes"
        );
        let layout =
            std::alloc::Layout::from_size_align(bytes.max(1), ARENA_ALIGN).expect("a layout");
        // SAFETY: the layout is of some bytes.
        let block = unsafe { std::alloc::alloc_zeroed(layout) };
        let block = NonNull::new(block).expect("the test allocator answers");
        // SAFETY: the caller's contract for the lines; the block is zeroed, of the fold's bytes,
        // aligned to `ARENA_ALIGN`, the allocator's, and reached by nothing but the sets until it
        // goes back.
        unsafe { write_laid_out(base, &laid, block) };
        Self { block, layout }
    }

    /// The first row of the column `line` describes at `base`, which these rows lent it: what a
    /// test reads to hold a set's rows where its description lent them.
    ///
    /// # Safety
    /// The `Span` the walk wrote lies at the line's `seq` from `base`, aligned, and nothing writes
    /// it during the call.
    pub(crate) unsafe fn column(&self, base: NonNull<u8>, line: &SeqPlace) -> NonNull<u8> {
        // SAFETY: the caller's contract; the span is read through the raw pointer, so no
        // reference to the set that holds it is made.
        let span = unsafe { base.as_ptr().add(line.seq as usize).cast::<Span>().read() };
        // A span of no rows starts at the arena's first byte too; the caller reads only rows the
        // span holds.
        self.block
            .map_addr(|addr| addr.saturating_add(span.at as usize))
    }
}

#[cfg(test)]
impl Drop for TestRows {
    fn drop(&mut self) {
        // SAFETY: allocated with this layout, and the sets lent from it are gone.
        unsafe { std::alloc::dealloc(self.block.as_ptr(), self.layout) };
    }
}

/// Which of a plan's counts sets the rows a line of a description is lent ([`RowCounts`]): the
/// session's limit a table is held to, named once, so a region and a plan read one description and
/// differ only in where a line's rows come from and how many there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RowCount {
    /// The build's bound of the table, the line's `room`: a table a plan lends as a region lays it
    /// out.
    Bound,
    /// `MAX_DECLARED_KEYEXPRS`.
    Keyexprs,
    /// `MAX_SUBSCRIPTIONS`.
    Subscribers,
    /// `MAX_QUERYABLES`.
    Queryables,
    /// `MAX_LOCAL_TOKENS`.
    Tokens,
    /// The one table of entities of tables that keep a kind besides the subscribers:
    /// `MAX_SUBSCRIPTIONS` and, where the build lays them out, `MAX_LIVELINESS_SUBSCRIPTIONS`,
    /// `MAX_LOCAL_TOKENS`, `MAX_QUERYABLES` and `MAX_MATCHING_LISTENERS` summed, its rows of any
    /// of those kinds.
    EntityRows,
    /// The write filters' one table: the publishers', the queriers' and the key listeners'.
    WriteFilters,
    /// `MAX_PENDING_QUERIES`: the pending gets' one table, a query or a liveliness snapshot a row of
    /// it.
    PendingGets,
    /// `MAX_PENDING_REPLIES`: the replies the consolidating gets hold back.
    HeldReplies,
    /// `MAX_PENDING_QUERIES` of each of one face's requesters: the queries pending on it and, with
    /// `liveliness-get`, the liveliness snapshots.
    Queries,
    /// `MAX_DECL_OBSERVERS` of each of the application's lists of declaration watchers.
    DeclWatchers,
    /// `MAX_PENDING_FINALS` owed to one face's peer's queries.
    Finals,
    /// The sets of face tables an engine holds, one for each face its config admits.
    FaceSets,
    /// The rows of an engine's index of which face holds each of its sets of face tables, one for
    /// each set past the dial role's, whose face holds its set for the engine's life and so has no
    /// row: a table of its own beside the sets', so a plan reads each from its own lines.
    HeldSets,
}

impl RowCount {
    /// The last count: a count added after it moves this.
    const LAST: Self = Self::HeldSets;
    /// The counts a plan states, `Bound`'s place among them unused.
    const SLOTS: usize = (Self::LAST as usize).wrapping_add(1);
}

/// The rows a plan states for each [`RowCount`]: what the lines of a description are lent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowCounts {
    rows: [usize; RowCount::SLOTS],
    /// Whether every line is lent its room, whatever its count states ([`Self::BOUND`]).
    bound: bool,
}

impl RowCounts {
    /// No count stated: a line of a count is lent no row, one of the build's bound its room.
    pub const NONE: Self = Self {
        rows: [0; RowCount::SLOTS],
        bound: false,
    };

    /// Every line lent its room, the build's bound of it, whatever its count: what a region's
    /// build lays out for the sets its description names ([`laid_out_bytes`]).
    pub const BOUND: Self = Self {
        rows: [0; RowCount::SLOTS],
        bound: true,
    };

    /// These counts, `count`'s set to `rows`. `Bound` is the line's own and is set by nothing.
    pub const fn with(mut self, count: RowCount, rows: usize) -> Self {
        if let Some((_, [slot, ..])) = self.rows.split_at_mut_checked(count as usize) {
            *slot = rows;
        }
        self
    }

    /// These counts and `other`'s, each the larger of the two: the counts of two parts, each
    /// stating its own, joined for one description that holds the lines of both.
    pub const fn and(mut self, other: &Self) -> Self {
        let mut mine: &mut [usize] = &mut self.rows;
        let mut theirs: &[usize] = &other.rows;
        while let ([row, rest @ ..], [their, tail @ ..]) = (mine, theirs) {
            if *their > *row {
                *row = *their;
            }
            mine = rest;
            theirs = tail;
        }
        self.bound |= other.bound;
        self
    }

    /// The rows stated for `count`: none for one nothing stated.
    pub const fn rows(&self, count: RowCount) -> usize {
        match self.rows.split_at_checked(count as usize) {
            Some((_, [rows, ..])) => *rows,
            _ => 0,
        }
    }

    /// The rows `line` is lent: its count's, or its room where it is of the build's bound or
    /// every line is ([`Self::BOUND`]).
    pub const fn of(&self, line: &SeqPlace) -> usize {
        if self.bound {
            return line.room as usize;
        }
        match line.count {
            RowCount::Bound => line.room as usize,
            count => self.rows(count),
        }
    }
}

/// One table's sequence in a description: where its [`LentSeq`] lies, the bytes and the bound of
/// its rows and the count of a plan that sets how many it is lent. Offsets are bytes from the
/// start of what the description describes, so a description is a constant of that type
/// (`core::mem::offset_of!`). A plan lends each table its
/// rows from an arena by [`lend_seqs`] and counts them by [`seq_bytes`], reading the same lines.
// Offsets and sizes in 32 bits: a description is a static the image carries, one line for each
// sequence of a session, and no type a session lays out is 4 GiB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeqPlace {
    /// Where what the line writes lies: a table's [`LentSeq`], a set column's [`Span`] or a
    /// set's handle ([`Shape`]).
    pub seq: u32,
    /// The build's bound of its rows: the most a plan lends.
    pub room: u32,
    /// The bytes of one row: how far apart a plan lays them.
    pub stride: u32,
    /// Which count of a plan sets the rows it is lent.
    pub count: RowCount,
    /// What the line writes at `seq`.
    pub shape: Shape,
    /// Whether the column is a slot map's, and whether its slots may lie beside other tables'.
    pub slots: SlotsLie,
}

/// Whether a line of a description ([`SeqPlace`]) is a slot map's column, whose table reaches it one
/// slot after another: the walk writes how far apart its slots lie beside its span, and its rows past
/// a guaranteed count may be committed as the table first adds a slot there (`commit_laid_out`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SlotsLie {
    /// No slot map's.
    None,
    /// A slot map's, whose slots follow one another.
    Apart,
    /// A slot map's whose slots follow one another down from the end of their run, so that its first
    /// slot lies beside the first row of the line after it: one a session takes a row of as it takes
    /// that line's. As [`Self::Apart`] where no slot map lies beside another ([`fold_laid_out`]).
    Down,
    /// A slot map's whose slots may lie among those of the description's other such tables, a slot of
    /// each after a slot of each ([`fold_laid_out`]): one a session takes a row of as it declares.
    Beside,
}

impl SlotsLie {
    /// Whether the slots may lie among other tables'.
    const fn lies_beside(self) -> bool {
        matches!(self, Self::Beside)
    }

    /// The bytes from one slot of `stride` to the next in a run of the table's own; zero for no slot
    /// map.
    const fn step(self, stride: u32) -> i32 {
        match self {
            Self::None => 0,
            // The bytes of one row and its metadata.
            Self::Apart | Self::Down | Self::Beside => stride as i32,
        }
    }
}

/// What a line of a description ([`SeqPlace`]) writes where it names: the one walk of a
/// description ([`lend_seqs`]) writes each line by its shape, so a set's columns, its handle and
/// the sequences no set lends are lent by one body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Shape {
    /// A table's [`LentSeq`]: where its rows lie, and how many.
    Seq,
    /// A set column's [`Span`]: its rows' offset from the arena's first byte, and how many.
    Column,
    /// A set's handle, which its columns' spans are offsets from: the arena's first byte, an
    /// `Option<NonNull<u8>>`. It is lent no rows.
    Handle,
}

impl SeqPlace {
    /// The place of a table of rows of `T` whose sequence lies at `seq`, lent `room` rows by a
    /// plan until a count is named ([`Self::counted`]). A room past what a lent table counts, or a
    /// row an arena's span does not align, stops the build that describes it.
    pub const fn of<T>(seq: usize, room: usize) -> Self {
        assert!(
            room <= u32::MAX as usize,
            "a lent table counts its rows in 32 bits"
        );
        assert!(
            core::mem::align_of::<T>() <= ARENA_ALIGN,
            "a row of a lent table asks for more alignment than an arena's spans start on"
        );
        Self {
            seq: Self::offset(seq),
            room: room as u32,
            stride: Self::offset(core::mem::size_of::<T>()),
            count: RowCount::Bound,
            shape: Shape::Seq,
            slots: SlotsLie::None,
        }
    }

    /// The place of a set column of rows of `T` whose [`Span`] lies at `at`, lent `room` rows
    /// as [`Self::of`]'s table is.
    pub const fn column<T>(at: usize, room: usize) -> Self {
        Self {
            shape: Shape::Column,
            ..Self::of::<T>(at, room)
        }
    }

    /// [`Self::column`] for a column whose bound is `ROOM`.
    pub const fn column_of_room<T, const ROOM: usize>(at: usize) -> Self {
        Self::column::<T>(at, ROOM)
    }

    /// The place of a set's handle at `at`, which the walk writes with the arena's first byte.
    pub const fn handle(at: usize) -> Self {
        Self {
            seq: Self::offset(at),
            room: 0,
            stride: 0,
            count: RowCount::Bound,
            shape: Shape::Handle,
            slots: SlotsLie::None,
        }
    }

    /// `at`, an offset or a size of what a description lays out, in the line's 32 bits; past them
    /// it stops the build that describes it.
    const fn offset(at: usize) -> u32 {
        assert!(
            at <= u32::MAX as usize,
            "a description lays out less than 4 GiB"
        );
        at as u32
    }

    /// This line, of a slot map's slots.
    pub(crate) const fn of_slots(self, slots: SlotsLie) -> Self {
        Self { slots, ..self }
    }

    /// This line, lent by a plan the rows `count` states, at most its room.
    pub const fn counted(self, count: RowCount) -> Self {
        Self { count, ..self }
    }

    /// [`Self::of`] for a table whose bound is `ROOM`: a const of the caller's, as the length of
    /// any storage is.
    pub const fn of_room<T, const ROOM: usize>(seq: usize) -> Self {
        Self::of::<T>(seq, ROOM)
    }
}

/// Where a set's column finds its rows: their offset from the handle its set holds, the first byte
/// of the memory the set's rows were lent from, and how many lie there. Written once, by the walk
/// of the set's description ([`lend_seqs`]), and never moved, so a column holds no pointer and no
/// code of it reads a capacity: the room is the span's. All zero bytes are a column lent no rows.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    at: u32,
    room: u32,
}

// SAFETY: two `u32`s; zero is a span of no rows.
unsafe impl ZeroEmpty for Span {}

impl Span {
    /// The span of `room` rows `offset` bytes from the handle, or `None` past what a span's
    /// 32 bits address.
    pub const fn new(offset: usize, room: u32) -> Option<Self> {
        if offset > u32::MAX as usize {
            return None;
        }
        Some(Self {
            at: offset as u32,
            room,
        })
    }

    /// The span `at` bytes from the handle, of rows its holder counts.
    pub(crate) const fn of_at(at: u32) -> Self {
        Self { at, room: 0 }
    }

    /// Where the span starts, in bytes from the handle.
    pub(crate) const fn at(self) -> u32 {
        self.at
    }

    /// How many rows lie in the span.
    pub const fn room(self) -> u32 {
        self.room
    }

    /// The first row, from `base`, its set's handle. The place keeps the handle's provenance: it is
    /// moved, never made again, and not tested for null, as no place inside the handle's block is.
    ///
    /// # Safety
    /// `base` is the handle of the set this span is a column of, and the span lies in the block
    /// it starts, at most one past its end. One call writes a set's handle and every span of it,
    /// the region's open, from the set's description ([`write_laid_out`], [`lend_seqs`]), the
    /// set held exclusively, each span laid inside the block; before it the set is zero bytes,
    /// its handle none. So a caller that reads the handle first ([`SetHandle::get`]) and returns
    /// on none never reaches a span no open wrote.
    pub unsafe fn first(self, base: NonNull<u8>) -> NonNull<u8> {
        debug_assert!(
            !base.as_ptr().wrapping_add(self.at as usize).is_null(),
            "a span leaves the address space of its handle's block"
        );
        // SAFETY: the caller's contract: the offset stays inside the block `base` starts.
        unsafe { base.add(self.at as usize) }
    }
}

/// Lend each table `lines` names its rows by `lend`, as many as `counts` states for its line and at
/// most its room, and tell it where they lie, as its line's [`Shape`] says: the one walk of a
/// description, each table's rows the arena's next span in the lines' order, each set's handle the
/// arena's first byte. Once a table is refused it and every table after it are
/// lent no rows, and `lend` keeps the refusal ([`TableLender::finish`]). The arena takes [`seq_bytes`] of the lines under `counts`.
///
/// # Safety
/// For each line, at `seq` from `base`, aligned, reached by nothing else during the call: for a
/// [`Shape::Seq`] line a [`LentSeq`] of a table of rows of some `T` that holds no value, `T`'s size
/// the line's `stride` (as [`SeqPlace::of`] states it, which holds `T`'s alignment to an arena's
/// spans); for a [`Shape::Column`] line the [`Span`] of such a column, which holds no value; for a
/// [`Shape::Handle`] line the handle of a set whose columns are lent by these lines.
#[inline(never)]
pub unsafe fn lend_seqs(
    base: NonNull<u8>,
    lines: &[SeqPlace],
    counts: &RowCounts,
    lend: &mut TableLender<'_>,
) {
    for line in lines {
        let at = base.as_ptr().wrapping_add(line.seq as usize);
        let (rows, ceiling, stride) = (counts.of(line), line.room as usize, line.stride as usize);
        match line.shape {
            Shape::Seq => {
                let (rows, room) = lend.lend_stride(rows, ceiling, stride);
                // SAFETY: the caller's contract for the sequence; the rows are a span the arena
                // lent to this table alone, of `room` rows of `stride` bytes, or a span of no
                // rows, either starting on `ARENA_ALIGN`, which is at least the rows' alignment.
                unsafe { write_seq(base, line.seq as usize, rows, room) };
            }
            Shape::Column => {
                let span = lend.lend_span(rows, ceiling, stride);
                // SAFETY: the caller's contract for the column; it is written through the raw
                // pointer, so no reference to the set that holds it is made.
                unsafe { write_column(at, span, line.slots.step(line.stride)) };
            }
            Shape::Handle => {
                let handle = Some(lend.base());
                // SAFETY: the caller's contract for the handle, written as the column is.
                unsafe { at.cast::<Option<NonNull<u8>>>().write(handle) };
            }
        }
    }
}

/// The bytes [`lend_seqs`] takes of an arena for `lines` under `counts`: each line's span, as the
/// arena rounds it. The plan's count of what a description names, so the plan and the lend read
/// one fact. `None` past the address space.
pub const fn seq_bytes(lines: &[SeqPlace], counts: &RowCounts) -> Option<usize> {
    let mut sum = 0usize;
    let mut rest = lines;
    while let [line, tail @ ..] = rest {
        sum = match Arena::stride_bytes(counts.of(line), line.stride as usize) {
            Some(span) => match sum.checked_add(span) {
                Some(sum) => sum,
                None => return None,
            },
            None => return None,
        };
        rest = tail;
    }
    Some(sum)
}

/// Where the table `line` names, its sequence at `base`, keeps its rows, and how many it was given:
/// what a test of a description reads to hold the rows of each table where the description says.
///
/// # Safety
/// A [`LentSeq`] lies at the line's `seq` from `base`, aligned, and nothing writes it during the
/// call.
pub unsafe fn seq_rows(base: NonNull<u8>, line: &SeqPlace) -> (Option<NonNull<u8>>, u32) {
    let seq = base
        .as_ptr()
        .wrapping_add(line.seq as usize)
        .cast::<LentSeq<u8>>()
        .cast_const();
    // SAFETY: the caller's contract; the fields are read through the raw pointer, as `LentSeq` is
    // `repr(C)` and lies at the same offsets whatever its row type.
    let (base, room) = unsafe {
        (
            core::ptr::addr_of!((*seq).base).read(),
            core::ptr::addr_of!((*seq).room).read(),
        )
    };
    (base.is_lent().then(|| base.decode()), room)
}

/// Tell the [`LentSeq`] at `seq` from `base` that its `room` rows lie at `rows` and none holds a
/// value: the write the walk of a description ends in, one body for every row type.
///
/// # Safety
/// A [`LentSeq`] of rows of some `T` lies at `seq` from `base`, aligned, and holds no value; the
/// `room` rows of `T` at `rows` are aligned for `T` and reached by nothing but that sequence for
/// as long as it lives.
unsafe fn write_seq(base: NonNull<u8>, seq: usize, rows: NonNull<u8>, room: u32) {
    // `LentSeq` is `repr(C)`, so its fields lie at the same offsets whatever its row type; they are
    // written through the raw pointer, so no reference to the sequence or its rows is made.
    let seq = base.as_ptr().wrapping_add(seq).cast::<LentSeq<u8>>();
    // SAFETY: the caller's contract.
    unsafe {
        core::ptr::addr_of_mut!((*seq).base).write(BiasedBase::encode(rows));
        core::ptr::addr_of_mut!((*seq).len).write(0);
        core::ptr::addr_of_mut!((*seq).room).write(room);
    }
}

/// The lent table at `seq` as the bodies every column shares take it ([`take_row_at`] and the
/// rest): its first row, the place a table lent none reads (`BiasedBase`) for one, whose room of
/// zero keeps every body from it, and the place of its length.
///
/// # Safety
/// `seq` points at a live [`LentSeq`] of rows of some type.
#[inline(always)]
unsafe fn lent_column(seq: NonNull<LentSeq<u8>>) -> (*mut u8, NonNull<u32>) {
    let seq = seq.as_ptr();
    // SAFETY: the caller's contract. `LentSeq` is `repr(C)`, so its fields lie at the same offsets
    // whatever its row type; the first row is read and the length's place taken through the raw
    // pointer, so no reference to a table of another row type is made.
    unsafe {
        let first = (*seq).base.decode().as_ptr();
        (
            first,
            NonNull::new_unchecked(core::ptr::addr_of_mut!((*seq).len)),
        )
    }
}

/// [`take_row_at`] of the lent table at `seq` (`LentSeq::push`).
///
/// # Safety
/// `seq` points at a live [`LentSeq`] of rows of some `T` whose size is `stride`, reached by
/// nothing else during the call, and the caller writes a whole `T` at the place handed back before
/// anything reads the table.
#[inline(never)]
unsafe fn take_row_erased(seq: NonNull<LentSeq<u8>>, stride: usize) -> Option<NonNull<u8>> {
    // SAFETY: the caller's contract; a table lent rows has its room of them at its first row, and
    // one lent none has a room of zero.
    unsafe {
        let room = (*seq.as_ptr()).room;
        let (first, len) = lent_column(seq);
        take_row_at(first, len, room, stride)
    }
}

/// [`remove_row_at`] of the lent table at `seq` (`LentSeq::remove`).
///
/// # Safety
/// `seq` points at a live [`LentSeq`] of rows of some `T` whose size is `stride`, reached by
/// nothing else during the call, and `out` is valid for a write of `stride` bytes apart from the
/// table's rows.
#[inline(never)]
unsafe fn remove_erased(seq: NonNull<LentSeq<u8>>, index: usize, stride: usize, out: NonNull<u8>) {
    // SAFETY: the caller's contract, which is `remove_row_at`'s.
    unsafe {
        let (first, len) = lent_column(seq);
        remove_row_at(first, len, index, stride, out);
    }
}

/// [`retain_rows_at`] of the lent table at `seq` (`LentSeq::retain`).
///
/// # Safety
/// `seq` points at a live [`LentSeq`] of rows of some `T` whose size is `stride`, reached by
/// nothing else during the call but `keep`, which reads the row it is handed as a `T` and nothing
/// else of the table; `drop_one` drops a `T`.
#[inline(never)]
unsafe fn retain_erased(
    seq: NonNull<LentSeq<u8>>,
    stride: usize,
    keep: &mut dyn FnMut(NonNull<u8>) -> bool,
    drop_one: unsafe fn(*mut u8),
) {
    // SAFETY: the caller's contract, which is `retain_rows_at`'s.
    unsafe {
        let (first, len) = lent_column(seq);
        retain_rows_at(first, len, stride, keep, drop_one);
    }
}

/// [`drop_rows_from`] of the lent table at `seq` (`LentSeq::drop_from`).
///
/// # Safety
/// `seq` points at a live [`LentSeq`] of rows of some `T` whose size is `stride`, reached by
/// nothing else during the call, and `drop_one` drops a `T`.
#[inline(never)]
unsafe fn drop_tail_erased(
    seq: NonNull<LentSeq<u8>>,
    from: usize,
    stride: usize,
    drop_one: unsafe fn(*mut u8),
) {
    // SAFETY: the caller's contract, which is `drop_rows_from`'s.
    unsafe {
        let (first, len) = lent_column(seq);
        drop_rows_from(first, len, from, stride, drop_one);
    }
}

// ---- The bodies every column shares, wherever it keeps its rows -----------------------------
//
// A column is its rows and its length, which need not lie together: a lent table keeps the
// pointer to its rows beside its length, and a column whose owner lends it its rows for each
// call keeps its length alone. So these bodies are handed the first row and the length's place
// apart, and reach a row only from the first row: never from where the length lies, whose
// pointer may be another value's (a table's `&mut`) and reaches no row.

/// The place of the row after the last of a column, counted as holding a value: the caller writes
/// one there at once. `None`, nothing counted, when its length is its `room`.
///
/// # Safety
/// `len` points at the column's length, at most `room`, valid for reads and writes and reached by
/// nothing else during the call. The `room` rows from `first`, `stride` bytes apart, are the
/// column's, a row past the length holding no value; `first` is null only where `room` is zero.
/// The caller writes a whole row at the place handed back before anything reads the column.
#[inline(never)]
pub(crate) unsafe fn take_row_at(
    first: *mut u8,
    len: NonNull<u32>,
    room: u32,
    stride: usize,
) -> Option<NonNull<u8>> {
    let len = len.as_ptr();
    // SAFETY: the caller's contract. `len < room`, so the row at `len` is one of the column's,
    // `len` strides from the first, and holds no value.
    unsafe {
        let held = *len;
        if held == room {
            return None;
        }
        let at = first.add((held as usize).wrapping_mul(stride));
        *len = held.wrapping_add(1);
        Some(NonNull::new_unchecked(at))
    }
}

/// Move the value at `index` of a column out to `out`, the rows after it moving down over it and
/// the length one less. Panics when `index` is past the column's values, as `Vec::remove` does.
///
/// # Safety
/// `len` points at the column's length, valid for reads and writes and reached by nothing else
/// during the call; the rows from `first`, `stride` bytes apart, below the length hold the
/// column's values; `out` is valid for a write of `stride` bytes apart from them.
#[inline(never)]
pub(crate) unsafe fn remove_row_at(
    first: *mut u8,
    len: NonNull<u32>,
    index: usize,
    stride: usize,
    out: NonNull<u8>,
) {
    let len = len.as_ptr();
    // SAFETY: the caller's contract. `index` is below the length, so the column has rows, the
    // value at `index` is copied out once, and the rows after it, which hold values, move down over
    // it before the length drops by one.
    unsafe {
        let held = *len as usize;
        assert!(
            index < held,
            "removal index {index} is past a lent table of {held} values"
        );
        let at = first.add(index.wrapping_mul(stride));
        core::ptr::copy_nonoverlapping(at, out.as_ptr(), stride);
        let after = held.wrapping_sub(index).wrapping_sub(1);
        core::ptr::copy(at.add(stride), at, after.wrapping_mul(stride));
        *len = (*len).wrapping_sub(1);
    }
}

/// Keep the values of a column that `keep` answers `true` for, each asked once and in order, and
/// drop each other one where it lies by `drop_one`, the rows after it moving down over it. The
/// length is cut to the row before its value is dropped, so a drop that panics leaks the rows after
/// it rather than letting them be dropped twice.
///
/// # Safety
/// As [`remove_row_at`]'s for `first` and `len`, the column reached by nothing else during the
/// call but `keep`, which reads the row it is handed and nothing else of the column; `drop_one`
/// drops a row's value.
#[inline(never)]
pub(crate) unsafe fn retain_rows_at(
    first: *mut u8,
    len: NonNull<u32>,
    stride: usize,
    keep: &mut dyn FnMut(NonNull<u8>) -> bool,
    drop_one: unsafe fn(*mut u8),
) {
    let len = len.as_ptr();
    // SAFETY: the caller's contract. Each row below the length holds a value; one refused is
    // dropped once, with the length cut before it, and the rows after it, which hold values, move
    // down over it before the length counts them.
    unsafe {
        let mut index = 0usize;
        loop {
            let held = *len as usize;
            if index >= held {
                return;
            }
            let at = first.add(index.wrapping_mul(stride));
            if keep(NonNull::new_unchecked(at)) {
                index = index.wrapping_add(1);
                continue;
            }
            // Below the length, which is a `u32`.
            *len = index as u32;
            drop_one(at);
            let after = held.wrapping_sub(index).wrapping_sub(1);
            core::ptr::copy(at.add(stride), at, after.wrapping_mul(stride));
            *len = held.wrapping_sub(1) as u32;
        }
    }
}

/// Drop the values of a column from `from` on, each by `drop_one`. The length is cut first, so a
/// drop that panics leaks the rows after it rather than letting them be dropped twice. Nothing when
/// the column holds no more than `from` values.
///
/// # Safety
/// As [`remove_row_at`]'s for `first` and `len`; `drop_one` drops a row's value.
#[inline(never)]
pub(crate) unsafe fn drop_rows_from(
    first: *mut u8,
    len: NonNull<u32>,
    from: usize,
    stride: usize,
    drop_one: unsafe fn(*mut u8),
) {
    let len = len.as_ptr();
    // SAFETY: the caller's contract. The rows from `from` to the old length held values, which the
    // length no longer covers, so each is dropped once, by `drop_one`.
    unsafe {
        let held = *len as usize;
        if from >= held {
            return;
        }
        // Below the length, which is a `u32`.
        *len = from as u32;
        drop_rows(
            first.add(from.wrapping_mul(stride)),
            held.wrapping_sub(from),
            stride,
            drop_one,
        );
    }
}

impl<T> Drop for LentSeq<T> {
    fn drop(&mut self) {
        // Rows that need no drop leave nothing to do: a length written here would be the last
        // write to a table no one reads again, a store at every site that drops one.
        if core::mem::needs_drop::<T>() {
            self.drop_from(0);
        }
    }
}

/// A region's description: the lines that place its tables' rows ([`SeqPlace`]) and the offsets of
/// the tables' handles to the region's key arena, at most `MAX` of each. A constant of the
/// region's type, joined from its tables' own descriptions (`SlotMap::place` and the like) by
/// const fns, so one walk of it ([`lend_region`](crate::key_arena::lend_region)) joins every table
/// of a session to its rows and its keys, whichever kinds the build keeps.
///
/// [`SlotMap::place`]: crate::slot_map::SlotMap::place
#[derive(Clone, Copy, Debug)]
pub struct RegionLines<const MAX: usize> {
    seqs: [SeqPlace; MAX],
    seq_count: usize,
    keys: [usize; MAX],
    key_count: usize,
}

impl<const MAX: usize> RegionLines<MAX> {
    /// A description of no line.
    pub const EMPTY: Self = Self {
        seqs: [SeqPlace {
            seq: 0,
            room: 0,
            stride: 0,
            count: RowCount::Bound,
            shape: Shape::Seq,
            slots: SlotsLie::None,
        }; MAX],
        seq_count: 0,
        keys: [0; MAX],
        key_count: 0,
    };

    /// This description and the line `line`. A description past `MAX` lines stops the build that
    /// writes it.
    pub const fn seq(mut self, line: SeqPlace) -> Self {
        let placed = match self.seqs.split_at_mut_checked(self.seq_count) {
            Some((_, [free, ..])) => {
                *free = line;
                true
            }
            _ => false,
        };
        assert!(
            placed,
            "a region's description holds every line of its tables"
        );
        self.seq_count = self.seq_count.wrapping_add(1);
        self
    }

    /// This description and each of `lines`, in order.
    pub const fn seqs(mut self, lines: &[SeqPlace]) -> Self {
        let mut rest = lines;
        while let [line, tail @ ..] = rest {
            self = self.seq(*line);
            rest = tail;
        }
        self
    }

    /// This description and a table's handle to the key arena at `at` in the region: a
    /// [`LentKeys`](crate::key_arena::LentKeys). Past `MAX` handles it stops the build.
    pub const fn keys_at(mut self, at: usize) -> Self {
        let placed = match self.keys.split_at_mut_checked(self.key_count) {
            Some((_, [free, ..])) => {
                *free = at;
                true
            }
            _ => false,
        };
        assert!(
            placed,
            "a region's description holds every key handle of its tables"
        );
        self.key_count = self.key_count.wrapping_add(1);
        self
    }

    /// This description and the line of a set's handle at `at` where the policy `P`'s sets lend
    /// their tables their rows by one ([`Storage::ROWS_LENT_BY_SET`]); this description alone
    /// elsewhere.
    pub const fn set_handle<P: Storage>(self, at: usize) -> Self {
        if P::ROWS_LENT_BY_SET {
            self.seq(SeqPlace::handle(at))
        } else {
            self
        }
    }

    /// This description and every line of `other`, each moved `by` bytes on: the description of
    /// a part of the region that lies `by` bytes from its start.
    pub const fn with<const PART: usize>(mut self, other: &RegionLines<PART>, by: usize) -> Self {
        let mut seqs = other.seq_lines();
        while let [line, tail @ ..] = seqs {
            self = self.seq(SeqPlace {
                seq: SeqPlace::offset((line.seq as usize).wrapping_add(by)),
                ..*line
            });
            seqs = tail;
        }
        let mut keys = other.key_lines();
        while let [at, tail @ ..] = keys {
            self = self.keys_at(at.wrapping_add(by));
            keys = tail;
        }
        self
    }

    /// The lines that place the tables' rows.
    pub const fn seq_lines(&self) -> &[SeqPlace] {
        match self.seqs.split_at_checked(self.seq_count) {
            Some((lines, _)) => lines,
            None => &self.seqs,
        }
    }

    /// Where the tables keep their handles to the key arena.
    pub const fn key_lines(&self) -> &[usize] {
        match self.keys.split_at_checked(self.key_count) {
            Some((keys, _)) => keys,
            None => &self.keys,
        }
    }
}

impl<T> SeqBacking<T> for LentSeq<T> {
    #[inline(always)]
    fn empty() -> Self {
        Self {
            base: BiasedBase::NONE,
            len: 0,
            room: 0,
            _owns: PhantomData,
        }
    }

    fn as_slice(&self) -> &[T] {
        // SAFETY: the first `len` rows hold values, and `base` is aligned and non-null even for a
        // table lent nothing.
        unsafe { core::slice::from_raw_parts(self.rows().as_ptr(), self.len()) }
    }

    fn as_mut_slice(&mut self) -> &mut [T] {
        // SAFETY: as `as_slice`, and `&mut self` makes this the only borrow of them.
        unsafe { core::slice::from_raw_parts_mut(self.rows().as_ptr(), self.len()) }
    }

    fn row_place(&mut self, index: usize) -> Option<NonNull<T>> {
        // SAFETY: a row the length covers, inside the rows the table was lent.
        (index < self.len()).then(|| unsafe { self.rows().add(index) })
    }

    // `len` never passes `room`, so the counts below are exact.
    fn free_slots(&self) -> usize {
        self.room().wrapping_sub(self.len())
    }

    fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        self.len = self.len.wrapping_sub(1);
        // SAFETY: the row at the old last index held a value, which the length no longer covers,
        // so it is read out once.
        Some(unsafe { self.rows().as_ptr().add(self.len()).read() })
    }

    fn retain<F: FnMut(&T) -> bool>(&mut self, mut keep: F) {
        // Each value is asked once, in order: one taken out moves the next to where it stood.
        let mut keep_row = |row: NonNull<u8>| {
            // SAFETY: `retain_erased` hands each row holding a value of `T` once, while this call
            // borrows the table, and nothing changes the row during the read.
            keep(unsafe { row.cast::<T>().as_ref() })
        };
        // SAFETY: the table is a live `LentSeq` of rows of `T`, `size_of::<T>()` bytes apart,
        // reached by this borrow and the closure's read of the row it is handed alone, and
        // `drop_row::<T>` drops a `T`.
        unsafe {
            retain_erased(
                self.erased(),
                core::mem::size_of::<T>(),
                &mut keep_row,
                drop_row::<T>,
            );
        }
    }

    fn clear(&mut self) {
        self.drop_from(0);
    }

    fn truncate(&mut self, len: usize) {
        self.drop_from(len);
    }
}

impl<T> SeqGrow<T> for LentSeq<T> {
    fn remove(&mut self, index: usize) -> T {
        let mut out = core::mem::MaybeUninit::<T>::uninit();
        // SAFETY: the table is a live `LentSeq` of rows of `T`, `size_of::<T>()` bytes apart,
        // reached by this borrow alone, and `out` is a place for one `T` apart from its rows;
        // `remove_erased` moves a whole value there or panics, so `out` holds one after it.
        unsafe {
            remove_erased(
                self.erased(),
                index,
                core::mem::size_of::<T>(),
                NonNull::from(&mut out).cast::<u8>(),
            );
            out.assume_init()
        }
    }
    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>> {
        self.refuse_unlent();
        // SAFETY: the table is a live `LentSeq` of rows of `T`, `size_of::<T>()` bytes apart,
        // reached by this borrow alone, and the row handed back is written at once, below.
        match unsafe { take_row_erased(self.erased(), core::mem::size_of::<T>()) } {
            Some(at) => {
                // SAFETY: a row this table was lent, holding no value, aligned for `T`, which the
                // length counts already and nothing reads before this write.
                unsafe { at.cast::<T>().as_ptr().write(value) };
                Ok(())
            }
            None => Err(CapacityFull(value)),
        }
    }
    unsafe fn push_in_place(
        &mut self,
        write: impl FnOnce(&mut core::mem::MaybeUninit<T>),
    ) -> Option<&mut T> {
        self.refuse_unlent();
        if self.len == self.room {
            return None;
        }
        // SAFETY: `len < room`, so the row at `len` is one this table was lent and holds no
        // value; a `MaybeUninit<T>` has the layout of `T`.
        let row = unsafe {
            &mut *self
                .rows()
                .as_ptr()
                .add(self.len())
                .cast::<core::mem::MaybeUninit<T>>()
        };
        write(&mut *row);
        self.len = self.len.wrapping_add(1);
        // SAFETY: the caller's contract: `write` left a whole value in the row.
        Some(unsafe { row.assume_init_mut() })
    }
    fn push_with<F: FnOnce() -> T>(&mut self, make: F) -> bool {
        self.refuse_unlent();
        if self.len == self.room {
            return false;
        }
        // SAFETY: as `push`; `make` panicking leaves the row and the length as they were.
        unsafe { self.rows().as_ptr().add(self.len()).write(make()) };
        self.len = self.len.wrapping_add(1);
        true
    }
    fn resize(&mut self, len: usize, fill: T) -> Result<(), CapacityFull<()>>
    where
        T: Clone,
    {
        self.refuse_unlent();
        if len > self.room() {
            return Err(CapacityFull(()));
        }
        self.drop_from(len);
        while self.len() < len {
            // Within the rows checked above, so every push is taken.
            if self.push(fill.clone()).is_err() {
                break;
            }
        }
        Ok(())
    }
    fn extend_from_slice(&mut self, src: &[T]) -> Result<(), CapacityFull<()>>
    where
        T: Copy,
    {
        self.refuse_unlent();
        if src.len() > self.room().wrapping_sub(self.len()) {
            return Err(CapacityFull(()));
        }
        // SAFETY: the `src.len()` rows from `len` are rows this table was lent, checked above, and
        // hold no value; `T: Copy` is copied bitwise. The new length is within `room`, a `u32`.
        unsafe {
            core::ptr::copy_nonoverlapping(
                src.as_ptr(),
                self.rows().as_ptr().add(self.len()),
                src.len(),
            );
        }
        self.len = self.len().wrapping_add(src.len()) as u32;
        Ok(())
    }
}

impl<T> IntoIterator for LentSeq<T> {
    type Item = T;
    type IntoIter = LentIntoIter<T>;

    fn into_iter(self) -> LentIntoIter<T> {
        // The values move to the iterator, which drops what it is not asked for.
        let seq = core::mem::ManuallyDrop::new(self);
        LentIntoIter {
            base: seq.rows(),
            next: 0,
            end: seq.len(),
            _owns: PhantomData,
        }
    }
}

/// The values of a lent table, taken out of it in order.
pub struct LentIntoIter<T> {
    base: NonNull<T>,
    next: usize,
    end: usize,
    _owns: PhantomData<T>,
}

// SAFETY: as `LentSeq`'s: the iterator owns the values it has not handed out yet.
unsafe impl<T: Send> Send for LentIntoIter<T> {}
// SAFETY: as `Send`; a shared iterator hands out nothing.
unsafe impl<T: Sync> Sync for LentIntoIter<T> {}

impl<T> Iterator for LentIntoIter<T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        if self.next == self.end {
            return None;
        }
        let index = self.next;
        // Below `end`, checked above.
        self.next = self.next.wrapping_add(1);
        // SAFETY: the rows `next..end` hold values this iterator owns; this one is read out once
        // and the cursor has passed it.
        Some(unsafe { self.base.as_ptr().add(index).read() })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.end.wrapping_sub(self.next);
        (left, Some(left))
    }
}

impl<T> ExactSizeIterator for LentIntoIter<T> {}

impl<T> Drop for LentIntoIter<T> {
    fn drop(&mut self) {
        let (from, left) = (self.next, self.end.wrapping_sub(self.next));
        self.next = self.end;
        // SAFETY: the rows `from..end` hold values no call handed out; each is dropped here once.
        unsafe {
            core::ptr::drop_in_place(core::ptr::slice_from_raw_parts_mut(
                self.base.as_ptr().add(from),
                left,
            ));
        }
    }
}

/// The alignment every span an [`Arena`] lends starts on: the widest a scalar of a row asks for
/// on the targets wz builds for (`u128` on a 64-bit host), which [`Arena::lend`] checks of each
/// row type when the build is compiled. One alignment for every span makes an arena the sum of its
/// spans, in whatever order they are lent.
pub const ARENA_ALIGN: usize = 16;

// A counted table's heads lie at the start of its cells, which start on an arena's alignment.
const _: () = assert!(ARENA_ALIGN >= CELL_HEAD && ARENA_ALIGN & (CELL_HEAD - 1) == 0);

/// What a length is rounded up by before [`ARENA_ALIGN`]'s multiple is cut from it.
const ARENA_ROUND_UP: usize = ARENA_ALIGN - 1;

/// What an arena of no bytes points at ([`Arena::empty`]): an address aligned as every span of an
/// arena starts.
#[repr(align(16))]
struct SpanStart;

const _: () = assert!(
    core::mem::align_of::<SpanStart>() == ARENA_ALIGN,
    "an empty arena's spans start aligned as every arena's do"
);

static NO_BYTES: SpanStart = SpanStart;

/// Memory reserved once for the tables of a session, lent to them in spans: each table of the
/// [`Lent`] policy is one span (`docs/c-abi-no-heap-pools.md`, section 5).
///
/// It lends and never takes back. A session lends every table it holds when it opens, and the
/// arena's owner releases the memory whole once every table lent from it is gone, so a lent span
/// is never handed out twice and no table outlives its memory. What the arena knows of itself is
/// its size and its high-water mark: the bytes lent so far, which only grow, so once every table
/// is lent the mark is what the session took, and a reservation sized right leaves nothing over.
#[derive(Debug)]
pub struct Arena {
    base: NonNull<u8>,
    bytes: usize,
    lent: usize,
    /// Whether every byte not lent yet is zero ([`Self::over_zeroed`]): a table whose empty state
    /// is all-zero bytes is then lent as the memory lies.
    zeroed: bool,
}

/// Why an [`Arena`] lent no table. A refused lend takes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LendRefused {
    /// More rows than the table's type allows: the build's ceiling `N`.
    OverCeiling {
        /// The rows asked for.
        rows: usize,
        /// The ceiling.
        ceiling: usize,
    },
    /// The span does not fit in what is left of the arena.
    Exhausted {
        /// The bytes of the span; `None` past the address space.
        asked: Option<usize>,
        /// The bytes left.
        left: usize,
    },
}

impl fmt::Display for LendRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OverCeiling { rows, ceiling } => write!(
                f,
                "a lent table of {rows} rows is over the {ceiling} its build allows"
            ),
            Self::Exhausted {
                asked: Some(asked),
                left,
            } => write!(
                f,
                "a lent table of {asked} bytes is over the {left} the arena has left"
            ),
            Self::Exhausted { asked: None, left } => write!(
                f,
                "a lent table past the address space is over the {left} bytes the arena has left"
            ),
        }
    }
}

impl core::error::Error for LendRefused {}

/// The rows of a table a lender lent ([`TableLender::unmade`]) with no table made over them yet:
/// it holds no value and drops none, so whoever holds it until the table is made owes nothing on a
/// refusal between. The one table over the rows is made by consuming it ([`Self::table`]).
pub struct UnmadeTable<T, const N: usize> {
    at: NonNull<T>,
    room: u32,
}

impl<T, const N: usize> UnmadeTable<T, N> {
    /// The table over the rows, none of them holding a value.
    pub fn table(self) -> BoundedVec<T, N, Lent> {
        // SAFETY: `TableLender::unmade` lent a span of `room` rows of `T` to nothing before, or a
        // span of no rows, starting on `ARENA_ALIGN`, which is at least `T`'s alignment (asserted
        // there); consumed here, so no other table is made over it. Or the dangling rows of none
        // of `Default`, which reach no memory.
        unsafe { BoundedVec::lent_over(self.at, self.room) }
    }
}

/// Rows of none: what is left once the table is made over the rows a holder kept.
impl<T, const N: usize> Default for UnmadeTable<T, N> {
    fn default() -> Self {
        Self {
            at: NonNull::dangling(),
            room: 0,
        }
    }
}

/// Lends the tables of a set from an [`Arena`] in the order they are asked, keeping the first
/// refusal: every table asked after it is lent no rows, as a table made without an arena is, and
/// [`Self::finish`] hands the refusal back. The set is built whole either way and given up whole,
/// once, so its maker has no path of its own for each table that gives up the ones before it.
pub struct TableLender<'a> {
    arena: &'a mut Arena,
    refused: Option<LendRefused>,
}

impl<'a> TableLender<'a> {
    /// A lender of the tables of one set from `arena`.
    pub fn new(arena: &'a mut Arena) -> Self {
        Self {
            arena,
            refused: None,
        }
    }

    /// The span of `rows` rows of `stride` bytes, at most `ceiling`, as the arena lends it
    /// (`Arena::take_rows`). Once a table is refused, this one among them, a span of no rows
    /// where the arena has got to, which takes nothing and starts on [`ARENA_ALIGN`] as every span
    /// does: the table made over it holds no value, as a full one, so its maker needs no path of
    /// its own for a refusal.
    ///
    /// The rows are `stride` bytes each, counted here: every table of rows is lent through this
    /// one body, out of line, the arena's own lends ([`Arena::lend`], `Arena::vacant`) among
    /// them, so the arena's bump is written once and each table carries no count and no refusal's
    /// bookkeeping of its own.
    #[inline(never)]
    pub(crate) fn lend_stride(
        &mut self,
        rows: usize,
        ceiling: usize,
        stride: usize,
    ) -> (NonNull<u8>, u32) {
        let bytes = Arena::stride_bytes(rows, stride);
        if self.refused.is_none() {
            match self.arena.take_rows(rows, ceiling, bytes) {
                Some(span) => return span,
                None => self.refused = Some(self.arena.refusal(rows, ceiling, bytes)),
            }
        }
        (self.arena.next_span(), 0)
    }

    /// The span of a set column of `rows` rows of `stride` bytes, at most `ceiling`, as
    /// [`Self::lend_stride`] lends it, named by its offset from the arena's first byte
    /// ([`Self::base`]). A column addresses its rows in 32 bits from there, so a span that would
    /// start past them is refused as one past what the arena has left, taking nothing; a refused
    /// column is lent no rows.
    pub(crate) fn lend_span(&mut self, rows: usize, ceiling: usize, stride: usize) -> Span {
        let start = self.arena.lent;
        if self.refused.is_none() && Span::new(start, 0).is_none() {
            self.refused = Some(LendRefused::Exhausted {
                asked: Arena::stride_bytes(rows, stride),
                left: 0,
            });
        }
        let (_, room) = self.lend_stride(rows, ceiling, stride);
        Span::new(start, room).unwrap_or_default()
    }

    /// The arena's first byte, of the whole arena's provenance: the handle of a set whose columns
    /// it lends ([`Span`]).
    pub(crate) fn base(&self) -> NonNull<u8> {
        self.arena.base
    }

    /// The table `lend` lends from the arena; the table of no rows when it is refused or a table
    /// before it was.
    pub fn lend_with<T: Default>(
        &mut self,
        lend: impl FnOnce(&mut Arena) -> Result<T, LendRefused>,
    ) -> T {
        if self.refused.is_none() {
            match lend(&mut *self.arena) {
                Ok(table) => return table,
                Err(why) => self.refused = Some(why),
            }
        }
        T::default()
    }

    /// A table of `rows` rows of `T`, at most the build's ceiling `N`, as [`Arena::lend`] lends
    /// one; a table of no rows, which takes no value, once a table is refused, this one among them.
    pub fn table<T, const N: usize>(&mut self, rows: usize) -> BoundedVec<T, N, Lent> {
        self.unmade(rows).table()
    }

    /// The rows of a table of `rows` rows of `T`, at most the build's ceiling `N`, lent as
    /// [`Self::table`] lends them with no table made over them yet ([`UnmadeTable`]); rows of none
    /// once a table is refused, this one among them.
    pub fn unmade<T, const N: usize>(&mut self, rows: usize) -> UnmadeTable<T, N> {
        const {
            assert!(
                core::mem::align_of::<T>() <= ARENA_ALIGN,
                "a row of a lent table asks for more alignment than an arena's spans start on"
            )
        };
        let (at, room) = self.lend_stride(rows, N, core::mem::size_of::<T>());
        UnmadeTable {
            at: at.cast::<T>(),
            room,
        }
    }

    /// A table of `count` buffers of `size` bytes, as [`Arena::lend_byte_cells`] lends one; a
    /// table of no buffer once a table is refused, this one among them.
    pub fn byte_cells(&mut self, size: usize, count: usize) -> LentByteCells {
        self.byte_cells_of(size, count)
    }

    /// [`Self::byte_cells`] with the hold of the form `F` ([`CellFlag`]).
    pub fn byte_cells_of<F: CellFlag>(&mut self, size: usize, count: usize) -> LentByteCells<F> {
        // SAFETY: `cells_record` answers a record laid in the arena, whose memory outlives every
        // copy of the table and every buffer it lends, or the record of no cell.
        unsafe { LentByteCells::at_record(self.cells_record(size, count)) }
    }

    /// The record of a table of `count` cells of `size` bytes lent here, laid; the record of no
    /// cell for a table of none, or once a table is refused, this one among them. Untyped and out
    /// of line: every table of byte cells of every form of flag is lent through this one body.
    #[inline(never)]
    fn cells_record(&mut self, size: usize, count: usize) -> NonNull<u8> {
        match self.zeroed_span(Arena::byte_cells_bytes(size, count)) {
            // SAFETY: the span was lent here to this table alone, aligned to `ARENA_ALIGN` and
            // zero, of a record, `count` links and `count` cells of `size` bytes
            // (`Arena::byte_cells_bytes`, which refuses a size or a count no record holds).
            Some(at) if count != 0 && unsafe { byte_cells::lay_record(at, size, count) } => at,
            _ => byte_cells::no_cells(),
        }
    }

    /// A counted table of `count` buffers of `size` bytes, each behind the head that counts its
    /// holders ([`CountedByteCells`]), as [`Arena::lend_counted_cells_of`] lends one; a table of no
    /// buffer once a table is refused, this one among them.
    pub fn counted_cells_of<F: CellFlag>(
        &mut self,
        size: usize,
        count: usize,
    ) -> CountedByteCells<F> {
        self.zeroed_span(Arena::counted_cells_bytes(size, count))
            .and_then(|at| {
                // SAFETY: the span was lent here to the counted table alone, zero, aligned to
                // `ARENA_ALIGN`, a whole number of heads (asserted beside it), and holds `count`
                // cells of their stride; its memory is the arena's, held as long as any copy of
                // the table and any buffer of it.
                unsafe { CountedByteCells::within(at, count, size) }
            })
            .unwrap_or(CountedByteCells::none())
    }

    /// A span of `bytes` lent whole to the caller, starting on [`ARENA_ALIGN`] and written by
    /// nothing, as [`Arena::lend_span`] lends it; none once a table is refused, this span among
    /// them.
    pub fn span(&mut self, bytes: usize) -> Option<NonNull<u8>> {
        let (at, room) = self.lend_stride(1, 1, bytes);
        (room != 0).then_some(at)
    }

    /// A span of `bytes`, every byte zero, as [`Arena::lend_zeroed_span`] lends it; none once a
    /// table is refused, this one among them. Untyped and out of line, so every table of cells of
    /// every form of hold is lent through one body.
    #[inline(never)]
    fn zeroed_span(&mut self, bytes: Option<usize>) -> Option<NonNull<u8>> {
        if self.refused.is_none() {
            match self.arena.lend_zeroed_span(bytes) {
                Ok(at) => return Some(at),
                Err(why) => self.refused = Some(why),
            }
        }
        None
    }

    /// The first refusal, if a table was refused.
    pub fn finish(self) -> Result<(), LendRefused> {
        match self.refused {
            Some(why) => Err(why),
            None => Ok(()),
        }
    }
}

/// The bit of an [`At`] that names the body: an offset is on [`ARENA_ALIGN`], so its low bits are
/// free.
const IN_BODY: u32 = 1;

/// Where a table lies in an [`Arena`] its plan laid out: in which of the arena's two sections, and
/// its offset from that section's first byte, which the plan gave it as it added the table's span
/// to the bytes the section takes, so every table's offset and the arena's bytes are sums made
/// once. The head is the arena's first bytes and holds what an open writes: each table's record,
/// the small rows and the rows made as the session opens. The body follows it and holds what the
/// open leaves zero, a table's cells among them, so the pages an open writes are the head's few
/// and not one in each table's span. On [`ARENA_ALIGN`] and within 32 bits, as [`Self::laid`]
/// holds it; what lies there is read by a [`Laid`] arena.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct At(u32);

impl At {
    /// The arena's first byte, the head's.
    pub const START: Self = Self(0);

    /// The body's first byte.
    pub const BODY: Self = Self(IN_BODY);

    /// The table a plan lays out `offset` bytes into the arena's head: `None` off
    /// [`ARENA_ALIGN`] or past 32 bits, which the plan refuses as an arena it cannot lay out.
    pub const fn laid(offset: usize) -> Option<Self> {
        if !offset.is_multiple_of(ARENA_ALIGN) || offset > u32::MAX as usize {
            return None;
        }
        Some(Self(offset as u32))
    }

    /// Where the row after `sum` bytes of its section lies, in the arena's body where `body` says
    /// so: `sum` is a sum of spans ([`Arena::span`]), so on [`ARENA_ALIGN`] with nothing to judge.
    pub const fn after(sum: u32, body: bool) -> Self {
        debug_assert!((sum as usize).is_multiple_of(ARENA_ALIGN), "a sum of spans");
        Self((sum & !(ARENA_ROUND_UP as u32)) | if body { IN_BODY } else { 0 })
    }

    /// The same offset into the arena's body.
    pub const fn in_body(self) -> Self {
        Self(self.0 | IN_BODY)
    }

    /// Whether the table lies in the arena's body.
    pub const fn is_body(self) -> bool {
        self.0 & IN_BODY != 0
    }

    /// The offset from the first byte of the table's section.
    pub const fn offset(self) -> usize {
        (self.0 & !IN_BODY) as usize
    }

    /// The table after a span of `bytes` from here, in the same section, as [`Arena::span`]
    /// rounds it: the next table of a row the plan laid out as several tables one after another.
    /// Saturating, past what a plan lays out, which refused an arena past 32 bits.
    pub const fn past(self, bytes: usize) -> Self {
        let span = bytes.saturating_add(ARENA_ROUND_UP) & !ARENA_ROUND_UP;
        let next = self.offset().saturating_add(span);
        // A sum of spans is on the alignment, so one equal to the greatest was held to it by the
        // width of an address of 32 bits.
        let offset = if next >= u32::MAX as usize {
            !(ARENA_ROUND_UP as u32)
        } else {
            next as u32
        };
        Self(offset | (self.0 & IN_BODY))
    }

    /// The table `bytes` ahead of here, a whole number of spans, in the same section: where rows laid
    /// out past a room of the plan's own are moved into it. The section's first byte at the least.
    pub const fn ahead(self, bytes: usize) -> Self {
        debug_assert!(bytes.is_multiple_of(ARENA_ALIGN), "a sum of spans");
        let offset = self.offset().saturating_sub(bytes) as u32;
        Self(offset | (self.0 & IN_BODY))
    }

    /// The table after `rows` rows of `stride` bytes from here, as [`Arena::stride_bytes`]
    /// counts them.
    pub const fn past_rows(self, rows: usize, stride: usize) -> Self {
        self.past(rows.saturating_mul(stride))
    }

    /// The table after the links and the cells of a table of `count` cells of `size` bytes from
    /// here ([`Arena::cells_body_bytes`]), as a plan lays out the body of such a table; none
    /// for no cell.
    pub const fn past_cells(self, size: usize, count: usize) -> Self {
        self.past(match Arena::cells_body_bytes(size, count) {
            Some(bytes) => bytes,
            None => usize::MAX,
        })
    }
}

/// Where a table of cells lies in an [`Arena`] its plan laid out: its record in the head, which
/// the open writes, and its cells' links and its cells after them in the body, which it does not
/// ([`LentByteCells::RECORD_BYTES`], and [`LentByteCells::links_bytes`] and `size * count`
/// bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellsAt {
    /// Where its record lies.
    pub record: At,
    /// Where its links lie, its cells after them.
    pub cells: At,
}

impl Default for CellsAt {
    fn default() -> Self {
        Self::START
    }
}

impl CellsAt {
    /// The first table of an arena: its record at the head's first byte, its cells at the
    /// body's.
    pub const START: Self = Self {
        record: At::START,
        cells: At::BODY,
    };

    /// The table after a table of `count` cells of `size` bytes from here, as a plan lays out a
    /// row of several such tables one after another: past its record's span in the head and its
    /// links' and its cells' in the body; none for no cell.
    pub const fn past(self, size: usize, count: usize) -> Self {
        if count == 0 {
            return self;
        }
        Self {
            record: self.record.past(LentByteCells::RECORD_BYTES),
            cells: self.cells.past_cells(size, count),
        }
    }
}

/// An arena whose plan laid out every table it holds at an offset ([`At`]), over memory every
/// byte of which is zero: each table is made where its offset names, of the rows its plan counted,
/// with no cursor, no test, no refusal and no zeroing, its empty state the memory's zeros and a
/// table of cells its shape's two words. What the tests a cursor made of each span held holds
/// when the plan lays the arena out, once: the offsets and the arena's bytes are one sum, on the
/// alignment, within 32 bits; a table of cells holds at most a record's cells, each of a size a
/// record holds; each table's rows are counted under the ceiling of its type; a plan that breaks
/// one is refused, a region's when the build is compiled. A test of random plans lends every
/// table of each and finds it inside its row's span, apart from every other, of its row's shape.
#[derive(Clone, Copy, Debug)]
pub struct Laid {
    base: NonNull<u8>,
    /// The body's first byte, past the head's bytes.
    body: NonNull<u8>,
    /// The head's bytes and the arena's, which a build with debug assertions holds each table to.
    #[cfg(debug_assertions)]
    head: usize,
    #[cfg(debug_assertions)]
    bytes: usize,
}

impl Laid {
    /// The tables of `arena`, laid out by its plan, whose head takes the arena's first `head`
    /// bytes and whose body the rest.
    ///
    /// # Safety
    /// Every [`At`] this is handed, with the rows the table there is made of, was laid out by the
    /// plan `arena` was reserved by, which laid each table's span inside its section's bytes and
    /// apart from every other table's; `head` is at most the arena's bytes; nothing is lent of
    /// `arena` but through this, and each table is made once. Every byte of `arena` is zero
    /// ([`Arena::over_zeroed`]).
    pub const unsafe fn over(arena: &Arena, head: usize) -> Self {
        debug_assert!(arena.zeroed, "a laid arena's memory is zero");
        debug_assert!(head <= arena.bytes, "a head inside the arena");
        Self {
            base: arena.base,
            // SAFETY: the caller's: the head is inside the arena, so its end is a byte of it or
            // one past its last.
            body: unsafe { arena.base.add(head) },
            #[cfg(debug_assertions)]
            head,
            #[cfg(debug_assertions)]
            bytes: arena.bytes,
        }
    }

    /// The first byte of the table at `at`, `bytes` long, or of a place the plan laid out there
    /// with no table over it, whose bytes are its reader's to make of what it keeps there.
    pub fn at(&self, at: At, bytes: usize) -> NonNull<u8> {
        #[cfg(debug_assertions)]
        {
            let room = if at.is_body() {
                self.bytes.saturating_sub(self.head)
            } else {
                self.head
            };
            assert!(
                at.offset()
                    .checked_add(bytes)
                    .is_some_and(|end| end <= room),
                "a table its plan laid out past the arena"
            );
        }
        let _ = bytes;
        let first = if at.is_body() { self.body } else { self.base };
        // SAFETY: the plan laid the table inside its section of the arena (`Self::over`), so its
        // offset is a byte of it or one past its end.
        unsafe { NonNull::new_unchecked(first.as_ptr().add(at.offset())) }
    }

    /// The rows of a table of `rows` rows of `T` at `at`, with no table made over them yet; the
    /// plan counted them under the build's ceiling `N`, which a table holds them to.
    pub fn unmade<T, const N: usize>(&self, at: At, rows: usize) -> UnmadeTable<T, N> {
        const {
            assert!(
                core::mem::align_of::<T>() <= ARENA_ALIGN,
                "a row of a laid table asks for more alignment than an arena's spans start on"
            )
        };
        debug_assert!(rows <= N, "a plan counted rows past a table's ceiling");
        let room = rows.min(N);
        UnmadeTable {
            at: self
                .at(at, room.saturating_mul(core::mem::size_of::<T>()))
                .cast::<T>(),
            room: u32::try_from(room).unwrap_or(0),
        }
    }

    /// A table of `rows` rows of `T` at `at`, none holding a value.
    pub fn table<T, const N: usize>(&self, at: At, rows: usize) -> BoundedVec<T, N, Lent> {
        self.unmade(at, rows).table()
    }

    /// A table of `count` buffers of `size` bytes at `at`, its record laid and its cells zero,
    /// with the hold of the form `F`; the table of none for no cell.
    pub fn byte_cells_of<F: CellFlag>(
        &self,
        at: CellsAt,
        size: usize,
        count: usize,
    ) -> LentByteCells<F> {
        // SAFETY: `cells_record` answers a record laid in the arena, whose memory outlives every
        // copy of the table and every buffer it lends, or the record of no cell.
        unsafe { LentByteCells::at_record(self.cells_record(at, size, count)) }
    }

    /// [`Self::byte_cells_of`] with the hold of one thread.
    pub fn byte_cells(&self, at: CellsAt, size: usize, count: usize) -> LentByteCells {
        self.byte_cells_of(at, size, count)
    }

    /// The record of a table of `count` cells of `size` bytes at `at`, its shape and its cells'
    /// place written over the arena's zeros in the head, its cells untouched in the body; the
    /// record of no cell for none. Untyped, so every form of hold lays its tables by one body, and
    /// out of line, so a caller that makes several tables carries a call for each and not the body.
    #[inline(never)]
    fn cells_record(&self, at: CellsAt, size: usize, count: usize) -> NonNull<u8> {
        if count == 0 {
            return byte_cells::no_cells();
        }
        debug_assert!(
            Arena::byte_cells_bytes(size, count).is_some(),
            "a plan laid out a table of cells no record holds"
        );
        let record = self.at(at.record, LentByteCells::RECORD_BYTES);
        let links = self.at(
            at.cells,
            Arena::cells_body_bytes(size, count).unwrap_or(usize::MAX),
        );
        // SAFETY: the plan laid the record's span out in the head and the links' and the cells'
        // in the body for this table alone, each aligned to `ARENA_ALIGN`, of a shape a record
        // holds (`ArenaPlan`'s tables of cells), the body past the head within the arena's 32
        // bits; the arena's memory is zero (`Self::over`).
        unsafe {
            let cells = links.add(LentByteCells::links_bytes(count));
            byte_cells::write_shape(record, links, cells, size as u32, count as u32);
        }
        record
    }

    /// [`Self::byte_cells_of`] of a table whose cells lie before its links, in as many bytes: of cells
    /// of a layout of the size `size` that asks for a link's alignment or more, lent from the last down
    /// ([`LentByteCells::turned`]), so the first of them, the first of its links and what the plan laid
    /// right past the table lie side by side.
    pub fn byte_cells_before_links_of<F: CellFlag>(
        &self,
        at: CellsAt,
        size: usize,
        count: usize,
    ) -> LentByteCells<F> {
        if count == 0 {
            return LentByteCells::none();
        }
        let whole = Arena::cells_body_bytes(size, count);
        debug_assert!(
            whole.is_some() && size.is_multiple_of(core::mem::align_of::<byte_cells::CellLink>()),
            "a plan laid out a table of cells no record holds"
        );
        let record = self.at(at.record, LentByteCells::RECORD_BYTES);
        let cells = self.at(at.cells, whole.unwrap_or(usize::MAX));
        // SAFETY: as `Self::cells_record`'s: the span the plan laid out for the table's body holds
        // the cells and the links past them, on a link's alignment by the cells' size.
        unsafe {
            let links = cells.add(size.wrapping_mul(count));
            byte_cells::write_shape(record, links, cells, size as u32, count as u32);
            LentByteCells::at_record(record)
        }
    }

    /// A counted table of `count` buffers of `size` bytes at `at`, each behind the head that
    /// counts its holders, every one free ([`CountedByteCells`]).
    pub fn counted_cells_of<F: CellFlag>(
        &self,
        at: At,
        size: usize,
        count: usize,
    ) -> CountedByteCells<F> {
        Arena::counted_cells_bytes(size, count)
            .and_then(|bytes| {
                let place = self.at(at, bytes);
                // SAFETY: the span was laid out for the counted table alone, zero, aligned to
                // `ARENA_ALIGN`, and holds `count` cells of their stride; its memory is the
                // arena's, held as long as any copy of the table and any buffer of it.
                unsafe { CountedByteCells::within(place, count, size) }
            })
            .unwrap_or(CountedByteCells::none())
    }

    /// [`Self::counted_cells_of`] with the first cell at `first` and the others one after another from
    /// `rest`, what lies between the two laid out for another table ([`CountedByteCells::apart`]).
    #[cfg(any(unix, windows))]
    pub fn counted_cells_apart<F: CellFlag>(
        &self,
        first: At,
        rest: At,
        size: usize,
        count: usize,
    ) -> CountedByteCells<F> {
        Arena::counted_cells_bytes(size, count.min(1))
            .zip(Arena::counted_cells_bytes(size, count.saturating_sub(1)))
            .and_then(|(one, others)| {
                let (first, rest) = (self.at(first, one), self.at(rest, others));
                // SAFETY: the plan laid one cell of the table's out at the first place and the others
                // at the second, zero, aligned to `ARENA_ALIGN`, for the table alone; their memory is
                // the arena's, held as long as any copy of the table and any buffer of it.
                unsafe { CountedByteCells::apart(first, rest, count, size) }
            })
            .unwrap_or(CountedByteCells::none())
    }

    /// The `bytes` at `at`, whole to the caller and written by nothing.
    pub fn span(&self, at: At, bytes: usize) -> NonNull<u8> {
        self.at(at, bytes)
    }

    /// The `bytes` at `at`, every one zero.
    pub fn zeroed_span(&self, at: At, bytes: usize) -> NonNull<u8> {
        self.at(at, bytes)
    }

    /// An arena of the `bytes` at `at`, which its own lends take from as an arena's: a row of the
    /// plan whose lender lends several spans of it, written by nothing yet.
    pub fn arena_at(&self, at: At, bytes: usize) -> Arena {
        Arena {
            base: self.at(at, bytes),
            bytes,
            lent: 0,
            zeroed: true,
        }
    }
}

impl Arena {
    /// An arena of the `bytes` bytes at `base`, none of them lent.
    ///
    /// # Safety
    /// `base` is aligned to [`ARENA_ALIGN`], and the `bytes` bytes from it are valid for reads
    /// and writes and used by nothing else for as long as the arena or any table it lends lives.
    pub const unsafe fn over(base: NonNull<u8>, bytes: usize) -> Self {
        Self {
            base,
            bytes,
            lent: 0,
            zeroed: false,
        }
    }

    /// An arena of the `bytes` bytes at `base`, none of them lent and every one of them zero: memory
    /// handed zeroed, as the allocator's zeroed block or a region in `.bss` is. A table it lends
    /// whose empty state is all-zero bytes is lent as the memory lies and written by nothing, so a
    /// page no table of it uses stays unwritten. The spans it lends only grow from its start, so
    /// what it has not lent stays as it was handed.
    ///
    /// # Safety
    /// As [`Self::over`], and every one of the `bytes` bytes is zero.
    pub const unsafe fn over_zeroed(base: NonNull<u8>, bytes: usize) -> Self {
        Self {
            base,
            bytes,
            lent: 0,
            zeroed: true,
        }
    }

    /// An arena of no bytes, which lends only tables of no rows: the storage of a table no memory
    /// was given for. Such a table was lent, so it refuses every value as a full table does, and
    /// is not the defect of a maker that lent it nothing (`LentSeq::refuse_unlent`).
    pub fn empty() -> Self {
        Self {
            // No byte of it is read or written: every span it lends is of no bytes, and starts
            // here, aligned for every row an arena lends.
            base: NonNull::from(&NO_BYTES).cast::<u8>(),
            bytes: 0,
            lent: 0,
            zeroed: false,
        }
    }

    /// The arena's size in bytes.
    pub const fn bytes(&self) -> usize {
        self.bytes
    }

    /// The high-water mark: the bytes lent so far.
    pub const fn high_water(&self) -> usize {
        self.lent
    }

    /// The bytes a span of `bytes` takes: rounded up to [`ARENA_ALIGN`], so the next span starts
    /// aligned. `None` past the address space.
    pub const fn span(bytes: usize) -> Option<usize> {
        match bytes.checked_add(ARENA_ROUND_UP) {
            Some(up) => Some(up & !ARENA_ROUND_UP),
            None => None,
        }
    }

    /// The bytes a table of `rows` rows of `T` takes in an arena. `None` past the address
    /// space.
    pub const fn table_bytes<T>(rows: usize) -> Option<usize> {
        Self::stride_bytes(rows, core::mem::size_of::<T>())
    }

    /// The bytes `rows` rows of `stride` bytes each take in an arena: [`Self::table_bytes`] of
    /// rows known by their bytes alone. `None` past the address space.
    pub const fn stride_bytes(rows: usize, stride: usize) -> Option<usize> {
        match rows.checked_mul(stride) {
            Some(bytes) => Self::span(bytes),
            None => None,
        }
    }

    /// Lend a table of `rows` rows, at most the build's ceiling `N`: the next span of the arena,
    /// none of its rows holding a value. Refused, taking nothing, past the ceiling or past what is
    /// left.
    pub fn lend<T, const N: usize>(
        &mut self,
        rows: usize,
    ) -> Result<BoundedVec<T, N, Lent>, LendRefused> {
        // A set of one table: lent through the lender's one body, and refused as it refuses it.
        let mut lend = TableLender::new(self);
        let table = lend.table::<T, N>(rows);
        lend.finish().map(|()| table)
    }

    /// Where the next span starts: a span of no bytes, aligned to [`ARENA_ALIGN`] as every span
    /// is, which no row lies in.
    fn next_span(&self) -> NonNull<u8> {
        // SAFETY: `lent` never passes `bytes`, so the address is inside the arena or one past its
        // end, a multiple of `ARENA_ALIGN` from a base aligned to it.
        unsafe { NonNull::new_unchecked(self.base.as_ptr().add(self.lent)) }
    }

    /// The span of `rows` rows taking `bytes` (`None` past the address space), at most
    /// `ceiling`, the rows counted in 32 bits, or `None` where it is refused: past the ceiling,
    /// past what is left or past a 32-bit count, taking nothing. The lend alone, a bump of the
    /// arena's mark after one test of the rows, written into the one body every table of rows is
    /// lent through (`TableLender::lend_stride`). An arena its plan reserved refuses none of the
    /// lends that plan counted, so the reason of a refusal is made apart, by [`Self::refusal`],
    /// and only when there is one.
    #[inline(always)]
    fn take_rows(
        &mut self,
        rows: usize,
        ceiling: usize,
        bytes: Option<usize>,
    ) -> Option<(NonNull<u8>, u32)> {
        // `lent` never passes `bytes`.
        let left = self.bytes.wrapping_sub(self.lent);
        let span = bytes.filter(|span| rows <= ceiling && *span <= left)?;
        // A table counts its rows in 32 bits (`LentSeq`): only rows of no bytes, or an arena
        // past 4 GiB, reach a count past them.
        let room = u32::try_from(rows).ok()?;
        // SAFETY: the span starts `lent` bytes into the arena, a multiple of `ARENA_ALIGN` from a
        // base aligned to it; it lies inside the arena, and nothing was lent it before, as `lent`
        // only grows.
        let at = unsafe { NonNull::new_unchecked(self.base.as_ptr().add(self.lent)) };
        self.lent = self.lent.wrapping_add(span);
        Some((at, room))
    }

    /// Why [`Self::take_rows`] lent no span of `rows` rows taking `bytes`, at most `ceiling`: past
    /// the ceiling, then past what is left or the address space, then past a 32-bit count, the
    /// first that holds. Out of line and cold, as no lend its plan counted meets it.
    #[cold]
    #[inline(never)]
    fn refusal(&self, rows: usize, ceiling: usize, bytes: Option<usize>) -> LendRefused {
        if rows > ceiling {
            return LendRefused::OverCeiling { rows, ceiling };
        }
        let left = self.bytes.wrapping_sub(self.lent);
        match bytes {
            Some(span) if span <= left => LendRefused::OverCeiling {
                rows,
                ceiling: u32::MAX as usize,
            },
            asked => LendRefused::Exhausted { asked, left },
        }
    }

    /// Lend a key arena of `bytes` bytes of blocks: the next span of the arena, its state first,
    /// which the rows of the session's tables keep their keys in
    /// ([`KeySpace`](crate::key_arena::KeySpace)), each at most `longest` bytes, the session's
    /// `MAX_KEYEXPR_BYTES`. Refused, taking nothing, past what is left or past the most a key arena
    /// addresses.
    ///
    /// The key arena's memory is this arena's: whoever owns the arena gives it back only once every
    /// key made from it is gone, as it does for a lent table.
    pub fn lend_keys(
        &mut self,
        bytes: usize,
        longest: crate::limits::MaxKeyexprBytesHeld,
    ) -> Result<crate::key_arena::KeySpace, LendRefused> {
        // `lent` never passes `bytes`.
        let left = self.bytes.wrapping_sub(self.lent);
        let span = match crate::key_arena::KeySpace::span_bytes(bytes) {
            Some(span) if span <= left => span,
            asked => return Err(LendRefused::Exhausted { asked, left }),
        };
        // SAFETY: the span starts `lent` bytes into the arena, a multiple of `ARENA_ALIGN` from a
        // base aligned to it; it lies inside the arena, and nothing was lent it before, as `lent`
        // only grows; its state first, then its blocks a multiple of `ARENA_ALIGN` past it;
        // `span_bytes` answered, so `bytes` is within what a key arena addresses.
        let keys = unsafe {
            let state = self.base.as_ptr().add(self.lent);
            crate::key_arena::KeySpace::over(
                NonNull::new_unchecked(state),
                NonNull::new_unchecked(state.add(crate::key_arena::KeySpace::STATE_BYTES)),
                bytes,
                longest,
            )
        };
        self.lent = self.lent.wrapping_add(span);
        Ok(keys)
    }

    /// Lend a pool of `rows` rows of the kind `K`: the next span of the arena, its state first,
    /// whose rows the tables of a session's faces share ([`RowPool`](crate::row_pool::RowPool)).
    /// Refused, taking nothing, past what is left or past the most rows a pool names.
    ///
    /// The pool's memory is this arena's: whoever owns the arena gives it back only once every
    /// table holding a row of the pool is gone, as it does for a lent table.
    pub fn lend_pool<K: crate::row_pool::RowKind>(
        &mut self,
        rows: usize,
    ) -> Result<crate::row_pool::RowPool<K>, LendRefused> {
        let bytes = crate::row_pool::RowSpace::<K>::pool_bytes(rows);
        let mut pool = self.split_off(bytes)?;
        let head = pool.lend_span(Some(crate::slot_map::CHAIN_HEAD_BYTES))?;
        // SAFETY: `head` is the next span of the pool's own, as long as a chain table's head,
        // aligned to `ARENA_ALIGN` and lent to nothing else; it lies in this arena's memory, as the
        // pool's rows do.
        unsafe { crate::row_pool::RowPool::lent_at(head, &mut pool, rows) }
    }

    /// The next span of the arena, of `bytes` bytes rounded up to [`ARENA_ALIGN`], for the caller
    /// to lay rows out in. Refused, taking nothing, past what is left or when `bytes` is `None`
    /// (past the address space).
    pub fn lend_span(&mut self, bytes: Option<usize>) -> Result<NonNull<u8>, LendRefused> {
        // `lent` never passes `bytes`.
        let left = self.bytes.wrapping_sub(self.lent);
        let span = match bytes.and_then(Self::span) {
            Some(span) if span <= left => span,
            asked => return Err(LendRefused::Exhausted { asked, left }),
        };
        // SAFETY: the span starts `lent` bytes into the arena, a multiple of `ARENA_ALIGN` from a
        // base aligned to it; it lies inside the arena, and nothing was lent it before, as `lent`
        // only grows.
        let at = unsafe { NonNull::new_unchecked(self.base.as_ptr().add(self.lent)) };
        self.lent = self.lent.wrapping_add(span);
        Ok(at)
    }

    /// [`Self::lend_span`], every byte of the span zero: as the memory lies where this arena is
    /// zeroed ([`Self::over_zeroed`]), so a page of it no row is written to stays unwritten, and
    /// written zero otherwise. What a table whose empty rows are all zero bytes is laid out in.
    /// Refused as `lend_span` refuses, taking nothing.
    pub fn lend_zeroed_span(&mut self, bytes: Option<usize>) -> Result<NonNull<u8>, LendRefused> {
        let span = bytes.and_then(Self::span).unwrap_or(0);
        let at = self.lend_span(bytes)?;
        if !self.zeroed {
            // SAFETY: `lend_span` lent the `span` bytes from `at` to this call alone.
            unsafe { at.as_ptr().write_bytes(0, span) };
        }
        Ok(at)
    }

    /// The next span of the arena, of `bytes` bytes rounded up to [`ARENA_ALIGN`], as an arena of
    /// its own, none of it lent: what a table set lent after the open is lent from, its bytes
    /// counted and taken now and written by nothing until then. Over zeroed memory where this
    /// arena is, since what an arena has not lent is as it was handed. Refused, taking nothing,
    /// past what is left or when `bytes` is `None` (past the address space).
    pub fn split_off(&mut self, bytes: Option<usize>) -> Result<Self, LendRefused> {
        let base = self.lend_span(bytes)?;
        // `lend_span` lent the span `bytes` rounds up to, so it is within the address space.
        let span = bytes.and_then(Self::span).unwrap_or_default();
        Ok(Self {
            base,
            bytes: span,
            lent: 0,
            zeroed: self.zeroed,
        })
    }

    /// The bytes a table of `count` buffers of `size` bytes takes in an arena
    /// ([`Self::lend_byte_cells`]): one span of its record, its cells' links and its cells
    /// ([`LentByteCells::head_bytes`]), and none for a table of no cell. `None` past the address
    /// space, or for a size or a count a record does not hold.
    pub const fn byte_cells_bytes(size: usize, count: usize) -> Option<usize> {
        if count == 0 {
            return Some(0);
        }
        if size > u32::MAX as usize || count > byte_cells::MOST_CELLS {
            return None;
        }
        match size.checked_mul(count) {
            Some(cells) => match cells.checked_add(LentByteCells::head_bytes(count)) {
                Some(all) => Self::span(all),
                None => None,
            },
            None => None,
        }
    }

    /// The bytes of the links and the cells of a table of `count` buffers of `size` bytes where a
    /// plan lays its record apart from them ([`CellsAt`]): its cells' links
    /// ([`LentByteCells::links_bytes`]) and its cells after them, `0` for a table of no cell.
    /// `None` past the address space, or for a size or a count a record does not hold.
    pub const fn cells_body_bytes(size: usize, count: usize) -> Option<usize> {
        if count == 0 {
            return Some(0);
        }
        if size > u32::MAX as usize || count > byte_cells::MOST_CELLS {
            return None;
        }
        match size.checked_mul(count) {
            Some(cells) => cells.checked_add(LentByteCells::links_bytes(count)),
            None => None,
        }
    }

    /// Lend a table of `count` buffers of `size` bytes, every one free and its bytes zero: the
    /// next span holds the table's record and its cells after it. A buffer a link claims from it
    /// is a [`ByteBuf`](crate::byte_cells::ByteBuf), as one of a table the image declares is. An
    /// arena over zeroed memory ([`Self::over_zeroed`]) lends the cells as they lie, since zeroed
    /// cells are every one free; any other writes them zero. Refused, taking nothing, past what is
    /// left.
    ///
    /// The table's memory is this arena's: whoever owns the arena gives it back only once every
    /// copy of the table and every buffer claimed from it is gone, as it does for a lent table.
    pub fn lend_byte_cells(
        &mut self,
        size: usize,
        count: usize,
    ) -> Result<LentByteCells, LendRefused> {
        self.lend_byte_cells_of::<Cell<bool>>(size, count)
    }

    /// The bytes a counted table of `count` buffers of `size` bytes takes of an arena
    /// ([`Self::lend_counted_cells_of`]): a span of cells each a head and a buffer, and nothing
    /// beside them; `None` past the address space.
    pub const fn counted_cells_bytes(size: usize, count: usize) -> Option<usize> {
        match CountedByteCells::<Cell<bool>>::stride_for(size) {
            Some(stride) => match stride.checked_mul(count) {
                Some(bytes) => Self::span(bytes),
                None => None,
            },
            None => None,
        }
    }

    /// Lend a counted table of `count` buffers of `size` bytes, each behind the head that counts
    /// its holders and every one free ([`CountedByteCells`]): the receive pool, whose buffers a
    /// payload may keep a share of. Refused, taking nothing, past what is left.
    pub fn lend_counted_cells_of<F: CellFlag>(
        &mut self,
        size: usize,
        count: usize,
    ) -> Result<CountedByteCells<F>, LendRefused> {
        let mut lend = TableLender::new(self);
        let cells = lend.counted_cells_of::<F>(size, count);
        lend.finish().map(|()| cells)
    }

    /// [`Self::lend_byte_cells`] with the hold of the form `F` ([`CellFlag`]): an atomic one for
    /// a table whose buffers are given back on any thread. Every form's record and links are the
    /// same bytes, so the table takes the same span.
    pub fn lend_byte_cells_of<F: CellFlag>(
        &mut self,
        size: usize,
        count: usize,
    ) -> Result<LentByteCells<F>, LendRefused> {
        // A set of one table: lent through the lender's one body, and refused as it refuses it.
        let mut lend = TableLender::new(self);
        let cells = lend.byte_cells_of::<F>(size, count);
        lend.finish().map(|()| cells)
    }
}

/// Capacity-generic owned UTF-8 string -- the string-shaped sibling of
/// [`BoundedVec`], for the owned-output value modules (canonicalized
/// keyexprs, locator addresses, diagnostic chunks). Same policy contract as
/// [`BoundedVec`]:
///
/// - **`Heap`** -- backed by `alloc::string::String`;
///   [`push_str`](BoundedString::push_str) never fails, `N` is advisory.
/// - **[`Static`]** -- backed by `heapless::String<N>`;
///   [`push_str`](BoundedString::push_str) returns [`CapacityFull`]
///   when the append would exceed the declared `N` *bytes*, leaving
///   the buffer unchanged (heapless append is atomic -- no partial
///   write). The caller decides; never a silent truncation.
///
/// Implements [`core::fmt::Write`] on both policies, so the value
/// modules can build output with `write!` / `core::fmt` machinery and
/// get the same capacity-failure surface (`fmt::Error` on overflow).
pub struct BoundedString<const N: usize, P: Storage = Profile> {
    inner: P::Text<N>,
}

// SAFETY: a `BoundedString` is its policy's text alone, whose zero bytes are the empty text.
unsafe impl<const N: usize, P: Storage> ZeroEmpty for BoundedString<N, P> where P::Text<N>: ZeroEmpty
{}

impl<const N: usize> BoundedString<N, Static> {
    /// An empty string of the static policy. `const`; see [`BoundedVec::new_static`].
    pub const fn new_static() -> Self {
        Self {
            inner: PlacedText::new(),
        }
    }
}

#[cfg(feature = "alloc")]
impl<const N: usize> BoundedString<N, Heap> {
    /// An empty string of the heap policy. `const`, as [`Self::new_static`] is.
    pub const fn new_heap() -> Self {
        Self {
            inner: String::new(),
        }
    }
}

/// The static policy's `new` where the build's profile is the heap's, so a text named for the
/// static policy whatever the profile (a buffer of a session's fixed storage) is made as one of the
/// profile is.
#[cfg(all(feature = "alloc", not(feature = "bounded-heapless")))]
impl<const N: usize> BoundedString<N, Static> {
    /// An empty string of the static policy: [`Self::new_static`].
    pub const fn new() -> Self {
        Self::new_static()
    }
}

impl<const N: usize> BoundedString<N, Profile> {
    /// An empty string of this build's profile. `const` on both policies.
    #[cfg(all(feature = "alloc", not(feature = "bounded-heapless")))]
    pub const fn new() -> Self {
        Self::new_heap()
    }

    /// An empty string of this build's profile. See the heap form.
    #[cfg(any(not(feature = "alloc"), feature = "bounded-heapless"))]
    pub const fn new() -> Self {
        Self::new_static()
    }
}

impl<const N: usize, P: Storage> BoundedString<N, P> {
    /// The declared logical byte capacity `N`. Advisory on `Heap`; the hard
    /// byte limit `push_str` / `push` enforce on [`Static`].
    pub const CAPACITY: usize = N;

    /// [`Self::CAPACITY`], of a string at hand.
    pub const fn capacity(&self) -> usize {
        Self::CAPACITY
    }

    /// Append a string slice. `Ok(())` always on `Heap`;
    /// `Err(CapacityFull(()))` on [`Static`] when the append would exceed `N`
    /// bytes (buffer left unchanged).
    pub fn push_str(&mut self, s: &str) -> Result<(), CapacityFull<()>> {
        self.inner.push_str(s)
    }

    /// Append one `char`. Capacity semantics mirror [`push_str`].
    ///
    /// [`push_str`]: BoundedString::push_str
    pub fn push(&mut self, c: char) -> Result<(), CapacityFull<char>> {
        self.inner.push(c)
    }

    /// Borrow the contents as a `&str`.
    pub fn as_str(&self) -> &str {
        self.inner.as_str()
    }

    /// Remove all bytes, keeping the allocated/declared capacity.
    pub fn clear(&mut self) {
        self.inner.clear();
    }
}

impl<const N: usize, P: Storage> Default for BoundedString<N, P> {
    #[inline(always)]
    fn default() -> Self {
        Self {
            inner: <P::Text<N> as TextBacking>::empty(),
        }
    }
}

impl<const N: usize, P: Storage> Clone for BoundedString<N, P> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<const N: usize, P: Storage> Deref for BoundedString<N, P> {
    type Target = str;

    fn deref(&self) -> &str {
        self.inner.as_str()
    }
}

impl<const N: usize, P: Storage> fmt::Display for BoundedString<N, P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.inner.as_str())
    }
}

impl<const N: usize, P: Storage> fmt::Debug for BoundedString<N, P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.inner.as_str(), f)
    }
}

// Compare against `str` / `&str` literals by content. Lets callers and
// tests write `bounded == "literal"` without reaching for `.as_str()`
// (the canon owned-output modules return `BoundedString` and are
// asserted against literal expectations). Policy-agnostic.
impl<const N: usize, P: Storage> PartialEq<str> for BoundedString<N, P> {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl<const N: usize, P: Storage> PartialEq<&str> for BoundedString<N, P> {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

// Content equality between two bounded strings (capacity-independent and
// policy-independent), so a `BoundedString` is usable inside `Result`/`Option`
// equality assertions and as a comparand in registry dedup.
impl<const N: usize, const M: usize, P: Storage, Q: Storage> PartialEq<BoundedString<M, Q>>
    for BoundedString<N, P>
{
    fn eq(&self, other: &BoundedString<M, Q>) -> bool {
        self.as_str() == other.as_str()
    }
}

impl<const N: usize, P: Storage> Eq for BoundedString<N, P> {}

// `fmt::Write` lets the owned-output modules build a BoundedString with
// `write!` / `core::fmt`; the static policy surfaces a full buffer as
// `fmt::Error`, the standard `core::fmt` capacity-failure channel.
impl<const N: usize, P: Storage> fmt::Write for BoundedString<N, P> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.push_str(s).map_err(|_| fmt::Error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An array's rows are its every element, in order, as a slice of its length, to read and to
    /// change, and an array of none is a slice of none. Turned red by a length other than the
    /// array's, or a slice that starts anywhere but at its first element.
    #[test]
    fn an_arrays_rows_are_its_every_element() {
        let mut array = [1u16, 2, 3];
        assert_eq!(rows_of(&array), &[1, 2, 3]);
        for row in rows_of_mut(&mut array) {
            *row *= 10;
        }
        assert_eq!(array, [10, 20, 30]);
        assert!(rows_of::<u64, 0>(&[]).is_empty());
        let wide = [[7u64; 4]; 5];
        assert_eq!(rows_of(&wide).len(), 5);
        assert!(core::ptr::eq(rows_of(&wide).as_ptr(), wide.as_ptr()));
    }

    /// Room for rows is taken once and holds every row asked for, and more rows than the address
    /// space holds are refused with no end to the program.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_zeroed_room_is_every_byte_of_its_place_at_zero() {
        let mut place = MaybeUninit::new([7u8; 9]);
        let room = zeroed_room(&mut place);
        assert_eq!(room, [0; 9]);
        room.fill(3);
        // SAFETY: the room is the place's bytes, each written.
        assert_eq!(unsafe { place.assume_init() }, [3; 9]);
        assert!(zeroed_room(&mut MaybeUninit::<[u8; 0]>::uninit()).is_empty());
    }

    #[test]
    fn room_for_rows_is_taken_whole_or_refused() {
        let mut rows = heap_rows::<u16>(3).expect("room for three");
        let taken = rows.capacity();
        rows.extend([1, 2, 3]);
        assert_eq!((rows.as_slice(), rows.capacity()), (&[1, 2, 3][..], taken));
        assert!(heap_rows::<u16>(usize::MAX).is_err());
        assert!(heap_rows::<u16>(usize::MAX / 2).is_err());
        #[repr(align(64))]
        struct Wide([u8; 64]);
        let mut wide = heap_rows::<Wide>(2).expect("room for two");
        assert_eq!((wide.as_ptr().align_offset(64), wide.capacity()), (0, 2));
        wide.push(Wide([9; 64]));
        assert!(wide.iter().all(|row| row.0 == [9; 64]));
    }

    /// A box made in its place holds what was made, drops it once, and one of no bytes takes no
    /// block.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_box_made_in_its_place_is_a_box() {
        let held = alloc::rc::Rc::new(7u32);
        let boxed = heap_box(|| held.clone()).expect("room for a word");
        assert_eq!((**boxed, alloc::rc::Rc::strong_count(&held)), (7, 2));
        drop(boxed);
        assert_eq!(alloc::rc::Rc::strong_count(&held), 1);
        heap_box(|| ()).expect("nothing to have room for");
    }

    /// The bodies every column shares reach a row from the first row they are handed alone, never
    /// from the length's place: a column whose length and rows lie in one block, both reached from
    /// the block's base as a region's are from its image's, has rows taken, one read where it lies
    /// while the next is taken, refused past its room, moved down by a removal and a retain, and
    /// dropped. Run by the interpreter under each borrow model (Layer Vmiri). Turned red by a body
    /// that reaches a row through the length's pointer, or counts past the room.
    #[test]
    fn a_columns_rows_beside_its_length_are_kept_by_the_shared_bodies() {
        use core::mem::{size_of, MaybeUninit};
        use core::ptr::addr_of_mut;

        #[repr(C)]
        struct Block {
            len: u32,
            rows: [MaybeUninit<u64>; 3],
        }

        let mut block = MaybeUninit::<Block>::zeroed();
        let base = block.as_mut_ptr();
        let stride = size_of::<u64>();
        // SAFETY: `base` reaches the whole zeroed block; the length and the rows are its fields,
        // apart, each reached from `base` alone, and every row is written before it is read.
        unsafe {
            let first = addr_of_mut!((*base).rows).cast::<u8>();
            let len = NonNull::new_unchecked(addr_of_mut!((*base).len));
            let at = take_row_at(first, len, 3, stride).expect("an empty column has room");
            at.cast::<u64>().as_ptr().write(10);
            let read_in_place = at.cast::<u64>().as_ref();
            for value in [11u64, 12] {
                let at = take_row_at(first, len, 3, stride).expect("below the room");
                at.cast::<u64>().as_ptr().write(value);
            }
            assert_eq!(*read_in_place, 10);
            assert!(take_row_at(first, len, 3, stride).is_none());
            assert_eq!(len.as_ptr().read(), 3);

            let mut out = MaybeUninit::<u64>::uninit();
            remove_row_at(first, len, 0, stride, NonNull::from(&mut out).cast::<u8>());
            assert_eq!(out.assume_init(), 10);
            assert_eq!(len.as_ptr().read(), 2);
            assert_eq!(first.cast::<u64>().read(), 11);

            let mut keep = |row: NonNull<u8>| row.cast::<u64>().read() != 11;
            retain_rows_at(first, len, stride, &mut keep, drop_row::<u64>);
            assert_eq!(len.as_ptr().read(), 1);
            assert_eq!(first.cast::<u64>().read(), 12);

            drop_rows_from(first, len, 0, stride, drop_row::<u64>);
            assert_eq!(len.as_ptr().read(), 0);
            assert!(take_row_at(first, len, 3, stride).is_some());
        }
    }

    /// A form only the growable policy makes holds nothing more there, and on every bounded policy
    /// a value of a type that has none, so the arms that read such a form are dropped from the
    /// bounded policies' reads. Turned red by a bounded policy whose `HeapForm` has a value.
    #[test]
    fn only_the_growable_policy_has_a_value_of_its_heap_forms() {
        use core::any::TypeId;
        use core::convert::Infallible;
        for bounded in [
            TypeId::of::<<Static as Storage>::HeapForm>(),
            TypeId::of::<<Lent as Storage>::HeapForm>(),
            TypeId::of::<<Region as Storage>::HeapForm>(),
            #[cfg(feature = "alloc")]
            TypeId::of::<<OnUse as Storage>::HeapForm>(),
        ] {
            assert_eq!(bounded, TypeId::of::<Infallible>());
        }
        #[cfg(feature = "alloc")]
        assert_eq!(
            TypeId::of::<<Heap as Storage>::HeapForm>(),
            TypeId::of::<()>()
        );
    }

    /// Each policy states when its tables take their memory and whether their rows lie apart from
    /// them: the lent and the region policies at the session's open, their rows apart; the static
    /// one when the image is built, its rows inline; the growable one as it grows, its sequences
    /// moving their rows. Turned red by a policy that answers another's moment, which an engine's
    /// assertion of its own moment reads, or that claims rows apart it keeps inline or moves, which
    /// `row_may_lie_in` of the session's tables reads.
    #[test]
    fn each_policy_states_when_its_tables_take_their_memory() {
        assert_eq!(<Static as Storage>::TAKEN, Taken::AtBuild);
        assert_eq!(<Lent as Storage>::TAKEN, Taken::AtOpen);
        assert_eq!(<Region as Storage>::TAKEN, Taken::AtOpen);
        assert_eq!(
            [
                <Static as Storage>::ROWS_STAY_APART,
                <Lent as Storage>::ROWS_STAY_APART,
                <Region as Storage>::ROWS_STAY_APART,
            ],
            [false, true, true]
        );
        #[cfg(feature = "alloc")]
        {
            assert_eq!(<Heap as Storage>::TAKEN, Taken::AsItGrows);
            assert_eq!(
                [
                    <Heap as Storage>::ROWS_STAY_APART,
                    <Heap as Storage>::LENT_AT_OPEN,
                ],
                [false, false]
            );
            assert_eq!(<OnUse as Storage>::TAKEN, Taken::AtFirstUse);
            assert_eq!(
                [
                    <OnUse as Storage>::ROWS_STAY_APART,
                    <OnUse as Storage>::LENT_AT_OPEN,
                    <OnUse as Storage>::ENFORCES_CAPACITY,
                ],
                [true, false, true]
            );
        }
    }

    /// A table of the on-use policy takes no memory until its first value, then holds its count and
    /// not the build's `N`, its rows never moving; one made by `Default` holds `N`. Turned red by a
    /// table that takes its rows when it is made, or that a count does not bound.
    #[cfg(feature = "alloc")]
    #[test]
    fn an_on_use_table_takes_its_rows_at_its_first_value_and_holds_its_count() {
        let mut table: BoundedVec<u32, 8, OnUse> = BoundedVec::counted(2);
        assert!(!table.holds_rows());
        assert_eq!(table.free_slots(), 2);
        assert!(table.is_empty());
        assert!(table.push(1).is_ok());
        assert!(table.holds_rows());
        let first: *const u32 = &table[0];
        assert!(table.push(2).is_ok());
        assert!(table.push(3).is_err(), "past the count, under N");
        assert!(core::ptr::eq(&table[0], first));
        assert_eq!(table.capacity(), 8, "the declared ceiling does not move");
        let whole: BoundedVec<u32, 8, OnUse> = BoundedVec::default();
        assert_eq!(whole.free_slots(), 8);
        assert!(!whole.holds_rows());
    }

    #[test]
    fn push_within_capacity_succeeds_on_both_backings() {
        let mut v: BoundedVec<u32, 4> = BoundedVec::new();
        assert_eq!(v.capacity(), 4);
        assert!(v.is_empty());
        for i in 0..4 {
            assert!(v.push(i).is_ok());
        }
        assert_eq!(v.len(), 4);
        assert_eq!(v.iter().sum::<u32>(), 6);
    }

    /// Two tables are equal when they hold the same rows in order, and a table reads as the list
    /// of its rows and of nothing past them. Turned red by an equality or a reading of the room
    /// rather than the rows.
    #[test]
    fn a_table_is_equal_to_and_reads_as_its_rows() {
        use core::fmt::Write;

        let mut one: BoundedVec<u32, 4, Static> = BoundedVec::new_static();
        let mut other: BoundedVec<u32, 4, Static> = BoundedVec::new_static();
        assert_eq!(one, other);
        assert!(one.push(1).is_ok());
        assert_ne!(one, other);
        assert!(other.push(1).is_ok());
        assert_eq!(one, other);
        assert!(one.push(2).is_ok());
        assert!(other.push(3).is_ok());
        assert_ne!(one, other);
        let mut text: heapless::String<16> = heapless::String::new();
        assert!(write!(text, "{one:?}").is_ok());
        assert_eq!(text.as_str(), "[1, 2]");
    }

    #[test]
    fn retain_drops_matching_entries() {
        let mut v: BoundedVec<u32, 4> = BoundedVec::new();
        for i in 0..4 {
            v.push(i).unwrap();
        }
        v.retain(|&x| x % 2 == 0);
        assert_eq!(v.as_ref(), &[0, 2]);
    }

    /// Every element `extract` takes, in the order they are taken.
    fn taken<const N: usize, P: Storage>(
        v: &mut BoundedVec<u32, N, P>,
        mut extract: impl FnMut(&mut u32) -> bool,
    ) -> sce_forge_runtime::heapless::Vec<u32, 8> {
        let mut at = 0;
        let mut out = sce_forge_runtime::heapless::Vec::new();
        while let Some(x) = v.take_next_where(&mut at, &mut extract) {
            out.push(x).unwrap();
        }
        out
    }

    #[test]
    fn take_next_where_extracts_matches_and_retains_rest_in_order() {
        let mut v: BoundedVec<u32, 4> = BoundedVec::new();
        for i in 0..4 {
            v.push(i).unwrap();
        }
        // Take evens; odds retained, both in the table's order.
        assert_eq!(taken(&mut v, |x| *x % 2 == 0), [0, 2]);
        assert_eq!(v.as_ref(), &[1, 3]);
    }

    #[test]
    fn take_next_where_predicate_may_mutate_before_deciding() {
        let mut v: BoundedVec<u32, 4> = BoundedVec::new();
        for i in 1..=3 {
            v.push(i).unwrap();
        }
        // Decrement each, take those that reach zero (mirrors the
        // reply registry's remaining_finals counter path).
        let out = taken(&mut v, |x| {
            *x -= 1;
            *x == 0
        });
        assert_eq!(out.len(), 1); // only the original `1` reaches 0
        assert_eq!(v.as_ref(), &[1, 2]); // 2->1, 3->2 retained, decremented
    }

    #[test]
    fn take_next_where_decides_each_element_once() {
        // The counter path above runs the predicate once per element across the whole
        // scan: an element declined is not asked again by the next call, and one taken
        // is gone, so no element is decremented twice.
        let mut v: BoundedVec<u32, 4> = BoundedVec::new();
        for i in [1, 2, 1, 3] {
            v.push(i).unwrap();
        }
        let mut asked = 0;
        let out = taken(&mut v, |x| {
            asked += 1;
            *x -= 1;
            *x == 0
        });
        assert_eq!(out, [0, 0]);
        assert_eq!(asked, 4);
        assert_eq!(v.as_ref(), &[1, 2]);
    }

    #[test]
    fn take_next_where_empty_and_all_match() {
        let mut empty: BoundedVec<u32, 4> = BoundedVec::new();
        assert!(taken(&mut empty, |_| true).is_empty());
        assert!(empty.is_empty());

        let mut all: BoundedVec<u32, 4> = BoundedVec::new();
        all.push(7).unwrap();
        all.push(8).unwrap();
        assert_eq!(taken(&mut all, |_| true), [7, 8]);
        assert!(all.is_empty());
    }

    #[test]
    fn take_next_where_takes_adjacent_matches_without_skipping() {
        let mut v: BoundedVec<u32, 6> = BoundedVec::new();
        for x in [2, 4, 6, 1, 8, 3] {
            v.push(x).unwrap();
        }
        assert_eq!(taken(&mut v, |x| *x % 2 == 0), [2, 4, 6, 8]);
        assert_eq!(v.as_ref(), &[1, 3]);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn take_next_where_leaves_a_heap_table_its_storage() {
        let mut v: BoundedVec<u32, 4, Heap> = BoundedVec::default();
        for i in 0..4 {
            v.push(i).unwrap();
        }
        let room = v.inner.capacity();
        assert!(room >= 4);
        assert_eq!(taken(&mut v, |_| true), [0, 1, 2, 3]);
        assert!(v.is_empty());
        assert_eq!(v.inner.capacity(), room);
    }

    #[test]
    fn string_push_within_capacity() {
        use core::fmt::Write;
        let mut s: BoundedString<16> = BoundedString::default();
        assert!(s.is_empty());
        assert!(s.push_str("home").is_ok());
        assert!(s.push('/').is_ok());
        write!(s, "temp").unwrap();
        assert_eq!(s.as_str(), "home/temp");
        assert_eq!(&*s, "home/temp");
    }

    // The profile is one of the two policies, and the one the features name.
    #[test]
    fn the_profile_is_the_policy_the_features_choose() {
        assert_eq!(ENFORCES_CAPACITY, <Profile as Storage>::ENFORCES_CAPACITY);
        assert_eq!(
            ENFORCES_CAPACITY,
            cfg!(any(not(feature = "alloc"), feature = "bounded-heapless"))
        );
    }

    // ---- The algorithm once, the policy as an instantiation ----------------
    //
    // Each function below is written generic over `P: Storage` and run on every
    // policy this build can name: `Static` and `Lent` always, `Heap` when `alloc` is
    // on. The instances use the same code and the same assertions; what differs is
    // the policy's own contract, read from `P::ENFORCES_CAPACITY`, never from a
    // feature gate. A registry migrated to the policy parameter takes the same
    // shape: its fill-to-N and refuse-at-N+1 test is one generic function.

    /// One block of an arena's memory in a test, aligned as an arena's spans start.
    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    struct Block {
        _bytes: [u8; ARENA_ALIGN],
    }

    /// An arena over `bytes` bytes of memory the test process leaks, so it outlives every table
    /// lent from it.
    fn arena_of(bytes: usize) -> Arena {
        let blocks = bytes.div_ceil(ARENA_ALIGN).max(1);
        let region: &'static mut [Block] =
            std::vec![Block { _bytes: [0; ARENA_ALIGN] }; blocks].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, as its blocks are, holds at least
        // `bytes` bytes, and is leaked, so nothing else uses it and it outlives every lent table.
        unsafe { Arena::over(NonNull::from(region).cast::<u8>(), bytes) }
    }

    /// [`arena_of`] said zero, as a laid arena's memory is ([`Laid::over`]): its region is.
    fn zeroed_arena_of(bytes: usize) -> Arena {
        let arena = arena_of(bytes);
        // SAFETY: as `arena_of`'s, its region made of zero blocks.
        unsafe { Arena::over_zeroed(arena.base, arena.bytes) }
    }

    /// A span split off an arena is taken from it whole, rounded up to the alignment, and lends its
    /// own spans from its start; it lies over zeroed memory exactly where its arena does; one past
    /// what is left is refused and takes nothing. Turned red by a split that takes none of its
    /// arena's bytes, or that forgets the memory it lies over is zero.
    #[test]
    fn a_span_split_off_an_arena_lends_from_its_start() {
        let mut arena = arena_of(4 * ARENA_ALIGN);
        let mut split = arena
            .split_off(Some(ARENA_ALIGN + 1))
            .expect("the arena holds the span");
        assert_eq!(arena.high_water(), 2 * ARENA_ALIGN, "rounded up");
        assert_eq!((split.bytes(), split.high_water()), (2 * ARENA_ALIGN, 0));
        assert!(
            !split.zeroed,
            "CONTROL: the arena's memory is not said to be zero"
        );
        split
            .lend::<u64, 4>(4)
            .expect("the split holds four rows of eight bytes");
        assert_eq!(split.high_water(), 2 * ARENA_ALIGN);
        assert_eq!(
            arena.high_water(),
            2 * ARENA_ALIGN,
            "the split lends its own bytes"
        );
        assert_eq!(
            arena.split_off(Some(3 * ARENA_ALIGN)).err(),
            Some(LendRefused::Exhausted {
                asked: Some(3 * ARENA_ALIGN),
                left: 2 * ARENA_ALIGN,
            })
        );
        assert_eq!(
            arena.high_water(),
            2 * ARENA_ALIGN,
            "a refused split takes nothing"
        );
        let region: &'static mut [Block] = std::vec![Block { _bytes: [0; ARENA_ALIGN] }; 2].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds `2 * ARENA_ALIGN` bytes, every one
        // zero, and is leaked, so nothing else uses it and it outlives every lent table.
        let mut zeroed =
            unsafe { Arena::over_zeroed(NonNull::from(region).cast::<u8>(), 2 * ARENA_ALIGN) };
        let split = zeroed
            .split_off(Some(ARENA_ALIGN))
            .expect("the arena holds the span");
        assert!(split.zeroed, "a split of zeroed memory lies over zero");
    }

    /// A laid arena makes each table at the offset its plan gave it in its section, as a plan
    /// lays a row of several tables one after another (`At::past_rows`, `CellsAt::past`,
    /// `At::past`): a table of rows and a span in the head, a table of buffers its record in the
    /// head and its links and its cells in the body, made of its shape over the arena's zeros, every cell free
    /// and zero, and a counted table in the body every cell of which is free; made in another
    /// order than laid, each lies where its offset names, and the table of buffers writes the
    /// head alone. Turned red by a table made anywhere but its offset, a body not past the head,
    /// a table of buffers whose shape is not written, or one that writes its cells.
    #[test]
    fn a_laid_arena_makes_each_table_at_the_offset_its_plan_gave_it() {
        let rows = Arena::stride_bytes(3, 4).expect("within the address space");
        let counted = Arena::counted_cells_bytes(8, 2).expect("within the address space");
        let table_at = At::START;
        let cells_at = CellsAt {
            record: table_at.past_rows(3, 4),
            cells: At::BODY,
        };
        let past_cells = cells_at.past(8, 2);
        let span_at = past_cells.record;
        let counted_at = past_cells.cells;
        let head = span_at.offset() + ARENA_ALIGN;
        let body = counted_at.past(counted).offset();
        let arena = zeroed_arena_of(head + body);
        let base = arena.base.as_ptr() as usize;
        // SAFETY: the offsets above lay each table apart from the others inside its section.
        let laid = unsafe { Laid::over(&arena, head) };
        let span = laid.span(span_at, 1);
        let pool: CountedByteCells = laid.counted_cells_of(counted_at, 8, 2);
        let buffers = laid.byte_cells(cells_at, 8, 2);
        let table: BoundedVec<u32, 4, Lent> = laid.table(table_at, 3);
        assert_eq!(cells_at.record.offset(), rows);
        assert_eq!(
            Some(span_at.offset()),
            Arena::span(LentByteCells::RECORD_BYTES).map(|record| rows + record),
            "the record's span, rounded, in the head"
        );
        assert_eq!(
            Some(counted_at.offset()),
            Arena::cells_body_bytes(8, 2).and_then(Arena::span),
            "the links' and the cells' span, rounded, in the body"
        );
        assert_eq!(
            Arena::cells_body_bytes(8, 2),
            Some(LentByteCells::links_bytes(2) + 16),
            "the links ahead of the cells"
        );
        assert_eq!(table.free_slots(), 3);
        // SAFETY: the arena's bytes, read before any cell is claimed.
        let lying = unsafe { core::slice::from_raw_parts(arena.base.as_ptr(), head + body) };
        assert!(
            lying[head..].iter().all(|&byte| byte == 0),
            "the body is not written as its tables are made"
        );
        assert!(
            lying[rows..rows + LentByteCells::RECORD_BYTES]
                .iter()
                .any(|&byte| byte != 0),
            "CONTROL: the record's shape is written in the head"
        );
        assert_eq!((buffers.size(), buffers.capacity()), (8, 2));
        let claims: std::vec::Vec<_> = core::iter::from_fn(|| buffers.claim()).collect();
        assert_eq!(
            claims.len(),
            2,
            "every cell is free, and none past the count"
        );
        assert!(claims
            .iter()
            .all(|cell| cell.as_slice().iter().all(|&b| b == 0)));
        assert!(
            claims.iter().all(|cell| {
                let at = cell.as_slice().as_ptr() as usize;
                at >= base + head + LentByteCells::links_bytes(2)
                    && at < base + head + counted_at.offset()
            }),
            "the cells in the body past their links, ahead of the counted table"
        );
        let shares: std::vec::Vec<_> = core::iter::from_fn(|| pool.claim()).collect();
        assert_eq!(
            shares.len(),
            2,
            "every counted cell is free, and none past the count"
        );
        assert_eq!(span.as_ptr() as usize, base + span_at.offset());
        assert_eq!(arena.high_water(), 0, "a laid arena moves no cursor");
    }

    /// A plan's offset is on the arena's alignment and within 32 bits, or none; the next table of a
    /// row starts past the span the arena rounds, a table of no cell takes none, and a step past 32
    /// bits stays on the alignment at their end. Turned red by an offset off the alignment taken,
    /// a span not rounded, or a step that wraps.
    #[test]
    fn an_offset_is_aligned_and_within_32_bits_and_steps_past_whole_spans() {
        assert_eq!(At::laid(0), Some(At::START));
        assert_eq!(At::laid(ARENA_ALIGN).map(At::offset), Some(ARENA_ALIGN));
        assert_eq!(At::laid(ARENA_ALIGN + 1), None, "off the alignment");
        for (sum, body) in [(0, false), (0, true), (48, false), (!15, true)] {
            let at = At::after(sum, body);
            assert_eq!((at.offset(), at.is_body()), (sum as usize, body));
        }
        // An address of 32 bits names no offset past them.
        #[cfg(target_pointer_width = "64")]
        assert_eq!(At::laid(u32::MAX as usize + 1), None, "past 32 bits");
        assert_eq!(At::START.past(1).offset(), ARENA_ALIGN);
        assert_eq!(At::START.past(0).offset(), 0);
        assert_eq!(At::START.past_rows(3, 4).offset(), ARENA_ALIGN);
        assert_eq!(
            CellsAt::START.past(64, 0),
            CellsAt::START,
            "no cell, no span"
        );
        let next = CellsAt::START.past(64, 2);
        assert_eq!(
            (Some(next.record.offset()), next.cells.offset()),
            (
                Arena::span(LentByteCells::RECORD_BYTES),
                LentByteCells::links_bytes(2) + 128
            ),
            "the record's span in the head, the links' and the cells' in the body"
        );
        assert!(
            !next.record.is_body() && next.cells.is_body(),
            "a step keeps its section"
        );
        assert_eq!(At::START.in_body(), At::BODY);
        assert_eq!(At::BODY.offset(), 0, "the body's first byte");
        assert_ne!(At::START, At::BODY, "two sections");
        let end = At::START.past(usize::MAX);
        assert_eq!(end.offset() % ARENA_ALIGN, 0);
        assert_eq!(end.past(ARENA_ALIGN), end, "saturates, never wraps");
        let moved = At::BODY.past(4 * ARENA_ALIGN).ahead(ARENA_ALIGN);
        assert_eq!(
            (moved.offset(), moved.is_body()),
            (3 * ARENA_ALIGN, true),
            "ahead in the body"
        );
        assert_eq!(moved.ahead(usize::MAX & !ARENA_ROUND_UP), At::BODY);
        assert_eq!(
            At::START.ahead(ARENA_ALIGN),
            At::START,
            "never a section back"
        );
        let end = At::BODY.past(usize::MAX);
        assert!(end.is_body(), "a body's step saturates in the body");
        assert_eq!(end.past(ARENA_ALIGN), end);
    }

    /// A build with debug assertions holds each table a laid arena makes inside the arena: one its
    /// plan laid past it stops there. The CONTROL is the table that ends at the arena's last byte.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "a table its plan laid out past the arena")]
    fn a_table_laid_past_the_arena_stops_a_build_with_debug_assertions() {
        let arena = zeroed_arena_of(2 * ARENA_ALIGN);
        // SAFETY: the CONTROL's table lies inside the arena; the second is the one refused.
        let laid = unsafe { Laid::over(&arena, 2 * ARENA_ALIGN) };
        let _fits: BoundedVec<u8, 32, Lent> = laid.table(At::START, 2 * ARENA_ALIGN);
        let _past: BoundedVec<u8, 32, Lent> =
            laid.table(At::START.past(ARENA_ALIGN), 2 * ARENA_ALIGN);
    }

    /// A lender keeps its first refusal for every kind of table it lends: after it a table of
    /// rows and a table of buffers are each lent nothing, the arena lends no byte more, and
    /// `finish` hands the first refusal back. The CONTROL is the same two lent with nothing
    /// refused, which take their bytes.
    #[test]
    fn a_lender_lends_no_kind_of_table_after_its_first_refusal() {
        let mut whole = arena_of(1 << 12);
        let mut lend = TableLender::new(&mut whole);
        let rows: BoundedVec<u32, 4, Lent> = lend.table(4);
        let cells = lend.byte_cells(8, 2);
        assert!(lend.finish().is_ok(), "CONTROL: nothing is refused");
        assert_eq!(rows.free_slots(), 4);
        assert!(cells.claim().is_some());
        assert!(whole.high_water() > 0);

        let mut short = arena_of(1 << 12);
        let mut lend = TableLender::new(&mut short);
        let past: BoundedVec<u32, 4, Lent> = lend.table(5);
        let rows: BoundedVec<u32, 4, Lent> = lend.table(4);
        let cells = lend.byte_cells(8, 2);
        assert!(matches!(
            lend.finish(),
            Err(LendRefused::OverCeiling {
                rows: 5,
                ceiling: 4
            })
        ));
        assert_eq!(short.high_water(), 0);
        assert_eq!((past.free_slots(), rows.free_slots()), (0, 0));
        assert!(cells.claim().is_none());
    }

    /// The rows a lender lent with no table made take their bytes at the lend, and the table made
    /// over them later holds each of them; rows a refused lend lent, and rows of none
    /// (`Default`), make a table of no row. Turned red by an unmade lend that takes no bytes, or
    /// a table over it whose room is not the rows lent.
    #[test]
    fn a_table_made_over_rows_lent_before_holds_each_of_them() {
        let mut arena = arena_of(1 << 10);
        let mut lend = TableLender::new(&mut arena);
        let rows: UnmadeTable<u32, 4> = lend.unmade(3);
        assert!(lend.finish().is_ok());
        assert!(arena.high_water() > 0, "the rows are taken at the lend");
        let mut table = rows.table();
        assert_eq!(table.free_slots(), 3);
        assert!((0..3).all(|at| table.push(at).is_ok()));
        assert!(table.push(3).is_err(), "no row past the rows lent");

        let mut short = arena_of(1 << 10);
        let mut lend = TableLender::new(&mut short);
        let past: UnmadeTable<u32, 4> = lend.unmade(5);
        assert!(lend.finish().is_err());
        assert_eq!(past.table().free_slots(), 0);
        assert_eq!(UnmadeTable::<u32, 4>::default().table().free_slots(), 0);
    }

    /// A table of byte buffers lent over memory that held other bytes, for each form of hold: its
    /// cells are written zero, so each of them is claimed once and none past its count; a lender
    /// that refused a table before lends it no cell. Turned red by a lend that leaves the cells as
    /// it found them, or that answers a count other than the one asked.
    #[test]
    fn a_table_of_buffers_lent_over_used_memory_claims_each_cell_once() {
        fn claims_each_cell_once<F: CellFlag>() {
            let mut arena = arena_of(1 << 10);
            // SAFETY: the arena's own bytes, none of them lent yet.
            unsafe { core::ptr::write_bytes(arena.base.as_ptr(), 0xA5, arena.bytes()) };
            let mut lend = TableLender::new(&mut arena);
            let cells = lend.byte_cells_of::<F>(8, 3);
            assert!(lend.finish().is_ok());
            assert_eq!((cells.size(), cells.capacity()), (8, 3));
            let claims: std::vec::Vec<_> = core::iter::from_fn(|| cells.claim()).collect();
            assert_eq!(
                claims.len(),
                3,
                "every cell is free, and none past the count"
            );
            assert!(claims
                .iter()
                .all(|cell| cell.as_slice().iter().all(|&b| b == 0)));

            let mut short = arena_of(16);
            let mut lend = TableLender::new(&mut short);
            let _past: BoundedVec<u64, 4, Lent> = lend.table(4);
            let none = lend.byte_cells_of::<F>(8, 3);
            assert!(lend.finish().is_err());
            assert_eq!(none.capacity(), 0);
            assert!(none.claim().is_none());
        }
        claims_each_cell_once::<Cell<bool>>();
        claims_each_cell_once::<core::sync::atomic::AtomicBool>();
    }

    /// A table of each policy with room for its `N`, for the algorithm to run on: the growable
    /// and the static ones as `Default` makes them, a lent one lent `N` rows of an arena of its
    /// own, so the three are filled and refused alike.
    trait Fresh: SeqsGrow + Sized {
        fn table<T, const N: usize>() -> BoundedVec<T, N, Self>;
    }

    impl Fresh for Static {
        fn table<T, const N: usize>() -> BoundedVec<T, N, Self> {
            BoundedVec::default()
        }
    }

    #[cfg(feature = "alloc")]
    impl Fresh for Heap {
        fn table<T, const N: usize>() -> BoundedVec<T, N, Self> {
            BoundedVec::default()
        }
    }

    #[cfg(feature = "alloc")]
    impl Fresh for OnUse {
        fn table<T, const N: usize>() -> BoundedVec<T, N, Self> {
            BoundedVec::default()
        }
    }

    impl Fresh for Lent {
        fn table<T, const N: usize>() -> BoundedVec<T, N, Self> {
            let bytes = Arena::table_bytes::<T>(N).expect("a test table fits the address space");
            arena_of(bytes)
                .lend(N)
                .expect("the arena is laid out for the table")
        }
    }

    /// An arena of no bytes lends a table of no rows, which refuses a value as a full table does,
    /// and refuses a table of one row as exhausted, lending nothing.
    #[test]
    fn an_empty_arena_lends_only_tables_of_no_rows() {
        let mut arena = Arena::empty();
        let mut table: BoundedVec<u64, 4, Lent> = arena.lend(0).expect("no rows take no bytes");
        assert!(matches!(table.push(7), Err(CapacityFull(7))));
        assert!(table.is_empty());
        assert_eq!(table.free_slots(), 0);
        assert_eq!(
            arena.lend::<u64, 4>(1).err(),
            Some(LendRefused::Exhausted {
                asked: Arena::table_bytes::<u64>(1),
                left: 0,
            })
        );
        assert_eq!(arena.high_water(), 0);
    }

    /// A table of byte buffers takes one span of its record and its bytes, which is what
    /// `Arena::byte_cells_bytes` says it takes; its buffers are zero and apart; and a table past
    /// what is left, or past the address space, is refused and takes nothing.
    #[test]
    fn an_arena_lends_a_table_of_byte_buffers_and_refuses_one_past_what_is_left() {
        let asked = Arena::byte_cells_bytes(10, 3).expect("within the address space");
        assert_eq!(Some(asked), Arena::span(LentByteCells::head_bytes(3) + 30));
        assert_eq!(
            LentByteCells::head_bytes(3),
            32,
            "a record and three flags, rounded"
        );
        let mut arena = arena_of(asked + ARENA_ALIGN);
        let table = arena
            .lend_byte_cells(10, 3)
            .expect("the arena holds the table");
        assert_eq!(arena.high_water(), asked);
        assert_eq!((table.size(), table.capacity()), (10, 3));
        let mut first = table.claim().expect("a buffer");
        assert!(first.as_mut_slice().iter().all(|&b| b == 0), "lent zero");
        let second = table.claim().expect("a second buffer");
        let (a, b) = (first.raw().0 as usize, second.raw().0 as usize);
        assert!(a.abs_diff(b) >= 10, "two buffers never overlap");
        assert_eq!(
            arena.lend_byte_cells(10, 3).err(),
            Some(LendRefused::Exhausted {
                asked: Some(asked),
                left: ARENA_ALIGN,
            })
        );
        assert_eq!(
            arena.lend_byte_cells(1, usize::MAX).err(),
            Some(LendRefused::Exhausted {
                asked: None,
                left: ARENA_ALIGN,
            })
        );
        assert_eq!(arena.high_water(), asked, "a refused table takes nothing");
    }

    /// A table of byte buffers lent from an arena over zeroed memory has its cells lent as the
    /// memory lies, its record alone written: a region marked with a byte that is not zero, handed
    /// to the arena as if it were zeroed, keeps its mark past the record after the lend. The
    /// CONTROL is the same lend from an arena over memory not said to be zero, which writes the
    /// cells zero. Turned red by a zeroed arena's lend that writes its cells.
    #[test]
    fn a_zeroed_arena_lends_byte_buffers_without_writing_them() {
        const MARK: u8 = 0x5a;
        let asked = Arena::byte_cells_bytes(10, 3).expect("within the address space");
        let lent_over = |zeroed: bool| {
            let blocks = asked.div_ceil(ARENA_ALIGN);
            let region: &'static mut [Block] = std::vec![
                Block {
                    _bytes: [MARK; ARENA_ALIGN]
                };
                blocks
            ]
            .leak();
            let base = NonNull::from(region).cast::<u8>();
            // SAFETY: the region is aligned to `ARENA_ALIGN`, holds `asked` bytes and is leaked.
            // It is not zero: the zeroed arena is told it is to show what its lend writes, and no
            // table lent from it is used, only the region's raw bytes read.
            let mut arena = unsafe {
                if zeroed {
                    Arena::over_zeroed(base, asked)
                } else {
                    Arena::over(base, asked)
                }
            };
            let _table = arena
                .lend_byte_cells(10, 3)
                .expect("the arena holds the table");
            // SAFETY: the region's `asked` bytes, leaked, read after the lend.
            unsafe { core::slice::from_raw_parts(base.as_ptr(), asked) }.to_vec()
        };
        let record = LentByteCells::RECORD_BYTES;
        assert!(
            lent_over(true)[record..].iter().all(|byte| *byte == MARK),
            "the zeroed arena's lend wrote its cells"
        );
        let written = lent_over(false);
        assert!(
            written[record..record + 30].iter().all(|byte| *byte == 0),
            "CONTROL: cells zero"
        );
    }

    /// A zeroed span is lent as the memory lies where the arena is zeroed, written by nothing, and
    /// written zero where it is not. Turned red by a lend that writes a zeroed arena's span, or
    /// by one that leaves another arena's span as it lay.
    #[test]
    fn a_zeroed_span_is_written_only_where_the_arena_is_not_zeroed() {
        const MARK: u8 = 0x5a;
        let asked = 3 * ARENA_ALIGN;
        let lent_over = |zeroed: bool| {
            let region: &'static mut [Block] = std::vec![
                Block {
                    _bytes: [MARK; ARENA_ALIGN]
                };
                3
            ]
            .leak();
            let base = NonNull::from(region).cast::<u8>();
            // SAFETY: the region is aligned to `ARENA_ALIGN`, holds `asked` bytes and is leaked;
            // the zeroed arena is told it is to show what its lend writes.
            let mut arena = unsafe {
                if zeroed {
                    Arena::over_zeroed(base, asked)
                } else {
                    Arena::over(base, asked)
                }
            };
            let at = arena
                .lend_zeroed_span(Some(2 * ARENA_ALIGN))
                .expect("the arena holds the span");
            assert_eq!(at, base, "the first span starts the arena");
            // SAFETY: the region's `asked` bytes, leaked, read after the lend.
            unsafe { core::slice::from_raw_parts(base.as_ptr(), asked) }.to_vec()
        };
        assert!(
            lent_over(true).iter().all(|byte| *byte == MARK),
            "the zeroed arena's span was written"
        );
        let written = lent_over(false);
        assert!(written[..2 * ARENA_ALIGN].iter().all(|byte| *byte == 0));
        assert!(
            written[2 * ARENA_ALIGN..].iter().all(|byte| *byte == MARK),
            "CONTROL: past the span nothing is written"
        );
    }

    /// A table lent from an arena over memory that is zero holds free buffers whose bytes are zero,
    /// with nothing written by the lend: every buffer is claimed once and the one past them is
    /// refused. Turned red by a free list whose zeroed cells are not every cell free in order, or
    /// by a zeroed arena that lends a span it lent before.
    #[test]
    fn a_zeroed_arena_lends_free_buffers_of_zero_bytes() {
        let asked = Arena::byte_cells_bytes(10, 3).expect("within the address space");
        let blocks = asked.div_ceil(ARENA_ALIGN) * 2;
        let region: &'static mut [Block] =
            std::vec![Block { _bytes: [0; ARENA_ALIGN] }; blocks].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds `2 * asked` bytes at least, every
        // one zero, and is leaked, so nothing else uses it and it outlives every lent table.
        let mut arena =
            unsafe { Arena::over_zeroed(NonNull::from(region).cast::<u8>(), blocks * ARENA_ALIGN) };
        let first = arena
            .lend_byte_cells(10, 3)
            .expect("the arena holds the table");
        let atomic = arena
            .lend_byte_cells_of::<core::sync::atomic::AtomicBool>(10, 3)
            .expect("the arena holds a second table");
        assert_eq!(
            arena.high_water(),
            2 * asked,
            "two tables, each its own span"
        );
        let mut held = std::vec::Vec::new();
        while let Some(mut buffer) = first.claim() {
            assert!(buffer.as_mut_slice().iter().all(|&b| b == 0), "lent zero");
            held.push(buffer);
        }
        assert_eq!(held.len(), 3, "every buffer free, none past them");
        let mut atomics = std::vec::Vec::new();
        while let Some(buffer) = atomic.claim() {
            atomics.push(buffer);
        }
        assert_eq!(atomics.len(), 3, "every cell of the atomic hold free");
    }

    /// Fill to `N`, then one more: refused with the value handed back on a policy
    /// that enforces `N`, accepted on one that does not.
    fn fill_to_n_then_one_more<P: Fresh>() {
        let mut v: BoundedVec<u32, 3, P> = P::table();
        for i in 0..3 {
            assert!(v.push(i).is_ok(), "entry {i} is within the capacity");
        }
        assert_eq!(v.len(), 3);

        let beyond = v.push(99);
        if P::ENFORCES_CAPACITY {
            assert_eq!(beyond.unwrap_err().0, 99, "the refused value comes back");
            assert_eq!(v.len(), 3, "a refused push leaves the table as it was");
        } else {
            assert!(beyond.is_ok(), "an advisory capacity refuses nothing");
            assert_eq!(v.len(), 4);
        }
        assert_eq!(v.capacity(), 3, "the declared capacity does not move");
    }

    /// `free_slots` is what a whole-group stager reserves against, so it has to
    /// agree with `push` on each policy: exactly the pushes that succeed.
    fn free_slots_counts_the_pushes_that_still_succeed<P: Fresh>() {
        let mut v: BoundedVec<u32, 2, P> = P::table();
        v.push(1).unwrap();
        if P::ENFORCES_CAPACITY {
            assert_eq!(v.free_slots(), 1);
            v.push(2).unwrap();
            assert_eq!(v.free_slots(), 0);
            assert!(v.push(3).is_err());
        } else {
            assert_eq!(v.free_slots(), usize::MAX);
            v.push(2).unwrap();
            assert!(v.push(3).is_ok(), "the growable policy refuses nothing");
            assert_eq!(v.free_slots(), usize::MAX);
        }
    }

    /// Order, removal, and the take-out scan behave the same on every policy: only the
    /// refusal differs, and the scan never reaches it (it pushes nothing).
    fn removal_and_partition_keep_order<P: Fresh>() {
        let mut v: BoundedVec<u32, 6, P> = P::table();
        for i in 0..6 {
            v.push(i).unwrap();
        }
        assert_eq!(v.pop(), Some(5));
        v.retain(|&x| x != 1);
        assert_eq!(v.as_ref(), &[0, 2, 3, 4]);

        let mut at = 0;
        let mut evens: sce_forge_runtime::heapless::Vec<u32, 8> =
            sce_forge_runtime::heapless::Vec::new();
        while let Some(x) = v.take_next_where(&mut at, |x| *x % 2 == 0) {
            evens.push(x).unwrap();
        }
        assert_eq!(evens.as_slice(), &[0, 2, 4]);
        assert_eq!(v.as_ref(), &[3]);

        v.clear();
        assert!(v.is_empty());
        assert_eq!(v.pop(), None);
    }

    /// Removing by position hands the entry back and keeps the order of the rest, and the room it
    /// left is pushed into again, on every policy.
    fn remove_at_keeps_order_and_frees_the_row<P: Fresh>() {
        let mut v: BoundedVec<u32, 3, P> = P::table();
        for i in 0..3 {
            v.push(i).unwrap();
        }
        assert_eq!(v.remove(1), 1);
        assert_eq!(v.as_ref(), &[0, 2]);
        assert!(v.push(7).is_ok(), "the removed entry's row is free again");
        assert_eq!(v.as_ref(), &[0, 2, 7]);
        assert_eq!(v.remove(0), 0);
        assert_eq!(v.as_ref(), &[2, 7]);
    }

    /// The byte filler: grow, fill in place, give back what was not used. The
    /// refusal at `N` is the policy's, and a refusal leaves the bytes as they were.
    fn byte_filler_grows_fills_and_truncates<P: Fresh>() {
        let mut v: BoundedVec<u8, 8, P> = P::table();
        let window = v.grow_for_fill(5).unwrap();
        window.copy_from_slice(b"abcde");
        v.truncate(3);
        assert_eq!(v.as_ref(), b"abc");

        assert!(v.extend_from_slice(b"de").is_ok());
        assert_eq!(v.as_ref(), b"abcde");

        // 3 more bytes make 8: exactly the capacity, accepted by both policies.
        assert!(v.extend_from_slice(b"fgh").is_ok());
        assert_eq!(v.len(), 8);

        // One more byte is past N: refused whole by a policy that enforces it.
        let past = v.extend_from_slice(b"i");
        let grown = v.grow_for_fill(1).is_ok();
        if P::ENFORCES_CAPACITY {
            assert!(past.is_err() && !grown);
            assert_eq!(v.as_ref(), b"abcdefgh", "a refused fill changes nothing");
        } else {
            assert!(past.is_ok() && grown);
        }
    }

    /// Text: an append is atomic on a policy that enforces `N` (no partial write),
    /// and `Display`/equality read the same on every policy.
    fn text_append_is_atomic_where_the_capacity_is_hard<P: Storage>() {
        use core::fmt::Write;
        let mut s: BoundedString<4, P> = BoundedString::default();
        assert!(s.push_str("abcd").is_ok());

        let more = s.push_str("e");
        let ch = s.push('x');
        if P::ENFORCES_CAPACITY {
            assert!(more.is_err() && ch.is_err());
            assert_eq!(s.as_str(), "abcd", "a refused append changes nothing");
            assert!(write!(s, "z").is_err(), "fmt::Write reports the refusal");
        } else {
            assert!(more.is_ok() && ch.is_ok());
            assert_eq!(s.as_str(), "abcdex");
        }
        assert_eq!(s.capacity(), 4);
        assert_eq!(s.clone().as_str(), s.as_str());
    }

    /// A table of a policy builds from `Default` and is empty, on every policy.
    fn default_is_empty<P: Storage>() {
        let v: BoundedVec<u32, 2, P> = BoundedVec::default();
        let s: BoundedString<2, P> = BoundedString::default();
        assert!(v.is_empty() && s.is_empty());
    }

    /// The `const` constructors are usable in a `static` initialiser: a registry
    /// held in a session slot is a `static`. Each policy has its own, because a
    /// `const fn` cannot call a trait function.
    #[test]
    fn the_const_constructors_make_statics() {
        static FIXED: BoundedVec<u32, 2, Static> = BoundedVec::new_static();
        static FIXED_TEXT: BoundedString<2, Static> = BoundedString::new_static();
        const PROFILE: BoundedVec<u32, 2> = BoundedVec::new();
        assert!(FIXED.is_empty() && FIXED_TEXT.is_empty() && PROFILE.is_empty());
        #[cfg(feature = "alloc")]
        {
            static GROWN: BoundedVec<u32, 2, Heap> = BoundedVec::new_heap();
            static GROWN_TEXT: BoundedString<2, Heap> = BoundedString::new_heap();
            assert!(GROWN.is_empty() && GROWN_TEXT.is_empty());
        }
    }

    macro_rules! on_every_policy {
        ($($case:ident),* $(,)?) => {
            mod on_static {
                use super::*;
                $(#[test] fn $case() { super::$case::<Static>(); })*
            }
            mod on_lent {
                use super::*;
                $(#[test] fn $case() { super::$case::<Lent>(); })*
            }
            #[cfg(feature = "alloc")]
            mod on_heap {
                use super::*;
                $(#[test] fn $case() { super::$case::<Heap>(); })*
            }
            #[cfg(feature = "alloc")]
            mod on_first_use {
                use super::*;
                $(#[test] fn $case() { super::$case::<OnUse>(); })*
            }
        };
    }

    on_every_policy!(
        fill_to_n_then_one_more,
        free_slots_counts_the_pushes_that_still_succeed,
        removal_and_partition_keep_order,
        remove_at_keeps_order_and_frees_the_row,
        byte_filler_grows_fills_and_truncates,
        text_append_is_atomic_where_the_capacity_is_hard,
        default_is_empty,
    );

    /// A heapless text takes a whole `str` in one copy: an append that fits lands after what the
    /// text holds, one that fills the capacity to the byte is taken, and one past it, a character
    /// of several bytes included, is refused with the text left as it was. Turned red by a length
    /// set before the room is checked, or by a refused append that writes part of itself.
    #[test]
    fn a_heapless_text_takes_a_whole_str_or_nothing() {
        let mut text: heapless::String<6> = heapless::String::new();
        assert!(push_text(&mut text, "ab").is_ok());
        assert!(push_text(&mut text, "").is_ok());
        assert!(push_text(&mut text, "cd").is_ok());
        assert_eq!(text.as_str(), "abcd");
        assert!(
            push_text(&mut text, "\u{e9}").is_ok(),
            "two bytes into two of room"
        );
        assert_eq!(text.as_str().len(), 6);
        assert!(push_text(&mut text, "x").is_err());
        assert_eq!(text.as_str(), "abcd\u{e9}");

        let mut short: heapless::String<3> = heapless::String::new();
        assert!(push_text(&mut short, "a").is_ok());
        assert!(
            push_text(&mut short, "\u{20ac}").is_err(),
            "three bytes past two of room"
        );
        assert_eq!(short.as_str(), "a");
    }

    /// The inline keys keep bytes as they are, in a buffer of the row's capacity, and a key as its
    /// text's bytes read as that text; bytes past the capacity are refused whole as too long.
    /// Turned red by bytes read back as other bytes, a key that reads otherwise than its text, or
    /// bytes past the capacity kept cut short.
    #[test]
    fn inline_keys_keep_bytes_as_given_and_a_key_as_its_text() {
        let schema = [0xff_u8, 0x00, 0xc3];
        let held = KeyMaker::<heapless::String<3>>::bytes(&InlineKeys, &schema).expect("fits");
        assert_eq!(ByteBacking::as_bytes(&held), schema);
        let key: heapless::String<3> = InlineKeys.key("a/b").expect("fits");
        assert_eq!(key.as_str(), "a/b");
        assert_eq!(
            KeyMaker::<heapless::String<3>>::bytes(&InlineKeys, &[0xff; 4]).err(),
            Some(KeyUnkept::TooLong)
        );
        #[cfg(feature = "alloc")]
        assert_eq!(
            KeyMaker::<String>::bytes(&InlineKeys, &schema).map(|held| held.len()),
            Ok(3)
        );
    }

    /// The inline keys' room is as many zero bytes as were asked for, written and read where it
    /// lies; more than a row's buffer holds is refused whole. Turned red by room cut short, not
    /// zero, or of another length.
    #[cfg(feature = "filter-room")]
    #[test]
    fn inline_keys_give_room_of_zero_bytes() {
        let mut held = KeyMaker::<heapless::String<3>>::room(&InlineKeys, 3).expect("fits");
        assert_eq!(ByteBacking::as_bytes(&held), [0; 3]);
        // SAFETY: the bytes lie in `held`, which this frame alone holds.
        unsafe { held.room().as_mut() }.copy_from_slice(&[1, 2, 3]);
        assert_eq!(ByteBacking::as_bytes(&held), [1, 2, 3]);
        assert_eq!(
            KeyMaker::<heapless::String<3>>::room(&InlineKeys, 4).err(),
            Some(KeyUnkept::NoRoom)
        );
        #[cfg(feature = "alloc")]
        assert_eq!(
            KeyMaker::<String>::room(&InlineKeys, 4).map(|held| held.len()),
            Ok(4)
        );
    }

    /// The room check ends an append where it fits, at the capacity included, and answers none
    /// past it or past the end of the address space.
    #[test]
    fn an_append_ends_inside_the_capacity_or_nowhere() {
        assert_eq!(append_end::<4>(1, 3), Some(4));
        assert_eq!(append_end::<4>(0, 0), Some(0));
        assert_eq!(append_end::<4>(1, 4), None);
        assert_eq!(append_end::<4>(usize::MAX, 1), None);
    }

    /// A heapless byte buffer takes a whole slice in one copy: an append that fits lands after what
    /// the buffer holds, one that fills the capacity to the byte is taken, and one past it is
    /// refused with the buffer left as it was. Turned red by a length set before the room is
    /// checked, or by a refused append that writes part of itself.
    #[test]
    fn a_heapless_byte_buffer_takes_a_whole_slice_or_nothing() {
        let mut bytes: heapless::Vec<u8, 6> = heapless::Vec::new();
        assert!(push_bytes(&mut bytes, &[1, 2]).is_ok());
        assert!(push_bytes(&mut bytes, &[]).is_ok());
        assert!(push_bytes(&mut bytes, &[3, 4, 5, 6]).is_ok());
        assert_eq!(bytes.as_slice(), &[1, 2, 3, 4, 5, 6]);
        assert!(push_bytes(&mut bytes, &[7]).is_err());
        assert_eq!(bytes.as_slice(), &[1, 2, 3, 4, 5, 6]);

        let mut short: heapless::Vec<u8, 3> = heapless::Vec::new();
        assert!(push_bytes(&mut short, &[9]).is_ok());
        assert!(
            push_bytes(&mut short, &[8, 8, 8]).is_err(),
            "three past two of room"
        );
        assert_eq!(short.as_slice(), &[9]);
    }

    /// A table of the lent policy that no arena lent rows to is a defect of its maker, not a table
    /// at its limit: a debug build stops at the value put in it rather than refusing it as full.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "no arena lent rows to")]
    fn a_value_put_in_a_lent_table_no_arena_lent_stops_a_debug_build() {
        let mut table: BoundedVec<u32, 4, Lent> = BoundedVec::default();
        let _ = table.push(1);
    }

    /// A table lent no rows by its arena (a limit of 0) is a table at its limit: it refuses the
    /// value as full, and nothing stops.
    #[test]
    fn a_lent_table_of_no_rows_refuses_as_full() {
        let mut table: BoundedVec<u32, 4, Lent> = arena_of(ARENA_ALIGN)
            .lend(0)
            .expect("no rows fit any arena");
        assert_eq!(table.push(1).map_err(|full| full.0), Err(1));
    }

    /// A table placed over a region's rows takes the rows asked, at most the rows there and the
    /// build's ceiling, and keeps its values in them. Turned red by a table that takes more rows
    /// than lie there or than its ceiling, or that keeps its rows anywhere else.
    #[test]
    fn a_table_placed_over_rows_takes_them_at_most() {
        let mut places = [core::mem::MaybeUninit::<u32>::uninit(); 3];
        let at = NonNull::from(&mut places);
        // SAFETY: the rows are this frame's, hold no value and are reached by this table alone,
        // which is dropped before the next one is placed over them.
        let mut table = unsafe { BoundedVec::<u32, { usize::MAX }, Lent>::placed_over(at, 5) };
        assert_eq!(table.free_slots(), 3, "held to the rows there");
        assert!(table.push(7).is_ok());
        assert_eq!(table.as_ptr(), at.cast::<u32>().as_ptr().cast_const());
        drop(table);
        // SAFETY: as above; the table before is gone.
        let ceiling = unsafe { BoundedVec::<u32, 2, Lent>::placed_over(at, 3) };
        assert_eq!(ceiling.free_slots(), 2, "held to the build's ceiling");
        drop(ceiling);
        // SAFETY: as above.
        let fewer = unsafe { BoundedVec::<u32, 8, Lent>::placed_over(at, 1) };
        assert_eq!(fewer.free_slots(), 1, "CONTROL: the rows asked, under both");
    }

    /// A lent table is a pointer and two 32-bit counts, whatever its rows: a set of a session's
    /// tables holds many. A table of more rows than a 32-bit count names is refused at the lend,
    /// taking nothing, by that count; the CONTROL is the table of as many rows as it names.
    #[test]
    fn a_lent_table_is_a_pointer_and_two_32_bit_counts() {
        assert_eq!(
            core::mem::size_of::<BoundedVec<u64, 8, Lent>>(),
            core::mem::size_of::<usize>() + 8
        );
        #[cfg(target_pointer_width = "64")]
        {
            let mut arena = arena_of(0);
            let most = u32::MAX as usize;
            let past: Result<BoundedVec<(), { usize::MAX }, Lent>, _> = arena.lend(most + 1);
            assert_eq!(
                past.err(),
                Some(LendRefused::OverCeiling {
                    rows: most + 1,
                    ceiling: most
                })
            );
            assert_eq!(arena.high_water(), 0, "nothing was taken");
            let at_most: Result<BoundedVec<(), { usize::MAX }, Lent>, _> = arena.lend(most);
            assert_eq!(
                at_most.map(|table| table.free_slots()).ok(),
                Some(most),
                "CONTROL: as many rows as the count names"
            );
        }
    }

    /// A value pushed in place is built in the next row the table was lent and is held from then
    /// on, handed back to write; once the rows lent are held, the push is refused and `write` is
    /// not called. The CONTROL is the table's contents, the values in the order built.
    #[test]
    fn a_push_in_place_builds_in_the_next_lent_row_and_refuses_past_them() {
        let mut arena = arena_of(64);
        let mut v: BoundedVec<u32, 8, Lent> = arena.lend(2).expect("two rows fit");
        for value in [5_u32, 6] {
            // SAFETY: the closure writes a whole `u32` and does not unwind.
            let held = unsafe {
                v.push_in_place(|row| {
                    row.write(value);
                })
            };
            let held = held.expect("within the lent rows");
            assert_eq!(*held, value, "the value built is handed back");
            *held += 10;
        }
        let mut called = false;
        // SAFETY: as above; this closure is never called.
        let refused = unsafe {
            v.push_in_place(|row| {
                called = true;
                row.write(0);
            })
        };
        assert!(refused.is_none(), "past the lent rows");
        assert!(!called, "and nothing was written");
        assert_eq!(v.as_ref(), &[15, 16], "CONTROL: in the order built");
    }

    /// A push in place on the static policy builds in the next slot of its `N` and refuses past
    /// them with `write` not called, and on the heap's builds in the row it asked the heap for; each
    /// hands back the value it built. Turned red by a slot written past the length it then sets, a
    /// write called past the capacity, or a row handed back other than the one built.
    #[test]
    fn a_push_in_place_builds_in_place_on_the_static_and_the_heap_policies() {
        let mut fixed: BoundedVec<u32, 2, Static> = BoundedVec::new_static();
        for value in [1_u32, 2] {
            // SAFETY: the closure writes a whole `u32` and does not unwind.
            let held = unsafe {
                fixed.push_in_place(|row| {
                    row.write(value);
                })
            };
            assert_eq!(held.copied(), Some(value), "the value built is handed back");
        }
        let mut called = false;
        // SAFETY: as above; this closure is never called.
        let refused = unsafe {
            fixed.push_in_place(|row| {
                called = true;
                row.write(0);
            })
        };
        assert!(refused.is_none(), "past the capacity");
        assert!(!called, "and nothing was written");
        assert_eq!(fixed.as_ref(), &[1, 2], "CONTROL: in the order built");
        #[cfg(feature = "alloc")]
        {
            let mut grown: BoundedVec<u32, 2, Heap> = BoundedVec::new_heap();
            // SAFETY: as above.
            let held = unsafe {
                grown.push_in_place(|row| {
                    row.write(3);
                })
            };
            assert_eq!(held.copied(), Some(3));
            assert_eq!(grown.as_ref(), &[3], "CONTROL: the row is held");
        }
    }

    /// A lent table holds the rows its open lent it, under the ceiling `N` its type names: the
    /// push past those rows is refused with the value handed back, as the push past `N` is on the
    /// static policy, and the table of the same type lent its whole ceiling takes it.
    #[test]
    fn a_lent_table_refuses_at_its_open_length_below_its_ceiling() {
        let mut arena = arena_of(64);
        let mut v: BoundedVec<u32, 8, Lent> = arena.lend(3).expect("three rows fit");
        assert_eq!(v.capacity(), 8, "the ceiling is the build's");
        assert_eq!(v.free_slots(), 3, "the room is what the open lent");
        for i in 0..3 {
            v.push(i).expect("within the lent rows");
        }
        assert_eq!(
            v.push(99).unwrap_err().0,
            99,
            "the refused value comes back"
        );
        assert!(!v.push_with(|| 7), "a built-in-place push is refused alike");
        assert_eq!(
            v.as_ref(),
            &[0, 1, 2],
            "a refused push leaves the table as it was"
        );
        // Control: the same type lent its whole ceiling takes the fourth.
        let mut whole: BoundedVec<u32, 8, Lent> = arena.lend(8).expect("eight rows fit");
        for i in 0..4 {
            whole.push(i).expect("within the ceiling");
        }
    }

    /// A byte table lent fewer rows than its ceiling refuses a fill or an append past them whole.
    #[test]
    fn a_lent_byte_table_refuses_a_fill_past_its_rows_whole() {
        let mut v: BoundedVec<u8, 16, Lent> = arena_of(16).lend(4).expect("four rows fit");
        assert!(v.extend_from_slice(b"abc").is_ok());
        assert!(
            v.extend_from_slice(b"de").is_err(),
            "five bytes are past four rows"
        );
        assert!(v.grow_for_fill(2).is_err());
        assert_eq!(v.as_ref(), b"abc", "a refused fill changes nothing");
        assert!(v.grow_for_fill(1).is_ok());
        assert_eq!(v.len(), 4);
    }

    /// A lend past the ceiling, or past what the arena has left, is refused and takes nothing.
    #[test]
    fn a_lend_past_the_ceiling_or_the_arena_is_refused_and_takes_nothing() {
        let mut arena = arena_of(32);
        assert!(matches!(
            arena.lend::<u32, 4>(5),
            Err(LendRefused::OverCeiling {
                rows: 5,
                ceiling: 4
            })
        ));
        assert!(matches!(
            arena.lend::<u64, 8>(5),
            Err(LendRefused::Exhausted {
                asked: Some(48),
                left: 32
            })
        ));
        assert!(matches!(
            arena.lend::<u8, { usize::MAX }>(usize::MAX),
            Err(LendRefused::Exhausted {
                asked: None,
                left: 32
            })
        ));
        assert_eq!(arena.high_water(), 0, "a refused lend takes nothing");
        let _fits: BoundedVec<u64, 8, Lent> = arena.lend(4).expect("32 bytes fit");
        assert_eq!(arena.high_water(), 32);
        assert!(matches!(
            arena.lend::<u8, 1>(1),
            Err(LendRefused::Exhausted {
                asked: Some(16),
                left: 0
            })
        ));
    }

    /// A table counted past 32 bits is refused as over the 32-bit ceiling by the arena and by a
    /// lender alike, after its ceiling and its bytes were judged, and takes nothing: the arena's
    /// lend is a lender's, so both judge by one rule and make one refusal. Turned red by a lend
    /// that takes a count past 32 bits, or by a refusal judged in another order than the lend's
    /// (rows of no bytes past 32 bits are within their ceiling and within what is left).
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn the_arena_and_a_lender_refuse_a_count_past_32_bits_alike() {
        let past = u32::MAX as usize + 1;
        let over = LendRefused::OverCeiling {
            rows: past,
            ceiling: u32::MAX as usize,
        };
        let mut arena = arena_of(64);
        assert_eq!(arena.lend::<(), { usize::MAX }>(past).err(), Some(over));
        let mut lend = TableLender::new(&mut arena);
        let none: BoundedVec<(), { usize::MAX }, Lent> = lend.table(past);
        assert_eq!(lend.finish(), Err(over));
        assert_eq!(none.free_slots(), 0);
        assert_eq!(arena.high_water(), 0, "a refused lend takes nothing");
        let mut lend = TableLender::new(&mut arena);
        let rows: BoundedVec<(), { usize::MAX }, Lent> = lend.table(u32::MAX as usize);
        assert_eq!(lend.finish(), Ok(()), "CONTROL: a count of 32 bits is lent");
        assert_eq!(rows.free_slots(), u32::MAX as usize);
    }

    /// A table of buffers past what is left is refused by a lender as its arena refuses it, with
    /// the bytes it asked and those left, and takes nothing; once refused, a lender lends no table
    /// of buffers that would fit. Turned red by a refusal made with other figures than the
    /// arena's, or a table of buffers lent after the lender's first refusal.
    #[test]
    fn a_lender_refuses_a_table_of_buffers_as_its_arena_does() {
        let asked = Arena::byte_cells_bytes(10, 3).expect("within the address space");
        let refused = LendRefused::Exhausted {
            asked: Some(asked),
            left: ARENA_ALIGN,
        };
        let mut arena = arena_of(ARENA_ALIGN);
        assert_eq!(arena.lend_byte_cells(10, 3).err(), Some(refused));
        let mut lend = TableLender::new(&mut arena);
        let none = lend.byte_cells(10, 3);
        let after = lend.byte_cells(1, 1);
        assert_eq!(lend.finish(), Err(refused));
        assert_eq!((none.capacity(), after.capacity()), (0, 0));
        assert_eq!(arena.high_water(), 0, "a refused table takes nothing");
    }

    /// A span asked of a lender lies where the arena's next span does, whole spans of bytes after
    /// it taken with it; one past what is left is refused as a table is, and a span asked after a
    /// refusal is lent none. Turned red by a span that takes other bytes than it was asked, or by
    /// one lent after the lender's refusal.
    #[test]
    fn a_span_of_a_lender_is_the_arenas_next_and_is_refused_as_a_table_is() {
        let mut arena = arena_of(3 * ARENA_ALIGN);
        let base = arena.base;
        let mut lend = TableLender::new(&mut arena);
        let _row: BoundedVec<u8, 1, Lent> = lend.table(1);
        let at = lend.span(ARENA_ALIGN + 1).expect("two spans are left");
        assert_eq!(at.as_ptr() as usize, base.as_ptr() as usize + ARENA_ALIGN);
        let past = lend.span(1);
        let after = lend.span(0);
        assert_eq!((past, after), (None, None));
        assert_eq!(
            lend.finish(),
            Err(LendRefused::Exhausted {
                asked: Some(ARENA_ALIGN),
                left: 0
            })
        );
        assert_eq!(arena.high_water(), 3 * ARENA_ALIGN);
    }

    /// A table of short cells takes cells as short as asked, its flags beside its record; a table
    /// of no cell takes no byte and lends none; a cell or a count no record holds is refused
    /// naming no size. Turned red by a cell lent longer than asked, or a record taken for a table
    /// of no cell.
    #[test]
    fn a_table_of_short_cells_takes_cells_as_asked_and_one_of_none_takes_nothing() {
        assert_eq!(
            Arena::byte_cells_bytes(1, 2),
            Arena::span(LentByteCells::head_bytes(2) + 2)
        );
        assert_eq!(Arena::byte_cells_bytes(64, 0), Some(0));
        // A size past what a record holds is one past 32 bits, which only a wider usize names.
        if let Ok(size) = usize::try_from(u64::from(u32::MAX) + 1) {
            assert_eq!(Arena::byte_cells_bytes(size, 1), None);
        }
        assert_eq!(Arena::byte_cells_bytes(1, u32::MAX as usize), None);
        let mut arena = arena_of(1 << 8);
        let short = arena
            .lend_byte_cells(1, 2)
            .expect("the arena holds the table");
        assert_eq!((short.size(), short.capacity()), (1, 2));
        let lent = arena.high_water();
        let none = arena.lend_byte_cells(64, 0).expect("a table of no cell");
        assert_eq!(arena.high_water(), lent, "a table of no cell takes nothing");
        assert!(none.claim().is_none());
    }

    /// A lender counts a table's bytes off the stride of its rows: rows of three bytes take the
    /// span of their bytes rounded up, so the next table finds the arena full, and rows past the
    /// address space are refused naming no size. Turned red by a lend that counts a row by another
    /// figure than its own bytes.
    #[test]
    fn a_lender_counts_a_tables_bytes_off_the_stride_of_its_rows() {
        assert_eq!(Arena::stride_bytes(5, 3), Some(16));
        assert_eq!(Arena::stride_bytes(5, 3), Arena::table_bytes::<[u8; 3]>(5));
        assert_eq!(Arena::stride_bytes(usize::MAX, 2), None);
        let mut arena = arena_of(16);
        let mut lend = TableLender::new(&mut arena);
        let rows: BoundedVec<[u8; 3], 8, Lent> = lend.table(5);
        let past: BoundedVec<u8, 1, Lent> = lend.table(1);
        assert_eq!(
            lend.finish(),
            Err(LendRefused::Exhausted {
                asked: Some(16),
                left: 0
            })
        );
        assert_eq!((rows.free_slots(), past.free_slots()), (5, 0));
        assert_eq!(arena.high_water(), 16);

        let mut wide = arena_of(64);
        let mut lend = TableLender::new(&mut wide);
        let none: BoundedVec<u16, { usize::MAX }, Lent> = lend.table(usize::MAX);
        assert_eq!(
            lend.finish(),
            Err(LendRefused::Exhausted {
                asked: None,
                left: 64
            })
        );
        assert_eq!(none.free_slots(), 0);
        assert_eq!(wide.high_water(), 0);
    }

    /// Each span starts aligned, so an arena laid out for its tables is the sum of their spans,
    /// and lending them all brings the high-water mark to its size and no further.
    #[test]
    fn the_high_water_mark_is_the_sum_of_the_spans_lent() {
        assert_eq!(Arena::span(0), Some(0));
        assert_eq!(Arena::span(3), Some(16));
        assert_eq!(Arena::span(20), Some(32));
        assert_eq!(Arena::span(usize::MAX), None);
        assert_eq!(Arena::table_bytes::<u32>(5), Some(32));
        assert_eq!(Arena::table_bytes::<u64>(usize::MAX), None);
        let mut arena = arena_of(48);
        let _a: BoundedVec<u8, 3, Lent> = arena.lend(3).expect("16 bytes fit");
        assert_eq!(arena.high_water(), 16);
        let _b: BoundedVec<u32, 5, Lent> = arena.lend(5).expect("32 bytes fit");
        assert_eq!(arena.high_water(), 48);
        assert_eq!(arena.high_water(), arena.bytes());
    }

    /// Two tables lent from one arena never share a row.
    #[test]
    fn two_lent_tables_never_share_rows() {
        let mut arena = arena_of(32);
        let mut a: BoundedVec<u8, 16, Lent> = arena.lend(16).expect("first");
        let mut b: BoundedVec<u8, 16, Lent> = arena.lend(16).expect("second");
        a.extend_from_slice(&[1; 16]).expect("within a's rows");
        b.extend_from_slice(&[2; 16]).expect("within b's rows");
        assert!(a.iter().all(|&x| x == 1));
        assert!(b.iter().all(|&x| x == 2));
    }

    /// Counts its drops, to tell a value dropped once from one dropped twice or never.
    struct Counted<'a>(u32, &'a core::cell::Cell<usize>);

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.1.set(self.1.get() + 1);
        }
    }

    /// A lent table drops each value once: one popped, one removed, those left behind by a scan
    /// that stopped, and those the table still held when it was dropped.
    #[test]
    fn a_lent_table_drops_each_value_once() {
        let drops = core::cell::Cell::new(0);
        let mut arena = arena_of(Arena::table_bytes::<Counted<'_>>(6).expect("fits"));
        let mut v: BoundedVec<Counted<'_>, 6, Lent> = arena.lend(6).expect("six rows fit");
        for i in 0..6 {
            v.push(Counted(i, &drops)).expect("within the rows");
        }
        drop(v.pop());
        assert_eq!(drops.get(), 1);
        v.retain(|c| c.0 != 1);
        assert_eq!(drops.get(), 2);
        assert_eq!(v.iter().map(|c| c.0).sum::<u32>(), 2 + 3 + 4);
        let mut values = v.into_iter();
        drop(values.next());
        assert_eq!(drops.get(), 3);
        assert_eq!(values.len(), 3);
        drop(values);
        assert_eq!(
            drops.get(),
            6,
            "the values the scan left are dropped with it"
        );

        let mut held: BoundedVec<Counted<'_>, 2, Lent> = arena_of(64).lend(2).expect("fits");
        held.push(Counted(7, &drops)).expect("within the rows");
        drop(held);
        assert_eq!(drops.get(), 7, "a dropped table drops what it held");
    }

    /// A lent table of rows that need no drop writes nothing when it is dropped: not its rows and
    /// not its own length. Read through `ManuallyDrop`, whose fields are plain words the drop
    /// leaves in place. Turned red by a drop that shortens such a table to nothing first.
    #[test]
    fn a_lent_table_of_plain_rows_writes_nothing_when_dropped() {
        let mut arena = arena_of(64);
        let mut rows: BoundedVec<u32, 4, Lent> = arena.lend(4).expect("four rows fit");
        for value in [5, 6, 7] {
            rows.push(value).expect("within the rows");
        }
        let mut plain = core::mem::ManuallyDrop::new(rows);
        // SAFETY: the table is dropped once, here, and only its plain fields are read after.
        unsafe { core::mem::ManuallyDrop::drop(&mut plain) };
        assert_eq!(plain.len(), 3, "the drop left the length as it was");
        assert_eq!(
            &plain[..],
            &[5, 6, 7],
            "the drop left the rows as they were"
        );
    }

    /// A lent table's retain asks each value once, in order, drops each refused value once where it
    /// lies, keeps the rest in their order, and the rows it freed are pushed into again. Turned red
    /// by a retain that drops a kept value, drops a refused one twice or never, or leaves a gap.
    #[test]
    fn a_lent_tables_retain_drops_each_refused_value_once_and_keeps_the_order() {
        let drops = core::cell::Cell::new(0);
        let mut arena = arena_of(Arena::table_bytes::<Counted<'_>>(6).expect("fits"));
        let mut v: BoundedVec<Counted<'_>, 6, Lent> = arena.lend(6).expect("six rows fit");
        for i in 0..6 {
            v.push(Counted(i, &drops)).expect("within the rows");
        }
        let mut asked = std::vec::Vec::new();
        v.retain(|c| {
            asked.push(c.0);
            c.0 % 2 == 0
        });
        assert_eq!(
            asked,
            [0, 1, 2, 3, 4, 5],
            "each value is asked once, in order"
        );
        assert_eq!(drops.get(), 3);
        assert_eq!(
            v.iter().map(|c| c.0).collect::<std::vec::Vec<_>>(),
            [0, 2, 4]
        );
        v.retain(|_| false);
        assert_eq!(drops.get(), 6);
        assert!(v.is_empty());
        for i in 10..16 {
            v.push(Counted(i, &drops))
                .expect("the freed rows are pushed into again");
        }
        assert_eq!(v.len(), 6);
    }

    /// A lent table's removal moves the value at its index out whole, drops nothing, and moves the
    /// rows after it down in order, for rows wider than a byte. Turned red by a removal that copies
    /// a part of the row, drops it in the table, or moves the rest by a byte rather than a row.
    #[test]
    fn a_lent_tables_removal_moves_the_value_out_and_the_rest_down() {
        fn wide(bit: u32, seen: &core::cell::Cell<u32>) -> Wide<'_> {
            Wide {
                _pad: [u64::from(bit); 3],
                bit,
                seen,
            }
        }
        let seen = core::cell::Cell::new(0u32);
        let mut arena = arena_of(Arena::table_bytes::<Wide<'_>>(4).expect("fits"));
        let mut v: BoundedVec<Wide<'_>, 4, Lent> = arena.lend(4).expect("four rows fit");
        for bit in 0..4 {
            v.push(wide(bit, &seen)).expect("within the rows");
        }
        let taken = v.remove(1);
        assert_eq!(seen.get(), 0, "a removal drops nothing");
        assert_eq!(taken.bit, 1);
        assert_eq!(taken._pad, [1; 3]);
        assert_eq!(
            v.iter().map(|w| w.bit).collect::<std::vec::Vec<_>>(),
            [0, 2, 3]
        );
        assert!(v.iter().all(|w| w._pad == [u64::from(w.bit); 3]));
        drop(taken);
        assert_eq!(seen.get(), 1 << 1);
        drop(v);
        assert_eq!(seen.get(), 0b1111);
    }

    /// A removal past a lent table's values is refused as `Vec::remove` refuses it, naming the
    /// index and the length. Turned red by a removal that reads past the values.
    #[test]
    #[should_panic(expected = "removal index 2 is past a lent table of 2 values")]
    fn a_removal_past_a_lent_tables_values_panics() {
        let mut arena = arena_of(Arena::table_bytes::<u32>(4).expect("fits"));
        let mut v: BoundedVec<u32, 4, Lent> = arena.lend(4).expect("four rows fit");
        v.push(0).expect("within the rows");
        v.push(1).expect("within the rows");
        let _ = v.remove(2);
    }

    /// A full lent table hands a value back whole and drops nothing, and counts no row for it.
    /// Turned red by a push past the rows that writes, counts or drops the value.
    #[test]
    fn a_full_lent_table_hands_the_value_back_and_drops_nothing() {
        let drops = core::cell::Cell::new(0);
        let mut arena = arena_of(Arena::table_bytes::<Counted<'_>>(1).expect("fits"));
        let mut v: BoundedVec<Counted<'_>, 1, Lent> = arena.lend(1).expect("one row fits");
        v.push(Counted(1, &drops)).expect("within the rows");
        let Err(CapacityFull(back)) = v.push(Counted(2, &drops)) else {
            panic!("the table holds its one row");
        };
        assert_eq!(back.0, 2);
        assert_eq!(drops.get(), 0);
        assert_eq!(v.len(), 1);
        drop(back);
        assert_eq!(drops.get(), 1);
    }

    /// Clearing a lent table drops each value once and leaves its rows to be pushed into again, and
    /// the table dropped after drops only what it holds then. Turned red by a cut that drops a value
    /// twice or keeps counting one it dropped.
    #[test]
    fn a_cleared_lent_table_drops_each_value_once_and_is_pushed_into_again() {
        let drops = core::cell::Cell::new(0);
        let mut arena = arena_of(Arena::table_bytes::<Counted<'_>>(3).expect("fits"));
        let mut v: BoundedVec<Counted<'_>, 3, Lent> = arena.lend(3).expect("three rows fit");
        for i in 0..3 {
            v.push(Counted(i, &drops)).expect("within the rows");
        }
        v.clear();
        assert_eq!(drops.get(), 3);
        assert!(v.is_empty());
        v.clear();
        assert_eq!(drops.get(), 3, "a clear of no value drops nothing");
        v.push(Counted(7, &drops))
            .expect("a cleared table is pushed into again");
        drop(v);
        assert_eq!(drops.get(), 4);
    }

    /// A row at least a word wide, whose drop marks its own bit: dropped at the wrong place, it
    /// marks a bit of what lies there instead.
    struct Wide<'a> {
        _pad: [u64; 3],
        bit: u32,
        seen: &'a core::cell::Cell<u32>,
    }

    impl Drop for Wide<'_> {
        fn drop(&mut self) {
            self.seen.set(self.seen.get() | (1 << self.bit));
        }
    }

    /// A lent table of rows wider than a byte drops each row once at its own place, the rows cut
    /// off the end first and the rest with the table.
    #[test]
    fn a_lent_table_drops_each_wide_row_at_its_place() {
        let seen = core::cell::Cell::new(0);
        let mut arena = arena_of(Arena::table_bytes::<Wide<'_>>(4).expect("fits"));
        let mut v: BoundedVec<Wide<'_>, 4, Lent> = arena.lend(4).expect("four rows fit");
        for bit in 0..4 {
            v.push(Wide {
                _pad: [0; 3],
                bit,
                seen: &seen,
            })
            .expect("within the rows");
        }
        drop(v.pop());
        drop(v.pop());
        assert_eq!(seen.get(), 0b1100, "the rows taken off the end are dropped");
        drop(v);
        assert_eq!(seen.get(), 0b1111, "and the rest with the table");
    }

    /// Both policies in ONE build, side by side: what the feature selector could
    /// not do. The static table refuses the entry the heap table accepts.
    #[cfg(feature = "alloc")]
    #[test]
    fn both_policies_coexist_in_one_build() {
        let mut fixed: BoundedVec<u32, 1, Static> = BoundedVec::new_static();
        let mut grown: BoundedVec<u32, 1, Heap> = BoundedVec::new_heap();
        for i in 0..2 {
            let _ = fixed.push(i);
            let _ = grown.push(i);
        }
        assert_eq!(fixed.as_ref(), &[0]);
        assert_eq!(grown.as_ref(), &[0, 1]);

        // Content equality does not depend on the policy.
        let mut a: BoundedString<8, Static> = BoundedString::new_static();
        let mut b: BoundedString<8, Heap> = BoundedString::new_heap();
        a.push_str("k/v").unwrap();
        b.push_str("k/v").unwrap();
        assert!(a == b);
    }

    /// A value of all zero bytes of a type a region holds, as the allocator's zeroed block is.
    fn zeroed<T: ZeroEmpty>() -> T {
        // SAFETY: `ZeroEmpty`: all zero bytes are a valid value of `T`.
        unsafe { core::mem::zeroed() }
    }

    /// A lent table lent none starts its rows at a place not null and aligned for its row type,
    /// whatever that alignment, and reads as no rows, so a slice of no rows is made from it with no
    /// test of whether rows were lent. Turned red by a `BiasedBase::decode` that reads all zero
    /// bytes as null, or at a place not a multiple of a row's alignment.
    #[test]
    fn a_table_lent_none_starts_at_an_aligned_place() {
        // Only its alignment is read: it is a row type no value of is made.
        #[allow(dead_code)]
        #[repr(align(64))]
        struct Wide(u8);

        fn holds<T>() {
            let seq = zeroed::<LentSeq<T>>();
            let at = seq.rows().as_ptr() as usize;
            assert_ne!(at, 0, "the rows of a table lent none are not null");
            assert_eq!(
                at % core::mem::align_of::<T>(),
                0,
                "and are aligned for a row"
            );
            assert!(!seq.base.is_lent(), "all zero bytes are a table lent none");
            assert_eq!((seq.len(), seq.room()), (0, 0));
            assert!(SeqBacking::as_slice(&seq).is_empty());
            let empty = <LentSeq<T> as SeqBacking<T>>::empty();
            assert_eq!(
                empty.rows(),
                seq.rows(),
                "the empty table reads as all zero bytes do"
            );
        }
        holds::<u8>();
        holds::<u64>();
        holds::<u128>();
        holds::<Wide>();
    }

    /// A table lent rows reads back the very row it was lent: the bias is put back where it was
    /// taken off. Turned red by an encode and a decode that do not undo each other.
    #[test]
    fn a_lent_table_reads_back_the_row_it_was_lent() {
        let mut rows = [core::mem::MaybeUninit::<u64>::uninit(); 4];
        let base = NonNull::from(&mut rows).cast::<u64>();
        // SAFETY: the four rows are aligned for `u64`, hold no value, and outlive the table.
        let seq = unsafe { LentSeq::lent(base, 4) };
        assert_eq!(seq.rows(), base);
        assert!(seq.base.is_lent());
        assert!(!BiasedBase::NONE.is_lent());
        assert_eq!(BiasedBase::NONE.decode().as_ptr() as usize, ROW_BIAS);
        assert_eq!(BiasedBase::encode(base).decode(), base.cast::<u8>());
    }

    /// Every container a region holds reads as empty from all zero bytes: the sequences of each
    /// policy, the texts, a pointer of none. Turned red by a `ZeroEmpty` type whose zero is not its
    /// empty state (a `LentSeq` whose `None` were not its first word's zero, say).
    #[test]
    fn zero_bytes_are_every_container_empty() {
        assert!(zeroed::<heapless::Vec<u32, 4>>().is_empty());
        assert!(zeroed::<heapless::String<4>>().is_empty());
        assert!(zeroed::<BoundedVec<u32, 4, Static>>().is_empty());
        assert!(zeroed::<BoundedString<8, Static>>().is_empty());
        let region = zeroed::<BoundedVec<u32, 4, Region>>();
        assert!(region.is_empty());
        assert_eq!(region.free_slots(), 0, "a region's own sequence has no row");
        assert!(zeroed::<Option<NonNull<u8>>>().is_none());
        assert_eq!(zeroed::<[u16; 3]>(), [0; 3]);
        assert_eq!(zeroed::<Cell<u32>>().get(), 0);
    }

    /// A table of the region policy takes no byte and holds no row: it reads as empty, gives
    /// nothing back, and hands out no sequence to put a value in, where a policy whose sequences
    /// hold values does. Turned red by a region sequence with bytes of its own (a `LentSeq`, as it
    /// was) or a region that runs a body that grows its tables (`Storage::when_grows`).
    #[test]
    fn a_region_table_takes_no_byte_and_has_nothing_to_put_a_value_in() {
        assert_eq!(core::mem::size_of::<BoundedVec<u64, 8, Region>>(), 0);
        let mut table = BoundedVec::<u64, 8, Region>::default();
        assert!(table.is_empty());
        assert_eq!(table.free_slots(), 0);
        assert_eq!(table.pop(), None);
        table.retain(|_| true);
        table.clear();
        assert!(table.is_empty());
        assert!(Region::when_grows(PushOne(&mut table)).is_err());
        let mut fixed = BoundedVec::<u64, 8, Static>::default();
        assert!(
            matches!(Static::when_grows(PushOne(&mut fixed)), Ok(Ok(()))),
            "CONTROL: a policy whose sequences hold values runs the body"
        );
        assert_eq!(fixed.pop(), Some(1));
    }

    /// A table of a policy that holds values hands back the entry at a place it holds, the ones
    /// after it moving down, and nothing past its end; a table of the region policy, which holds
    /// none, hands back nothing. Turned red by a take that answers a value the table never held,
    /// or one that leaves the entries out of order.
    #[test]
    fn a_take_answers_the_entry_at_its_place_or_nothing() {
        let mut fixed = BoundedVec::<u64, 8, Static>::default();
        for value in [1, 2, 3] {
            assert!(fixed.push(value).is_ok());
        }
        assert_eq!(fixed.take(1), Some(2));
        assert_eq!(*fixed, [1, 3]);
        assert_eq!(fixed.take(2), None, "past the end");
        let mut region = BoundedVec::<u64, 8, Region>::default();
        assert_eq!(
            region.take(0),
            None,
            "a region table holds no entry to take"
        );
    }

    /// A body that puts one value in a table, run where the table's policy grows.
    struct PushOne<'a, P: Storage>(&'a mut BoundedVec<u64, 8, P>);

    impl<P: Storage> GrowsWith<P> for PushOne<'_, P> {
        type Out = Result<(), CapacityFull<u64>>;

        fn run(self) -> Self::Out
        where
            P: SeqsGrow,
        {
            self.0.push(1)
        }
    }

    /// A `ZeroOption` of all zero bytes holds nothing; one that holds a value lends it, gives it
    /// up once to `take`, answers the value it held to `replace` and `set`, and drops what it holds
    /// exactly once. Turned red by a `held` flag whose zero meant a value, or by a value dropped
    /// twice or not at all.
    #[test]
    fn a_zero_option_of_zero_bytes_holds_nothing_and_drops_what_it_holds_once() {
        let none = zeroed::<ZeroOption<std::rc::Rc<u32>>>();
        assert!(none.is_none());
        assert!(none.as_ref().is_none());
        drop(none);

        let counted = std::rc::Rc::new(7u32);
        let mut place = ZeroOption::some(std::rc::Rc::clone(&counted));
        assert!(place.is_some());
        assert_eq!(place.as_deref(), Some(&7));
        assert_eq!(std::rc::Rc::strong_count(&counted), 2);
        let taken = place.take().expect("the value held");
        assert!(place.is_none());
        assert!(place.take().is_none(), "a value is given up once");
        assert!(place.replace(taken).is_none());
        let before = place.replace(std::rc::Rc::new(8));
        assert_eq!(before.as_deref(), Some(&7));
        drop(before);
        assert_eq!(std::rc::Rc::strong_count(&counted), 1);
        place.set(Some(std::rc::Rc::clone(&counted)));
        assert_eq!(std::rc::Rc::strong_count(&counted), 2);
        if let Some(value) = place.as_mut() {
            *value = std::rc::Rc::new(9);
        }
        assert_eq!(std::rc::Rc::strong_count(&counted), 1);
        place.set(Some(std::rc::Rc::clone(&counted)));
        drop(place);
        assert_eq!(
            std::rc::Rc::strong_count(&counted),
            1,
            "the value held is dropped with its place"
        );
        assert!(ZeroOption::from(None::<u8>).is_none());
        assert_eq!(ZeroOption::from(Some(3u8)).as_ref(), Some(&3));
    }

    /// What a holder keeps beside a `ZeroOption`'s value stays through every step of the value, and
    /// lies in the bytes ahead of it. Turned red by a step that writes the whole option anew, or by a
    /// place past the value, which makes the option longer.
    #[test]
    fn what_lies_beside_a_value_stays_as_the_value_moves() {
        let zero = zeroed::<ZeroOption<u64, u8>>();
        assert_eq!((zero.is_none(), *zero.beside()), (true, 0));
        let mut place = ZeroOption::<u64, u8>::none_beside(3);
        place.put(7);
        assert_eq!((place.as_ref(), *place.beside()), (Some(&7), 3));
        *place.beside_mut() |= 4;
        assert_eq!(place.take(), Some(7));
        place.insert(8);
        place.clear();
        assert_eq!((place.is_none(), *place.beside()), (true, 7));
        assert_eq!(
            core::mem::size_of::<ZeroOption<u64, u8>>(),
            core::mem::size_of::<ZeroOption<u64>>()
        );
    }

    /// A `ZeroOption` lets go of its value where it lies: `put` of the one held before, `clear` of
    /// the one held, once. Turned red by a `put` that writes over a value held, or by a `clear`
    /// that leaves the flag set.
    #[test]
    fn a_zero_option_lets_go_of_its_value_where_it_lies() {
        let (first, second) = (std::rc::Rc::new(1u32), std::rc::Rc::new(2u32));
        let mut place = ZeroOption::NONE;
        place.clear();
        place.put(std::rc::Rc::clone(&first));
        assert_eq!(std::rc::Rc::strong_count(&first), 2);
        place.put(std::rc::Rc::clone(&second));
        assert_eq!(std::rc::Rc::strong_count(&first), 1);
        assert_eq!(place.as_deref(), Some(&2));
        place.clear();
        assert!(place.is_none());
        assert_eq!(std::rc::Rc::strong_count(&second), 1);
        drop(place);
        assert_eq!(std::rc::Rc::strong_count(&second), 1, "dropped once");
    }

    /// None is written in the flag's bytes alone, which lie ahead of the value's place. Turned red
    /// by a `write_none` that writes the value's place, or by a flag laid out past it.
    #[test]
    fn a_zero_options_none_is_written_ahead_of_its_value() {
        const LEFT: u8 = 0x5a;
        type Place = ZeroOption<[u64; 4]>;
        let mut place = core::mem::MaybeUninit::<Place>::uninit();
        let at = place.as_mut_ptr();
        // SAFETY: the place is this test's own, aligned for one; its bytes were all written before
        // they are read, and it is read as a value only once none is written in it.
        let (past, none) = unsafe {
            at.cast::<u8>()
                .write_bytes(LEFT, core::mem::size_of::<Place>());
            Place::write_none(at);
            let past = core::slice::from_raw_parts(
                at.cast::<u8>().add(Place::FLAG_BYTES),
                core::mem::size_of::<Place>() - Place::FLAG_BYTES,
            );
            (past.iter().all(|byte| *byte == LEFT), (*at).is_none())
        };
        assert!(past, "the value's place is left as it lay");
        assert!(none);
        assert_eq!(Place::FLAG_BYTES, core::mem::align_of::<u64>());
    }

    /// A block of two tables of the lent policy and one of the static policy.
    #[repr(C)]
    struct TwoTables {
        names: BoundedVec<u32, 4, Lent>,
        words: BoundedVec<u64, 3, Lent>,
        inline: BoundedVec<u16, 2, Static>,
    }

    // SAFETY: every field is `ZeroEmpty`.
    unsafe impl ZeroEmpty for TwoTables {}

    /// The block's description: each table of the lent shape and how many rows it is lent.
    const TWO_TABLES: [SeqPlace; 2] = [
        SeqPlace::of::<u32>(core::mem::offset_of!(TwoTables, names), 4),
        SeqPlace::of::<u64>(core::mem::offset_of!(TwoTables, words), 3),
    ];

    /// A place whose room is a const of the caller's is the place `SeqPlace::of` makes of that
    /// room. Turned red by `of_room` placing a room other than `ROOM`.
    #[test]
    fn a_place_of_a_const_room_is_the_place_of_that_room() {
        assert_eq!(
            SeqPlace::of_room::<u64, 3>(core::mem::offset_of!(TwoTables, words)),
            TWO_TABLES[1]
        );
    }

    /// A block of zero bytes is every table empty; its description lent at the build's bounds (no
    /// count named), each table of the lent shape takes as many values as its bound and refuses
    /// the next, the first table's rows are the arena's first span, and the static table beside
    /// them is untouched. Turned red by `lend_seqs` lending a line of the build's bound a room other
    /// than its own, or rows other than the arena's.
    #[test]
    fn a_description_lent_at_its_bounds_holds_each_tables_rows() {
        let counts = RowCounts::NONE;
        let bytes = seq_bytes(&TWO_TABLES, &counts).expect("within the address space");
        let layout = std::alloc::Layout::from_size_align(bytes, ARENA_ALIGN).expect("a layout");
        // SAFETY: the layout is of some bytes.
        let block = unsafe { std::alloc::alloc_zeroed(layout) };
        let base = NonNull::new(block).expect("the test allocator answers");
        // SAFETY: the block is aligned to `ARENA_ALIGN` and used by this arena alone until it
        // goes back below, after every table lent from it.
        let mut arena = unsafe { Arena::over(base, bytes) };
        let mut tables = zeroed::<TwoTables>();
        assert!(tables.names.is_empty() && tables.words.is_empty() && tables.inline.is_empty());
        let at = NonNull::from(&mut tables).cast::<u8>();
        let mut lend = TableLender::new(&mut arena);
        // SAFETY: the lines name the two sequences of `tables`, rows of `u32` and `u64`, empty.
        unsafe { lend_seqs(at, &TWO_TABLES, &counts, &mut lend) };
        assert_eq!(lend.finish(), Ok(()));
        for name in 0..4 {
            assert!(tables.names.push(name).is_ok());
        }
        assert!(matches!(tables.names.push(9), Err(CapacityFull(9))));
        for word in [7u64, 8, 9] {
            assert!(tables.words.push(word).is_ok());
        }
        assert!(matches!(tables.words.push(10), Err(CapacityFull(10))));
        assert_eq!(tables.names.as_ref(), &[0, 1, 2, 3]);
        assert_eq!(tables.words.as_ref(), &[7, 8, 9]);
        assert_eq!(
            tables.names.as_ptr().cast::<u8>(),
            block.cast_const(),
            "the first table's rows are the arena's first span"
        );
        assert!(tables.inline.is_empty());
        tables.names.clear();
        assert_eq!(tables.names.free_slots(), 4);
        drop(tables);
        // SAFETY: the tables lent from the block are gone; it goes back with its layout.
        unsafe { std::alloc::dealloc(block, layout) };
    }

    /// Two parts' counts joined state each count either part states: a line of either part is lent
    /// its own count, a line of neither none, and a count both state is the larger. Turned red by a
    /// join that keeps one side's count alone or adds the two.
    #[test]
    fn joined_counts_state_each_parts_count() {
        let tables = RowCounts::NONE
            .with(RowCount::Keyexprs, 3)
            .with(RowCount::Queries, 1);
        let sets = RowCounts::NONE
            .with(RowCount::FaceSets, 4)
            .with(RowCount::Queries, 2);
        let joined = tables.and(&sets);
        let line = |count| TWO_TABLES[0].counted(count);
        assert_eq!(joined.of(&line(RowCount::Keyexprs)), 3);
        assert_eq!(joined.of(&line(RowCount::FaceSets)), 4);
        assert_eq!(
            joined.of(&line(RowCount::Queries)),
            2,
            "the larger of the two"
        );
        assert_eq!(joined.of(&line(RowCount::HeldSets)), 0, "stated by neither");
        assert_eq!(sets.and(&tables), joined, "either order");
    }

    /// The plan's walk of the same description lends each table the rows its count states, at most
    /// its room, from the arena's next span in the lines' order: each table's rows lie at the
    /// offset the plan's count of the lines before it says, no two tables' rows meet, and the arena
    /// took what the count of every line says. A count past a table's room is refused, and that
    /// table and every one after it are lent no rows. Turned red by `lend_seqs` lending a count
    /// other than the line's, or past its room, by `seq_bytes` counting a span the lend does not
    /// take, or by a refusal that leaves a later table rows.
    #[test]
    fn a_plan_lends_each_line_the_rows_its_count_states() {
        const LINES: [SeqPlace; 2] = [
            TWO_TABLES[0].counted(RowCount::Keyexprs),
            TWO_TABLES[1].counted(RowCount::Subscribers),
        ];
        let counts = RowCounts::NONE
            .with(RowCount::Keyexprs, 3)
            .with(RowCount::Subscribers, 2);
        let bytes = seq_bytes(&LINES, &counts).expect("within the address space");
        let first = Arena::stride_bytes(3, core::mem::size_of::<u32>()).expect("small");
        let second = Arena::stride_bytes(2, core::mem::size_of::<u64>()).expect("small");
        assert_eq!(bytes, first + second, "the count is each line's span");
        let layout = std::alloc::Layout::from_size_align(bytes, ARENA_ALIGN).expect("a layout");
        // SAFETY: the layout is of some bytes.
        let block = unsafe { std::alloc::alloc_zeroed(layout) };
        let base = NonNull::new(block).expect("the test allocator answers");
        // SAFETY: the block is aligned to `ARENA_ALIGN` and used by this arena alone until it
        // goes back below, after every table lent from it.
        let mut arena = unsafe { Arena::over(base, bytes) };
        let mut tables = zeroed::<TwoTables>();
        let at = NonNull::from(&mut tables).cast::<u8>();
        let mut lend = TableLender::new(&mut arena);
        // SAFETY: the lines name the two sequences of `tables`, rows of `u32` and `u64`, empty.
        unsafe { lend_seqs(at, &LINES, &counts, &mut lend) };
        assert_eq!(lend.finish(), Ok(()));
        assert_eq!(
            arena.high_water(),
            bytes,
            "the lend took what the plan counted"
        );
        let mut spans = std::vec::Vec::new();
        let mut offset = 0;
        for (line, rows) in LINES.iter().zip([3usize, 2]) {
            // SAFETY: the line names a sequence of `tables`, read and not written.
            let (lent, room) = unsafe { seq_rows(at, line) };
            let lent = lent.expect("a lent table has rows").as_ptr() as usize - block as usize;
            assert_eq!(lent, offset, "the rows lie where the plan's count says");
            assert_eq!(room as usize, rows, "the table holds its count's rows");
            let span = Arena::stride_bytes(rows, line.stride as usize).expect("small");
            spans.push(lent..lent + span);
            offset += span;
        }
        assert!(spans[0].end <= spans[1].start, "no two tables' rows meet");
        for name in 0..3 {
            assert!(tables.names.push(name).is_ok());
        }
        assert!(tables.names.push(9).is_err(), "three rows were counted");
        assert!(tables.words.push(1).is_ok() && tables.words.push(2).is_ok());
        assert!(tables.words.push(3).is_err(), "two rows were counted");

        let over = RowCounts::NONE
            .with(RowCount::Keyexprs, 5)
            .with(RowCount::Subscribers, 1);
        let mut short = Arena::empty();
        let mut refused = zeroed::<TwoTables>();
        let at = NonNull::from(&mut refused).cast::<u8>();
        let mut lend = TableLender::new(&mut short);
        // SAFETY: as above.
        unsafe { lend_seqs(at, &LINES, &over, &mut lend) };
        assert_eq!(
            lend.finish(),
            Err(LendRefused::OverCeiling {
                rows: 5,
                ceiling: 4
            })
        );
        assert!(refused.names.push(1).is_err() && refused.words.push(1).is_err());
        drop(tables);
        // SAFETY: the tables lent from the block are gone; it goes back with its layout.
        unsafe { std::alloc::dealloc(block, layout) };
    }

    /// A set of the span shape: its handle and two columns.
    #[repr(C)]
    struct SpannedSet {
        rows: Option<NonNull<u8>>,
        names: Span,
        words: Span,
    }

    // SAFETY: a null handle and two spans of no rows.
    unsafe impl ZeroEmpty for SpannedSet {}

    /// The set's description: its handle and its two columns, the first lent a count.
    const SPANNED_SET: [SeqPlace; 3] = [
        SeqPlace::handle(core::mem::offset_of!(SpannedSet, rows)),
        SeqPlace::column::<u32>(core::mem::offset_of!(SpannedSet, names), 4)
            .counted(RowCount::Keyexprs),
        SeqPlace::column_of_room::<u64, 3>(core::mem::offset_of!(SpannedSet, words)),
    ];

    /// The walk writes a set's handle with the arena's first byte and each column's span with its
    /// rows' offset from there and the rows its count states, the spans in the lines' order and
    /// taking what the plan counted; a refused column and every one after it are lent no rows.
    /// Turned red by a column line written as a sequence, by a span measured from anything but
    /// the arena's first byte, or by `seq_bytes` counting a span the lend does not take.
    #[test]
    fn a_column_line_lends_its_span_from_the_arenas_first_byte() {
        let counts = RowCounts::NONE.with(RowCount::Keyexprs, 2);
        let bytes = seq_bytes(&SPANNED_SET, &counts).expect("within the address space");
        let names = Arena::stride_bytes(2, core::mem::size_of::<u32>()).expect("small");
        let words = Arena::stride_bytes(3, core::mem::size_of::<u64>()).expect("small");
        assert_eq!(bytes, names + words, "a handle line takes no bytes");
        let layout = std::alloc::Layout::from_size_align(bytes, ARENA_ALIGN).expect("a layout");
        // SAFETY: the layout is of some bytes.
        let block = unsafe { std::alloc::alloc_zeroed(layout) };
        let base = NonNull::new(block).expect("the test allocator answers");
        // SAFETY: the block is aligned to `ARENA_ALIGN` and used by this arena alone until it
        // goes back below.
        let mut arena = unsafe { Arena::over(base, bytes) };
        let mut set = zeroed::<SpannedSet>();
        assert_eq!(set.rows, None, "a set of zero bytes is lent nothing");
        let at = NonNull::from(&mut set).cast::<u8>();
        let mut lend = TableLender::new(&mut arena);
        // SAFETY: the lines name the handle and the two spans of `set`, which hold no value.
        unsafe { lend_seqs(at, &SPANNED_SET, &counts, &mut lend) };
        assert_eq!(lend.finish(), Ok(()));
        assert_eq!(
            arena.high_water(),
            bytes,
            "the lend took what the plan counted"
        );
        assert_eq!(set.rows, Some(base), "the handle is the arena's first byte");
        assert_eq!(set.names, Span::new(0, 2).expect("small"));
        let handle = set.rows.expect("the walk wrote the handle");
        // SAFETY: the walk wrote the spans and the handle, the spans inside the handle's block.
        let (first_names, first_words) =
            unsafe { (set.names.first(handle), set.words.first(handle)) };
        assert_eq!(first_names, base);
        assert_eq!(set.words, Span::new(names, 3).expect("small"));
        assert_eq!(
            first_words.as_ptr() as usize - block as usize,
            names,
            "the second column's rows follow the first's span"
        );

        let over = RowCounts::NONE.with(RowCount::Keyexprs, 5);
        let mut short = Arena::empty();
        let mut refused = zeroed::<SpannedSet>();
        let at = NonNull::from(&mut refused).cast::<u8>();
        let mut lend = TableLender::new(&mut short);
        // SAFETY: as above.
        unsafe { lend_seqs(at, &SPANNED_SET, &over, &mut lend) };
        assert_eq!(
            lend.finish(),
            Err(LendRefused::OverCeiling {
                rows: 5,
                ceiling: 4
            })
        );
        assert_eq!((refused.names.room(), refused.words.room()), (0, 0));
        // SAFETY: nothing lent from the block is used after; it goes back with its layout.
        unsafe { std::alloc::dealloc(block, layout) };
    }

    /// The writes a build folds a description to are what the walk of it at the build's bound
    /// writes: each set's handle the rows' first byte and each column's span at the same offset
    /// and room, and the bytes taken the walk's, a counted line lent its room too. Turned red by a
    /// fold that rounds a span other than the arena does, or skips a counted line.
    #[test]
    fn the_folded_writes_are_what_the_walk_at_the_bound_writes() {
        let bytes = laid_out_bytes(&SPANNED_SET, false).expect("small");
        let laid = laid_out::<3>(&SPANNED_SET).expect("a region's description");
        let mut folded = [LaidLine::EMPTY; 3];
        assert_eq!(fold_laid_out(&SPANNED_SET, &mut folded, false), Ok(bytes));
        assert_eq!(folded, laid);
        let layout = std::alloc::Layout::from_size_align(bytes, ARENA_ALIGN).expect("a layout");
        // SAFETY: the layout is of some bytes.
        let (one, two) = unsafe {
            (
                std::alloc::alloc_zeroed(layout),
                std::alloc::alloc_zeroed(layout),
            )
        };
        let (one, two) = (
            NonNull::new(one).expect("the test allocator answers"),
            NonNull::new(two).expect("the test allocator answers"),
        );
        let mut walked = zeroed::<SpannedSet>();
        // SAFETY: the blocks are aligned to `ARENA_ALIGN`, zero, and this test's alone.
        let mut arena = unsafe { Arena::over_zeroed(one, bytes) };
        let mut lend = TableLender::new(&mut arena);
        // SAFETY: the lines name the handle and the two spans of `walked`, which hold no value.
        unsafe {
            lend_seqs(
                NonNull::from(&mut walked).cast::<u8>(),
                &SPANNED_SET,
                &RowCounts::BOUND,
                &mut lend,
            );
        }
        assert_eq!(lend.finish(), Ok(()));
        assert_eq!(arena.high_water(), bytes);
        let mut written = zeroed::<SpannedSet>();
        // SAFETY: as above, the writes folded from the set's own lines.
        unsafe { write_laid_out(NonNull::from(&mut written).cast::<u8>(), &laid, two) };
        assert_eq!((walked.rows, written.rows), (Some(one), Some(two)));
        assert_eq!((walked.names, walked.words), (written.names, written.words));
        assert_eq!(written.names.room(), 4, "a counted line is lent its room");
        // SAFETY: nothing lent from the blocks is used after; they go back with their layout.
        unsafe {
            std::alloc::dealloc(one.as_ptr(), layout);
            std::alloc::dealloc(two.as_ptr(), layout);
        }
    }

    /// The writes of a description in a room of more lines than it has are the fold's, and no
    /// more: the room's other lines are written by nothing. Turned red by a room whose writes
    /// keep a line past the description's.
    #[test]
    fn a_rooms_writes_are_the_descriptions_alone() {
        let laid = LaidLines::<5>::of(&SPANNED_SET, false).expect("room for its lines");
        assert_eq!(
            laid.as_slice(),
            &laid_out::<3>(&SPANNED_SET).expect("a region's description")[..]
        );
        assert!(LaidLines::<5>::of(&[], false)
            .expect("room for no line")
            .as_slice()
            .is_empty());
    }

    /// Slot maps folded beside one another lie past every other line's rows, a slot of each in one
    /// stride and down from the end of the bytes, whatever their rooms; folded apart, each has a run
    /// of its own in the lines' order. The bytes are the fold's either way. Turned red by a stride of
    /// other than the tables' slots, by a room of the smallest table, by another line laid among
    /// them, or by a table that may not lie beside others put there.
    #[test]
    fn slot_maps_folded_beside_one_another_lie_down_from_the_end() {
        let slots = |seq, room, stride, slots| SeqPlace {
            seq,
            room,
            stride,
            ..SeqPlace::column::<u64>(0, 1).of_slots(slots)
        };
        let lines = [
            slots(0, 3, 24, SlotsLie::Beside),
            SeqPlace::column::<u32>(32, 5),
            slots(64, 9, 48, SlotsLie::Apart),
            slots(96, 7, 32, SlotsLie::Beside),
        ];
        let folded = |beside| {
            let mut laid = [LaidLine::EMPTY; 4];
            let bytes = fold_laid_out(&lines, &mut laid, beside).expect("a region's description");
            assert_eq!(laid_out_bytes(&lines, beside), Ok(bytes));
            (
                bytes,
                laid.map(|line| (line.seq, line.at, line.room, line.step)),
            )
        };
        // 24 and 32 bytes, on an arena's alignment, seven times past 32 bytes and 432.
        assert_eq!(
            folded(true),
            (
                464 + 7 * 64,
                [
                    (0, 464 + 6 * 64, 3, -64),
                    (32, 0, 5, 0),
                    (64, 32, 9, 48),
                    (96, 464 + 6 * 64 + 24, 7, -64)
                ]
            )
        );
        assert_eq!(
            folded(false),
            (
                80 + 32 + 432 + 224,
                [
                    (0, 0, 3, 24),
                    (32, 80, 5, 0),
                    (64, 112, 9, 48),
                    (96, 544, 7, 32)
                ]
            )
        );
    }

    /// A slot map that lies down has its first slot beside the first row of the line after it, in a
    /// run of the bytes it takes apart, and the place the two meet at is told from the rows' end;
    /// where no slot map lies beside another it lies up as one apart does. Turned red by a first slot
    /// at its run's start, by a run of other bytes, or by a place counted from the rows' start.
    #[test]
    fn a_slot_map_that_lies_down_meets_the_next_lines_first_row() {
        let slots = |seq, room, stride, slots| SeqPlace {
            seq,
            room,
            stride,
            ..SeqPlace::column::<u64>(0, 1).of_slots(slots)
        };
        let lines = [
            slots(0, 7, 32, SlotsLie::Beside),
            slots(32, 9, 48, SlotsLie::Down),
            SeqPlace::column::<u32>(64, 5),
        ];
        let folded = |lines: &[SeqPlace], beside| {
            let mut laid = [LaidLine::EMPTY; 3];
            let bytes = fold_laid_out(lines, &mut laid, beside).expect("a region's description");
            assert_eq!(laid_out_bytes(lines, beside), Ok(bytes));
            (bytes, laid.map(|line| (line.at, line.step)))
        };
        assert_eq!(
            folded(&lines, true),
            (464 + 224, [(464 + 6 * 32, -32), (8 * 48, -48), (432, 0)])
        );
        assert_eq!(
            folded(&lines, false),
            (464 + 224, [(0, 32), (224, 48), (656, 0)])
        );
        assert_eq!(
            first_rows_meet(&lines),
            Some(FirstRowsMeet {
                past: 32 + 224,
                under: 48,
                over: 4,
                beside: 32,
            })
        );
        let none_beside = [
            slots(0, 7, 32, SlotsLie::Apart),
            slots(32, 9, 48, SlotsLie::Down),
            SeqPlace::column::<u32>(64, 5),
        ];
        assert_eq!(
            folded(&none_beside, true).1,
            [(0, 32), (224, 48), (656, 0)],
            "none lies down where none lies beside another"
        );
        assert_eq!(first_rows_meet(&none_beside), None);
        assert_eq!(first_rows_meet(&lines[..2]), None, "no line follows");
    }

    /// Slot maps beside one another whose bytes pass the address space, or whose first slot lies past
    /// what a span addresses, are refused; none of them folds as if apart. Turned red by a stride or
    /// an offset cut to its low bits.
    #[test]
    fn slot_maps_past_a_span_are_not_folded_beside_one_another() {
        let slots = |room, stride| SeqPlace {
            room,
            stride,
            ..SeqPlace::column::<u64>(0, 1).of_slots(SlotsLie::Beside)
        };
        let mut two = [LaidLine::EMPTY; 2];
        assert_eq!(
            fold_laid_out(&[slots(1, 1 << 31), slots(1, 8)], &mut two, true),
            Err(LayoutRefused::PastSpan)
        );
        assert_eq!(
            fold_laid_out(&[slots(1 << 16, 1 << 16), slots(2, 16)], &mut two, true),
            Err(if cfg!(target_pointer_width = "64") {
                LayoutRefused::PastSpan
            } else {
                LayoutRefused::PastAddressSpace
            })
        );
        assert_eq!(fold_laid_out(&[], &mut [], true), Ok(0), "of no line");
    }

    /// A description of more lines than its room is refused (in a `const`, the build fails), and
    /// so is a fold into writes not of its lines' count. Turned red by a room that drops the lines
    /// past it, or by a fold that writes fewer lines than it reads.
    #[test]
    fn a_description_past_its_room_is_refused() {
        assert_eq!(
            LaidLines::<2>::of(&SPANNED_SET, false),
            Err(LayoutRefused::PastRoom)
        );
        assert_eq!(laid_out::<2>(&SPANNED_SET), Err(LayoutRefused::PastRoom));
        let mut more = [LaidLine::EMPTY; 4];
        assert_eq!(
            fold_laid_out(&SPANNED_SET, &mut more, false),
            Err(LayoutRefused::PastRoom)
        );
    }

    /// A refused fold names its reason to the assertion that fails the build, a fold that was not
    /// refused names none, and the writes a refused `const` holds meanwhile are none. Turned red by
    /// a message of a fold that was not refused, or writes held for a refused one.
    #[test]
    fn a_refused_fold_names_its_reason_and_holds_no_writes() {
        assert_eq!(
            LayoutRefused::of(&LaidLines::<2>::of(&SPANNED_SET, false)),
            LayoutRefused::PastRoom.reason()
        );
        assert_eq!(LayoutRefused::of(&laid_out_bytes(&SPANNED_SET, false)), "");
        assert!(LaidLines::<4>::EMPTY.as_slice().is_empty());
    }

    /// A region's set holds no table's own sequence, so a description with one is no region's:
    /// its fold is refused (in a `const`, the build fails). Turned red by a fold that writes a
    /// span over a sequence.
    #[test]
    fn a_fold_refuses_a_tables_own_sequence() {
        let mut out = [LaidLine::EMPTY; 1];
        assert_eq!(
            fold_laid_out(&[SeqPlace::of_room::<u32, 2>(0)], &mut out, false),
            Err(LayoutRefused::OwnSequence)
        );
    }

    /// A column whose rows would pass what a span's 32 bits address, or whose room is a handle's,
    /// is refused, and so are rows past a 32-bit target's address space; a refusal names its
    /// reason. Turned red by a fold that keeps the low bits of a start past 32 bits, or panics
    /// where it refuses.
    #[test]
    fn a_fold_refuses_a_column_past_a_span() {
        let handle_room = SeqPlace {
            room: LaidLine::HANDLE,
            ..SeqPlace::column::<u8>(0, 1)
        };
        let mut out = [LaidLine::EMPTY; 1];
        assert_eq!(
            fold_laid_out(&[handle_room], &mut out, false),
            Err(LayoutRefused::PastSpan)
        );
        // The most rows of the widest stride a line states: past a 32-bit address space, and on
        // a 64-bit one within it but past a span's 32 bits for a column after them.
        let past_all = SeqPlace {
            room: u32::MAX - 1,
            stride: u32::MAX,
            ..SeqPlace::column::<u8>(0, 1)
        };
        #[cfg(target_pointer_width = "32")]
        assert_eq!(
            fold_laid_out(&[past_all], &mut out, false),
            Err(LayoutRefused::PastAddressSpace)
        );
        #[cfg(target_pointer_width = "64")]
        {
            let mut two = [LaidLine::EMPTY; 2];
            assert_eq!(
                fold_laid_out(&[past_all, past_all], &mut two, false),
                Err(LayoutRefused::PastSpan)
            );
        }
        // The second column starts at 8 GiB of rows, past a span's 32 bits.
        #[cfg(target_pointer_width = "64")]
        {
            let wide = SeqPlace {
                room: 1 << 31,
                stride: 4,
                ..SeqPlace::column::<u8>(0, 1)
            };
            let mut two = [LaidLine::EMPTY; 2];
            assert_eq!(
                fold_laid_out(&[wide, wide], &mut two, false),
                Err(LayoutRefused::PastSpan)
            );
        }
        assert_eq!(
            LayoutRefused::PastSpan.reason(),
            "a span addresses its rows in 32 bits"
        );
    }

    /// A span addresses its rows in 32 bits from its handle: an offset past them is no span, and
    /// the lend that would start one there is refused. Read on offsets alone. Turned red by a
    /// span that keeps the offset's low bits.
    #[test]
    fn an_offset_past_32_bits_is_refused() {
        let last = u32::MAX as usize;
        assert_eq!(Span::new(last, 1).map(Span::room), Some(1));
        if let Ok(past) = usize::try_from(u64::from(u32::MAX) + 1) {
            assert_eq!(Span::new(past, 1), None);
        }
        assert_eq!(Span::default().room(), 0);
    }

    /// A room of one row composes a key in the row it holds, and of all zero bytes holds none.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn an_inline_room_composes_in_its_own_row() {
        use crate::wireexpr_resolve::{ComposeInline, ComposeRoom};
        let mut room = zeroed::<ComposeInline>();
        // The buffer borrows the room and the frame, so each use takes it again.
        assert_eq!(room.buffer(&mut Default::default()).as_str(), "");
        assert!(room
            .buffer(&mut Default::default())
            .push_str("demo/key")
            .is_ok());
        assert_eq!(room.buffer(&mut Default::default()).as_str(), "demo/key");
    }

    /// A set's column holds the span its description lent it, not a pointer nor its bound: a list's
    /// is a span and a count, whatever its rows' type and bound. Turned red by a column that keeps
    /// a pointer to its rows, or its build's bound, in its bytes.
    #[test]
    fn a_set_column_holds_its_span_not_a_pointer() {
        assert_eq!(core::mem::size_of::<SpanVec<u64, 8>>(), 12);
        assert_eq!(core::mem::size_of::<SpanVec<[u8; 3], 1000>>(), 12);
        assert_eq!(
            core::mem::size_of::<SetHandle>(),
            core::mem::size_of::<usize>()
        );
    }

    /// The lent and the region policies keep one list column: naming one policy's for the other
    /// compiles only so, and the lent policy's is a span and a count, no pointer. Turned red (it
    /// stops compiling) by a policy that gets a column of its own again, or by a pointer that
    /// returns to the lent policy's column.
    #[test]
    fn a_lent_and_a_region_column_are_one_type() {
        let one: <Lent as Storage>::VecColumn<u64, 8> =
            <<Region as Storage>::VecColumn<u64, 8> as VecColumn<u64>>::empty();
        assert_eq!(one.len(), 0);
        assert_eq!(
            core::mem::size_of::<<Lent as Storage>::VecColumn<u64, 8>>(),
            12
        );
    }

    /// A list of the lent policy lent by its description from an arena: its handle is the arena's
    /// first byte and its rows lie its span's offset from there; it takes the rows its line lends
    /// and refuses the next; it drops the values it holds once, where they lie, as it goes; of
    /// zero bytes, lent nothing, it has no room. Turned red by a lent list that reads its
    /// room from `N`, by a handle that is not the arena's first byte, or by a set's drop that
    /// skips the lent policy (`Storage::ROWS_LENT_BY_SET`).
    #[test]
    fn a_lent_lists_rows_lie_at_its_handle_and_its_spans_offset() {
        struct Counted(std::rc::Rc<core::cell::Cell<usize>>);
        impl Drop for Counted {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }
        type List = SetVec<Counted, 4, Lent>;
        let lines = List::places(0);
        let lines = lines.seq_lines();
        let bytes = seq_bytes(lines, &RowCounts::BOUND).expect("within the address space");
        let mut arena = arena_of(bytes);
        let base = arena.base;
        let mut list = std::boxed::Box::new(zeroed::<List>());
        assert_eq!(list.free_slots(), 0, "a list of zero bytes is lent no rows");
        assert!(list.as_slice().is_empty());
        let dropped = std::rc::Rc::new(core::cell::Cell::new(0));
        let mut lend = TableLender::new(&mut arena);
        // SAFETY: the lines are the list's handle and column, which holds no value; the arena's
        // memory is leaked, so it outlives the list.
        unsafe {
            lend_seqs(
                NonNull::from(&mut *list).cast::<u8>(),
                lines,
                &RowCounts::BOUND,
                &mut lend,
            );
        }
        assert_eq!(lend.finish(), Ok(()));
        assert_eq!(
            list.rows.get(),
            Some(base),
            "the handle is the arena's first byte"
        );
        let first = list
            .column
            .first(list.rows)
            .expect("the list was lent rows");
        assert_eq!(
            first.as_ptr() as usize - base.as_ptr() as usize,
            list.column.span.at as usize,
            "the rows lie the span's offset from the handle"
        );
        assert_eq!(list.free_slots(), 4);
        for _ in 0..4 {
            assert!(list
                .rows()
                .push(Counted(std::rc::Rc::clone(&dropped)))
                .is_ok());
        }
        assert!(
            list.rows()
                .push(Counted(std::rc::Rc::clone(&dropped)))
                .is_err(),
            "four rows were lent"
        );
        assert_eq!(dropped.get(), 1, "the refused value alone was dropped");
        drop(list);
        assert_eq!(
            dropped.get(),
            5,
            "each value held dropped once, where it lies"
        );
    }

    /// A list of the region policy takes its room from the span its description lent it, not
    /// from its type's bound: lent two rows by a line narrowed from its bound of eight, it takes
    /// two values and refuses the third; of zero bytes, lent nothing, it refuses every value.
    /// Turned red by a list that reads its room from `N`, or takes a value with no rows lent.
    #[test]
    fn a_column_takes_its_room_from_its_span() {
        let mut list = std::boxed::Box::new(zeroed::<SetVec<u32, 8, Region>>());
        assert_eq!(list.free_slots(), 0, "a list of zero bytes is lent no rows");
        let lines = SetVec::<u32, 8, Region>::places(0);
        let lines = lines.seq_lines();
        assert_eq!(lines.len(), SET_VEC_LINES);
        assert_eq!(
            (lines[0].shape, lines[1].shape),
            (Shape::Handle, Shape::Column)
        );
        assert_eq!(lines[1].room, 8, "the description holds the bound");
        let narrowed = [
            lines[0],
            SeqPlace {
                room: 2,
                ..lines[1]
            },
        ];
        let at = NonNull::from(&mut *list).cast::<u8>();
        // SAFETY: the lines are the list's handle and its column, which holds no value; the list
        // is dropped before the rows.
        let rows = unsafe { TestRows::lend(at, &narrowed) };
        assert_eq!(list.free_slots(), 2, "its room is its span's");
        assert!(list.rows().push(1).is_ok());
        assert!(list.rows().push(2).is_ok());
        assert!(list.rows().push(3).is_err(), "two rows are all it was lent");
        assert_eq!(list.as_slice(), &[1, 2]);
        drop(list);
        drop(rows);
    }

    /// A set its description lent no rows refuses every value as a full one does, and a set whose
    /// column holds a span but whose handle is none reaches no row. Turned red by a column that
    /// takes a value past its span's room, or reads its span from anything but its set's handle.
    #[test]
    fn a_set_lent_no_rows_refuses_every_value() {
        let mut list = std::boxed::Box::new(zeroed::<SetVec<u32, 4, Region>>());
        let lines = SetVec::<u32, 4, Region>::places(0);
        let lines = lines.seq_lines();
        let none = [
            lines[0],
            SeqPlace {
                room: 0,
                ..lines[1]
            },
        ];
        let at = NonNull::from(&mut *list).cast::<u8>();
        // SAFETY: the lines are the list's, which holds no value; it is dropped before the rows.
        let rows = unsafe { TestRows::lend(at, &none) };
        assert!(list.rows.get().is_some(), "the walk wrote the handle");
        assert_eq!(list.free_slots(), 0);
        assert!(list.rows().push(1).is_err(), "no row was lent");
        assert!(list.as_slice().is_empty());
        drop(list);
        drop(rows);

        let mut unhandled = zeroed::<SetVec<u32, 4, Region>>();
        unhandled.column.span = Span::new(0, 4).expect("small");
        assert_eq!(
            unhandled.free_slots(),
            0,
            "no handle reaches the span's rows"
        );
        assert!(unhandled.as_slice().is_empty());
    }

    /// The bound counts lend every line its room, a line of a plan's count too, and the bytes a
    /// build lays out are what that walk takes. Turned red by a layout that lends a counted line
    /// the count the plan left at none.
    #[test]
    fn the_bound_counts_lend_each_line_its_room() {
        let counted = SeqPlace::column::<u32>(0, 3).counted(RowCount::Keyexprs);
        assert_eq!(RowCounts::NONE.of(&counted), 0);
        assert_eq!(RowCounts::BOUND.of(&counted), 3);
        assert_eq!(RowCounts::NONE.and(&RowCounts::BOUND).of(&counted), 3);
        assert_eq!(
            laid_out_bytes(&[counted], false),
            Ok(Arena::stride_bytes(3, core::mem::size_of::<u32>()).expect("small"))
        );
    }

    /// A set drops each value its rows hold, where they lie, once, as it goes, and none of the
    /// rows it holds no value in. Turned red by a drop that leaves a value in the rows, drops
    /// one twice, or reads past the count.
    #[test]
    fn a_set_drops_the_values_its_rows_hold() {
        struct Counted(std::rc::Rc<core::cell::Cell<usize>>);
        impl Drop for Counted {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }
        let dropped = std::rc::Rc::new(core::cell::Cell::new(0));
        let mut list = std::boxed::Box::new(zeroed::<SetVec<Counted, 4, Region>>());
        let at = NonNull::from(&mut *list).cast::<u8>();
        // SAFETY: the lines are the list's, which holds no value; it is dropped before the rows.
        let rows =
            unsafe { TestRows::lend(at, SetVec::<Counted, 4, Region>::places(0).seq_lines()) };
        for _ in 0..3 {
            assert!(list
                .rows()
                .push(Counted(std::rc::Rc::clone(&dropped)))
                .is_ok());
        }
        assert_eq!(dropped.get(), 0);
        drop(list);
        assert_eq!(dropped.get(), 3, "each value dropped once");
        drop(rows);
    }
}

/// Hold what a plan lent through `lines` at `base`, a value of `size` bytes, to its description:
/// each line's sequence lies inside the value and no two share a place, each table holds its line's
/// count, its rows lie at the offset the plan's count of the lines before it says from the first
/// table's, and no two tables' rows meet. Answers the bytes the lines take, which the arena that
/// lent them took.
///
/// # Safety
/// Each line names a [`LentSeq`] at `base` that a plan lent its rows, which nothing writes during
/// the call.
#[cfg(all(test, feature = "storage-profile"))]
pub(crate) unsafe fn assert_lent_as_described(
    base: NonNull<u8>,
    size: usize,
    lines: &[SeqPlace],
    counts: &RowCounts,
) -> usize {
    let seq = core::mem::size_of::<LentSeq<u8>>();
    let mut first = None;
    let mut offset = 0;
    let mut spans: std::vec::Vec<(core::ops::Range<usize>, core::ops::Range<usize>)> =
        std::vec::Vec::new();
    for line in lines {
        // SAFETY: the caller's contract.
        let (at, room) = unsafe { seq_rows(base, line) };
        let at = at.expect("a lent table has rows").as_ptr() as usize;
        let start = *first.get_or_insert(at);
        assert_eq!(
            at - start,
            offset,
            "the rows lie where the plan's count says"
        );
        assert_eq!(room as usize, counts.of(line), "the table holds its count");
        let span = Arena::stride_bytes(counts.of(line), line.stride as usize).expect("small");
        let place = line.seq as usize..line.seq as usize + seq;
        assert!(place.end <= size, "a sequence lies in what is described");
        for (other_place, other_rows) in &spans {
            assert!(
                place.end <= other_place.start || other_place.end <= place.start,
                "no two lines name one sequence"
            );
            assert!(
                at + span <= other_rows.start || other_rows.end <= at,
                "no two tables' rows meet"
            );
        }
        spans.push((place, at..at + span));
        offset += span;
    }
    offset
}

#[cfg(test)]
mod pinned_calls_tests {
    use super::*;
    use alloc::rc::Rc;
    use alloc::vec::Vec;

    /// A value that counts its drops in `drops`.
    struct Counted(u32, Rc<Cell<u32>>);

    impl Drop for Counted {
        fn drop(&mut self) {
            self.1.set(self.1.get() + 1);
        }
    }

    /// Calls are put in order until the room is full, a call past it handed back, and are taken
    /// in the order they were put; once all are taken the room is whole again. Turned red by a room
    /// that takes a call past `N` (`PinnedCalls::put` without its bound), counts its room wrong,
    /// takes calls out of order, or keeps its counts past the walk that took them all.
    #[test]
    fn calls_put_until_full_are_taken_in_their_order() {
        let mut calls = PinnedCalls::<u32, 3>::new();
        assert!(calls.is_empty());
        assert_eq!(calls.room_left(), 3);
        for call in 1..=3 {
            assert_eq!(calls.put(call), Ok(()));
        }
        assert_eq!(calls.room_left(), 0);
        assert_eq!(calls.put(4), Err(4), "a call past the room is handed back");
        assert_eq!(calls.len(), 3);
        let mut taken = Vec::new();
        while let Some(call) = calls.take() {
            taken.push(call);
        }
        assert_eq!(taken, [1, 2, 3]);
        assert!(calls.is_empty());
        assert_eq!(calls.room_left(), 3, "the room is whole again");
    }

    /// The first call is read where it lies until it is taken, and the call taken last leaves the
    /// room whole for the next pin, no take past it asked. Turned red by a `first` that takes the
    /// call or reads one taken, or by a `take` that empties its counts only once asked past the
    /// last call.
    #[test]
    fn a_rooms_first_call_stays_until_taken_and_the_last_taken_empties_it() {
        let mut calls = PinnedCalls::<u32, 2>::new();
        assert_eq!(calls.first(), None, "an empty room holds no first call");
        assert_eq!(calls.put(1), Ok(()));
        assert_eq!(calls.put(2), Ok(()));
        assert_eq!((calls.first(), calls.len()), (Some(&1), 2));
        assert_eq!(calls.first(), Some(&1), "read again, it is still there");
        assert_eq!(calls.take(), Some(1));
        assert_eq!((calls.first(), calls.room_left()), (Some(&2), 0));
        assert_eq!(calls.take(), Some(2));
        assert_eq!(
            (calls.first(), calls.room_left()),
            (None, 2),
            "the room is whole as the last call is taken"
        );
        assert_eq!(calls.put(3), Ok(()));
        assert_eq!(calls.take(), Some(3));
    }

    /// The calls still held when the room goes are dropped once each, and a call taken out is
    /// dropped by its taker alone; a room nothing was put in drops nothing. Turned red by a room
    /// that drops an unwritten row or a call it handed out (`PinnedCalls`'s drop past its
    /// length), or leaks the calls it holds.
    #[test]
    fn a_room_drops_the_calls_it_holds_once_and_no_unwritten_row() {
        let drops = Rc::new(Cell::new(0));
        let empty = PinnedCalls::<Counted, 4>::new();
        drop(empty);
        assert_eq!(drops.get(), 0, "CONTROL: an empty room drops nothing");
        let mut calls = PinnedCalls::<Counted, 4>::new();
        for at in 0..3 {
            assert!(calls.put(Counted(at, Rc::clone(&drops))).is_ok());
        }
        let first = calls.take().expect("the first call");
        assert_eq!(first.0, 0);
        drop(first);
        assert_eq!(drops.get(), 1, "the call taken out, by its taker");
        drop(calls);
        assert_eq!(drops.get(), 3, "the two left, once each");
    }

    /// A static table is a room too: what a pin into one puts is pushed, and a full one hands the
    /// call back.
    #[test]
    fn a_static_table_is_a_pin_room() {
        let mut table = BoundedVec::<u32, 1, Static>::new_static();
        assert_eq!(PinRoom::room_left(&table), 1);
        assert_eq!(table.put(7), Ok(()));
        assert_eq!(table.put(8), Err(8));
        assert_eq!(table.pop(), Some(7));
    }
}
