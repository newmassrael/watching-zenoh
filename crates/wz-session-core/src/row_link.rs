// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A face's link held by value in the face's own row, and the handle every other holder keeps on
//! it instead of a pointer that counts.
//!
//! The row ([`RowLink`]) is the link's one owner: the link is written into it when it is placed and
//! dropped by the row alone. A holder that reaches the link from elsewhere (the read's pump, a
//! send's wire) keeps a [`LinkRef`]: the row and the generation the row was at when the link was
//! placed, the discipline of `crate::slot_map::Handle`. The generation moves when the link
//! is retired, so a handle kept past its link resolves to nothing, and nothing is counted. A
//! retired link's bytes stay in the row until a holder that excludes every resolve drops them
//! ([`RowLink::drop_retired`]): a resolve made under one hold before the retire may still be
//! reading them under that hold.
//!
//! The generation and the place's state are one word of the face's lock kind (a `WordCell`: an
//! atomic where the faces are reached from several threads, a cell where one thread reaches them),
//! written only by a holder of the row.
//!
//! A row whose link's bytes still lie in a cell of their own keeps the generation alone, in a
//! [`RowGate`]: its handle ([`RowPlace`]) names the gate's word and where the bytes lie, and
//! resolves to them while the gate holds its generation live. The bytes are kept by the cell's
//! owner until the gate was retired and no resolve made before the retire is in use.

use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::ptr::NonNull;
#[cfg(not(feature = "model"))]
use core::sync::atomic::fence;
use core::sync::atomic::Ordering;

// The fence the model checker orders its accesses by.
#[cfg(feature = "model")]
use crate::atomic::fence;

use crate::runtime_cell::WordCell;

/// The bits of a row's word that say what its place holds; the rest is the generation.
const STATE: u64 = 0b11;
/// The place holds no link.
const EMPTY: u64 = 0b00;
/// The place holds the link of the word's generation.
const LIVE: u64 = 0b01;
/// The place holds a retired link, owed a drop.
const OWED: u64 = 0b10;
/// A placement is writing the link: no handle names this word, and no other placement may start.
const WRITING: u64 = 0b11;
/// One generation, past the state's bits.
const STEP: u64 = 0b100;

/// The word of the next generation, in `state`.
#[inline(always)]
const fn next_generation(word: u64, state: u64) -> u64 {
    (word & !STATE).wrapping_add(STEP) | state
}

/// A face's link place: the link's bytes and the word holding the generation it was placed at and
/// whether it is empty, live or owed a drop. A place owed a drop refuses the next link until it is
/// paid ([`Self::drop_retired`]).
pub struct RowLink<E, W: WordCell> {
    word: W,
    link: UnsafeCell<MaybeUninit<E>>,
}

// SAFETY: a link is reached from another thread only by a shared borrow handed by a resolve
// (`E: Sync`), and written or dropped on whichever thread holds the row (`E: Send`); the word is
// read and written on several threads only where it is an atomic (`W: Sync`).
unsafe impl<E: Send + Sync, W: WordCell + Sync> Sync for RowLink<E, W> {}

impl<E, W: WordCell> RowLink<E, W> {
    /// A place that holds no link, at the first generation.
    pub fn empty() -> Self {
        Self {
            word: W::new(EMPTY),
            link: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }

    /// Whether the place holds a link not retired.
    pub fn is_live(&self) -> bool {
        self.word.load(Ordering::Acquire) & STATE == LIVE
    }

    /// Whether the place holds a retired link that no holder has dropped yet.
    pub fn is_owed(&self) -> bool {
        self.word.load(Ordering::Acquire) & STATE == OWED
    }

    /// Write `link` into the place at a new generation and answer its handle; `Err` with the link
    /// handed back, nothing written, when the place holds one, live or owed a drop.
    pub fn place(&self, link: E) -> Result<LinkRef<E, W>, E> {
        let word = self.word.load(Ordering::Acquire);
        if word & STATE != EMPTY {
            return Err(link);
        }
        let writing = next_generation(word, WRITING);
        if self
            .word
            .compare_exchange(word, writing, Ordering::Acquire, Ordering::Acquire)
            .is_err()
        {
            return Err(link);
        }
        // SAFETY: the exchange above took the place from empty to writing, which no other
        // placement, retire or resolve takes as theirs, and an empty place holds no bytes to
        // overwrite.
        unsafe { self.link.get().cast::<E>().write(link) };
        let live = (writing & !STATE) | LIVE;
        self.word.store(live, Ordering::Release);
        Ok(LinkRef {
            row: NonNull::from(self),
            word: live,
        })
    }

    /// Write `link` into the place at a new generation, as [`Self::place`] does, and answer the
    /// generation's word in place of a handle: what a holder that reaches the row through its owner
    /// keeps, since a word names no address and the row may move after the placement
    /// ([`HeldRow::hold_word`]). `Err` with the link handed back as `Self::place` refuses it.
    pub fn place_word(&self, link: E) -> Result<u64, E> {
        self.place(link).map(|handle| handle.word)
    }

    /// Retire the live link: the generation moves, so every handle on it resolves to nothing
    /// from here on, and its bytes stay, owed a drop. `false`, nothing moved, when the place
    /// holds no live link.
    pub fn retire(&self) -> bool {
        let word = self.word.load(Ordering::Acquire);
        if word & STATE != LIVE {
            return false;
        }
        self.word
            .compare_exchange(
                word,
                next_generation(word, OWED),
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    }

    /// Drop the retired link the place is owed, and leave it empty: `true` when one was dropped,
    /// `false` when the place owed none (a live link is not dropped here: it is retired first).
    ///
    /// # Safety
    ///
    /// No borrow a resolve of this place handed out is alive, and none is made while this runs:
    /// the caller holds every hold the row's link is resolved under (the face's slot and its send
    /// place).
    pub unsafe fn drop_retired(&self) -> bool {
        let word = self.word.load(Ordering::Acquire);
        if word & STATE != OWED {
            return false;
        }
        // The word goes empty before the bytes are dropped: a drop that reaches the row again
        // finds nothing owed.
        self.word.store((word & !STATE) | EMPTY, Ordering::Release);
        // SAFETY: an owed place holds the bytes of the link retired, written by `Self::place`
        // and dropped by nothing since; the caller excludes every borrow of them.
        core::ptr::drop_in_place(self.link.get().cast::<E>());
        true
    }

    /// The link `handle` names, while the place holds it live; `None` for a handle taken from
    /// another row or at a generation the row has left.
    #[inline]
    pub fn resolve(&self, handle: &LinkRef<E, W>) -> Option<&E> {
        if !core::ptr::eq(handle.row.as_ptr(), self) {
            return None;
        }
        self.resolve_word(handle.word)
    }

    /// The link of the generation `word` names, while the place holds it live.
    #[inline(always)]
    fn resolve_word(&self, word: u64) -> Option<&E> {
        if self.word.load(Ordering::Acquire) != word {
            return None;
        }
        // SAFETY: the word is the live one a placement stored after it wrote the bytes, so they
        // are written; they are dropped only by `Self::drop_retired`, whose caller excludes this
        // borrow, or by the row's own drop, which no borrow of the row outlives.
        Some(unsafe { &*self.link.get().cast::<E>() })
    }
}

impl<E, W: WordCell> Drop for RowLink<E, W> {
    fn drop(&mut self) {
        let state = self.word.load(Ordering::Acquire) & STATE;
        if state == LIVE || state == OWED {
            // SAFETY: a live or owed place holds the bytes a placement wrote and nothing dropped,
            // and the row's drop excludes every borrow of them.
            unsafe { core::ptr::drop_in_place(self.link.get().cast::<E>()) };
        }
    }
}

/// A holder's handle on a face's link: the row it lies in and the generation it was placed at.
/// It counts nothing and keeps nothing alive; it resolves to the link while the row holds that
/// generation live.
pub struct LinkRef<E, W: WordCell> {
    row: NonNull<RowLink<E, W>>,
    word: u64,
}

impl<E, W: WordCell> Clone for LinkRef<E, W> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<E, W: WordCell> Copy for LinkRef<E, W> {}

impl<E, W: WordCell> PartialEq for LinkRef<E, W> {
    fn eq(&self, other: &Self) -> bool {
        self.row == other.row && self.word == other.word
    }
}

impl<E, W: WordCell> Eq for LinkRef<E, W> {}

impl<E, W: WordCell> core::fmt::Debug for LinkRef<E, W> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LinkRef")
            .field("row", &self.row)
            .field("word", &self.word)
            .finish()
    }
}

// SAFETY: a handle reaches the row only by a resolve, which hands out a shared borrow of the link
// (`E: Sync`) after a read of the row's word (`W: Sync`), as a shared borrow of the row does.
unsafe impl<E: Send + Sync, W: WordCell + Sync> Send for LinkRef<E, W> {}
// SAFETY: as for `Send`.
unsafe impl<E: Send + Sync, W: WordCell + Sync> Sync for LinkRef<E, W> {}

impl<E, W: WordCell> LinkRef<E, W> {
    /// Whether the handle was taken from `row`.
    pub fn of(&self, row: &RowLink<E, W>) -> bool {
        core::ptr::eq(self.row.as_ptr(), row)
    }

    /// The link the handle names, while its row holds it live; `None` once the row left the
    /// generation the handle was taken at.
    ///
    /// # Safety
    ///
    /// The row the handle was taken from still lies where it lay when the link was placed.
    #[inline]
    pub unsafe fn resolve(&self) -> Option<&E> {
        self.row.as_ref().resolve_word(self.word)
    }
}

/// A row's link reached by holders that share no lock of the row's (the senders of a session the
/// runtime's threads drive): the link's place and the count of the holds its resolves have out.
/// The count is the place's send hold: every resolve takes it before it reads the place's word and
/// keeps it while it uses the link ([`Self::hold`]), and the drop of a retired link takes it whole,
/// once no resolve has it out ([`Self::reclaim`]). A resolve never waits on it, so a send that
/// resolves again from inside another (a flush its link runs on the sender's thread) holds it twice
/// and waits for nothing.
pub struct HeldRow<E, W: WordCell> {
    row: RowLink<E, W>,
    holds: W,
}

impl<E, W: WordCell> HeldRow<E, W> {
    /// A place that holds no link, and no hold out on it.
    pub fn empty() -> Self {
        Self {
            row: RowLink::empty(),
            holds: W::new(0),
        }
    }

    /// The row's link place: where a link is placed and retired.
    pub fn row(&self) -> &RowLink<E, W> {
        &self.row
    }

    /// The link `handle` names, held until the answer is dropped; `None`, no hold kept, for a
    /// handle of another row or of a generation the row has left.
    pub fn hold(&self, handle: &LinkRef<E, W>) -> Option<RowHold<'_, E, W>> {
        self.holds.fetch_add(1, Ordering::Relaxed);
        // The hold is counted before the word is read, and a reclaim reads the count after the
        // retire wrote the word: of the two reads at least one sees the other's write, so either
        // this resolve finds the link retired or the reclaim finds the hold.
        fence(Ordering::SeqCst);
        match self.row.resolve(handle) {
            Some(link) => Some(RowHold {
                holds: &self.holds,
                link,
            }),
            None => {
                self.holds.fetch_sub(1, Ordering::Release);
                None
            }
        }
    }

    /// The link of the generation `word` names ([`RowLink::place_word`]), held until the answer is
    /// dropped, under the count [`Self::hold`] takes; `None`, no hold kept, once the row has left
    /// that generation. The word is resolved against this row, wherever it lies now.
    pub fn hold_word(&self, word: u64) -> Option<RowHold<'_, E, W>> {
        // Only a live word names written bytes: a word of an empty or a retired place would
        // otherwise match the row's while it lies in that state.
        if word & STATE != LIVE {
            return None;
        }
        self.holds.fetch_add(1, Ordering::Relaxed);
        // As in `Self::hold`: the hold is counted before the word is read.
        fence(Ordering::SeqCst);
        match self.row.resolve_word(word) {
            Some(link) => Some(RowHold {
                holds: &self.holds,
                link,
            }),
            None => {
                self.holds.fetch_sub(1, Ordering::Release);
                None
            }
        }
    }

    /// Drop the retired link the place owes, once no resolve holds it: `true` when the place owes
    /// none from here on (paid now, or owing nothing), `false` while a hold is out, which the
    /// caller asks again once the holds it waits for were let go of.
    ///
    /// # Safety
    ///
    /// The caller is the row's one placer: no other reclaim, placement or retire of this row runs
    /// while this does.
    pub unsafe fn reclaim(&self) -> bool {
        if !self.row.is_owed() {
            return true;
        }
        // The retire's word was written before the count is read (see `Self::hold`).
        fence(Ordering::SeqCst);
        if self.holds.load(Ordering::Acquire) != 0 {
            return false;
        }
        // SAFETY: no hold is out, and a resolve that takes one from here on reads the retired
        // word and lends nothing; the caller is the only one to drop or place.
        unsafe { self.row.drop_retired() }
    }
}

/// A resolve's hold of a [`HeldRow`]: the link, lent while the hold is kept, and the hold let go
/// of when this is dropped.
pub struct RowHold<'a, E, W: WordCell> {
    holds: &'a W,
    link: &'a E,
}

impl<E, W: WordCell> core::ops::Deref for RowHold<'_, E, W> {
    type Target = E;

    #[inline]
    fn deref(&self) -> &E {
        self.link
    }
}

impl<E, W: WordCell> Drop for RowHold<'_, E, W> {
    fn drop(&mut self) {
        self.holds.fetch_sub(1, Ordering::Release);
    }
}

/// A row's gate on a link whose bytes lie apart from the row, in a cell their owner keeps: the
/// generation the link was placed at and whether it is live, as one word of the face's lock kind.
/// A handle on the gate ([`RowPlace`]) resolves to the link while the gate holds the handle's
/// generation live and to nothing after, so a holder kept past the link reads no byte of it. The
/// gate is placed and retired by its row's one placer.
pub struct RowGate<W: WordCell> {
    word: W,
}

impl<W: WordCell> RowGate<W> {
    /// A gate that holds no link, at the first generation.
    pub fn empty() -> Self {
        Self {
            word: W::new(EMPTY),
        }
    }

    /// Whether the gate holds a link not retired.
    pub fn is_live(&self) -> bool {
        self.word.load(Ordering::Acquire) & STATE == LIVE
    }

    /// Whether the last link placed was retired and none was placed since: `false` of a gate no
    /// link was ever placed on.
    pub fn link_went(&self) -> bool {
        self.word.load(Ordering::Acquire) & STATE == OWED
    }

    /// The gate's generation: it moves at each placement and at each retire, so two reads that
    /// answer the same generation found the same link live, or no link, both times. What a holder
    /// of no handle keeps to tell, later, whether the link it saw is the one the gate holds.
    pub fn generation(&self) -> u64 {
        self.word.load(Ordering::Acquire) / STEP
    }

    /// Hold `link` at a new generation and answer its handle. A link the gate still held live is
    /// retired by the placement: every handle on it resolves to nothing from here on.
    ///
    /// # Safety
    ///
    /// The gate stays where it lies while any copy of the answer is held, and `link` is valid for
    /// shared reads until the gate is retired ([`Self::retire`], or the next placement). Its
    /// bytes are let go of only after that retire, by a holder that excludes every use of a borrow
    /// a resolve handed out before it (the face's read slot and its send place). A value that
    /// holds both the gate and a copy of the answer is `!Unpin` (`PhantomPinned`): a `&mut` of
    /// it, its drop's among them, would otherwise take the gate's word from every copy.
    pub unsafe fn place<D: ?Sized>(&self, link: NonNull<D>) -> RowPlace<D, W> {
        let live = next_generation(self.word.load(Ordering::Acquire), LIVE);
        self.word.store(live, Ordering::Release);
        RowPlace {
            word: NonNull::from(&self.word),
            at: live,
            link,
        }
    }

    /// Retire the live link: the generation moves, so every handle on it resolves to nothing from
    /// here on. `false`, nothing moved, when the gate holds no live link.
    pub fn retire(&self) -> bool {
        let word = self.word.load(Ordering::Acquire);
        if word & STATE != LIVE {
            return false;
        }
        self.word
            .store(next_generation(word, OWED), Ordering::Release);
        true
    }
}

/// The gates of one session's links, in a table whose gates lie where they are for as long as the
/// table does (the per-session gate table, ruling g2): a link takes a gate no link holds live when
/// it is made, and the gate's generation moves when the link is retired, so a [`RowPlace`] kept
/// past its link reads a word that is still the table's and answers that the link is gone.
///
/// This is the contract every place on a gate of the table keeps, and the reason the gates lie in a
/// table of their own and not beside what the link's places live in: no gate is dropped, moved or
/// written whole while the table lives, so no drop of a holder takes a gate by a unique borrow while
/// a place on it is read, and a gate's word only moves forward, never written back to its first
/// generation, so a gate taken again by the next link is placed at a generation no older place
/// names. A gate in a record that is let go of and built again (a face's) would restart its
/// generation at the rebuild, and an old place would then resolve the new link. The table is for
/// gates whose holder can be rebuilt while places on them outlive it, and for no other: a gate in
/// a row built once for the session that goes with it (the direct form's face row, `FaceGate`)
/// has no place that outlives it, so a table's generation buys it nothing.
pub struct GateTable<W: WordCell> {
    /// Where the gates lie; `None` for a table of no gate, which is then all zero bytes and is
    /// written with the zeroed words beside it in the state of a form that takes no gate of it.
    gates: Option<NonNull<RowGate<W>>>,
    len: usize,
}

impl<W: WordCell> GateTable<W> {
    /// A table of no gate: one that gates no link, as a build none of whose links takes a gate of
    /// it lays out.
    pub const EMPTY: Self = Self {
        gates: None,
        len: 0,
    };

    /// The table of the `len` gates at `gates`.
    ///
    /// # Safety
    ///
    /// The `len` gates at `gates` are written whole, lie where they lie and are written by nothing
    /// but the table and the places it hands out for as long as the table or any place it handed
    /// out is held: they are never dropped, moved or written whole again in that time.
    pub const unsafe fn over(gates: NonNull<RowGate<W>>, len: usize) -> Self {
        Self {
            gates: Some(gates),
            len,
        }
    }

    /// The table over `rows`, a table the session's arena lent, each of whose rows is made a gate
    /// that holds no link. The arena keeps the rows where it lent them for as long as the session,
    /// and owns them: the lent table's handle is let go of here and its rows are the table's.
    ///
    /// # Safety
    ///
    /// As [`Self::over`]'s, for the rows `rows` lends: the session that lent them keeps them, and
    /// lets them go only with the table and every place it handed out.
    pub unsafe fn of_lent<const N: usize>(
        mut rows: crate::bounded::BoundedVec<RowGate<W>, N, crate::bounded::Lent>,
    ) -> Self {
        while rows.push(RowGate::empty()).is_ok() {}
        let len = rows.len();
        let gates = NonNull::new(rows.as_mut_ptr());
        // The lent table's handle owns no memory and its rows owe no drop: letting it go without
        // its drop leaves the gates where the arena lent them, the table's from here on.
        core::mem::forget(rows);
        Self { gates, len }
    }

    /// How many gates the table holds: as many links at once as it can gate.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Whether the table holds no gate at all.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The gates, where they lie.
    fn gates(&self) -> &[RowGate<W>] {
        let Some(gates) = self.gates else {
            return &[];
        };
        // SAFETY: the table's contract (`Self::over`): `len` gates written whole lie at `gates`,
        // reached through shared references alone.
        unsafe { core::slice::from_raw_parts(gates.as_ptr().cast_const(), self.len) }
    }

    /// How many gates hold a live link now.
    pub fn live(&self) -> usize {
        self.gates().iter().filter(|gate| gate.is_live()).count()
    }

    /// Take a gate that holds no live link and place `link` on it at the gate's next generation:
    /// the handle every holder of the link keeps. `None` when every gate holds a live link. The gate
    /// is claimed by one exchange of its word, so two placers never take one gate.
    ///
    /// # Safety
    ///
    /// `link` is valid for shared reads until the gate is retired ([`RowPlace::retire`]). Its
    /// bytes are let go of only after that retire, by a holder that excludes every use of a borrow
    /// a resolve handed out before it.
    pub unsafe fn place<D: ?Sized>(&self, link: NonNull<D>) -> Option<RowPlace<D, W>> {
        self.gates().iter().find_map(|gate| {
            let word = gate.word.load(Ordering::Acquire);
            if word & STATE == LIVE || word & STATE == WRITING {
                return None;
            }
            let live = next_generation(word, LIVE);
            gate.word
                .compare_exchange(word, live, Ordering::AcqRel, Ordering::Acquire)
                .ok()
                .map(|_| RowPlace {
                    word: NonNull::from(&gate.word),
                    at: live,
                    link,
                })
        })
    }
}

/// The gates of a [`GateTable`] in an allocation of the heap, for a session whose tables take their
/// memory on use: allocated once at the session's open, never moved, and given back only when this
/// owner goes, which its session keeps after every holder of a place on them.
#[cfg(feature = "alloc")]
pub struct HeapGates<W: WordCell> {
    gates: NonNull<RowGate<W>>,
    len: usize,
}

#[cfg(feature = "alloc")]
impl<W: WordCell> HeapGates<W> {
    /// `len` gates that hold no link, in an allocation of their own. `None`, nothing kept, when
    /// the heap has no room for them.
    pub fn try_new(len: usize) -> Option<Self> {
        let mut gates: alloc::vec::Vec<RowGate<W>> = alloc::vec::Vec::new();
        gates.try_reserve_exact(len).ok()?;
        gates.extend((0..len).map(|_| RowGate::empty()));
        let gates = alloc::boxed::Box::into_raw(gates.into_boxed_slice());
        // SAFETY: `Box::into_raw` never answers null.
        let at = unsafe { NonNull::new_unchecked(gates) };
        Some(Self {
            gates: at.cast::<RowGate<W>>(),
            len,
        })
    }

    /// The table of the gates.
    ///
    /// # Safety
    ///
    /// The table and every place it hands out are let go of before this owner is.
    pub unsafe fn table(&self) -> GateTable<W> {
        // SAFETY: the gates are written whole and lie in the allocation this owner keeps, reached
        // through the table alone; the caller lets the table and its places go before it.
        unsafe { GateTable::over(self.gates, self.len) }
    }
}

#[cfg(feature = "alloc")]
impl<W: WordCell> Drop for HeapGates<W> {
    fn drop(&mut self) {
        let slice = core::ptr::slice_from_raw_parts_mut(self.gates.as_ptr(), self.len);
        // SAFETY: the allocation was made by `Box::into_raw` of a boxed slice of `len` gates, and
        // nothing reaches it once its owner goes (`Self::table`).
        drop(unsafe { alloc::boxed::Box::from_raw(slice) });
    }
}

// SAFETY: the table hands out places on its gates and reads their words, as a shared reference
// to the gates would: it is `Send` and `Sync` where the gates are `Sync`.
unsafe impl<W: WordCell + Sync> Send for GateTable<W> {}
// SAFETY: as `Send`.
unsafe impl<W: WordCell + Sync> Sync for GateTable<W> {}

/// A holder's handle on the link a [`RowGate`] holds, read as `D`: the gate's word, the generation
/// the link was placed at and where its bytes lie. It counts nothing and keeps nothing alive; it
/// resolves to the link while the gate holds that generation live.
pub struct RowPlace<D: ?Sized, W: WordCell> {
    word: NonNull<W>,
    at: u64,
    link: NonNull<D>,
}

impl<D: ?Sized, W: WordCell> RowPlace<D, W> {
    /// The link the handle names, while its gate holds the generation the handle was taken at;
    /// `None` once the gate left it. A stale handle reads the gate's word alone, never the bytes.
    #[inline]
    pub fn resolve(&self) -> Option<&D> {
        // SAFETY: the gate lies where it lay when the handle was taken (`RowGate::place`).
        let word = unsafe { self.word.as_ref() };
        if word.load(Ordering::Acquire) != self.at {
            return None;
        }
        // SAFETY: the generation is live, so the bytes are not let go of yet, and they are let go
        // of only by a holder that excludes the use of this borrow (`RowGate::place`).
        Some(unsafe { self.link.as_ref() })
    }

    /// Retire the link the handle names, while its gate still holds it live: every handle on it
    /// resolves to nothing from here on. `false`, nothing moved, once the gate left the handle's
    /// generation (retired already, or placed with the next link). Made by the row's one placer,
    /// as a placement is.
    pub fn retire(&self) -> bool {
        // SAFETY: as in `Self::resolve`.
        let word = unsafe { self.word.as_ref() };
        word.compare_exchange(
            self.at,
            next_generation(self.at, OWED),
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_ok()
    }

    /// Whether the handle was taken from `gate`.
    pub fn of(&self, gate: &RowGate<W>) -> bool {
        core::ptr::eq(self.word.as_ptr(), &gate.word)
    }
}

impl<D: ?Sized, W: WordCell> Clone for RowPlace<D, W> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<D: ?Sized, W: WordCell> Copy for RowPlace<D, W> {}

impl<D: ?Sized, W: WordCell> PartialEq for RowPlace<D, W> {
    fn eq(&self, other: &Self) -> bool {
        self.word == other.word && self.at == other.at
    }
}

impl<D: ?Sized, W: WordCell> Eq for RowPlace<D, W> {}

impl<D: ?Sized, W: WordCell> core::fmt::Debug for RowPlace<D, W> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("RowPlace")
            .field("word", &self.word)
            .field("at", &self.at)
            .finish()
    }
}

// SAFETY: a handle reaches its gate's word by a load (`W: Sync`) and hands out a shared borrow of
// the link (`D: Sync`), as a shared borrow of the gate and the link would.
unsafe impl<D: ?Sized + Send + Sync, W: WordCell + Sync> Send for RowPlace<D, W> {}
// SAFETY: as for `Send`.
unsafe impl<D: ?Sized + Send + Sync, W: WordCell + Sync> Sync for RowPlace<D, W> {}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    #[cfg(target_has_atomic = "64")]
    use core::sync::atomic::AtomicU64;

    /// A link that counts its drops.
    #[derive(Debug)]
    struct Counted<'a> {
        name: u32,
        drops: &'a Cell<u32>,
    }

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.drops.set(self.drops.get().saturating_add(1));
        }
    }

    fn counted(name: u32, drops: &Cell<u32>) -> Counted<'_> {
        Counted { name, drops }
    }

    /// A placed link is resolved by its handle; once it is retired the same handle resolves to
    /// nothing, and so does a handle of the next link's row taken before it.
    #[test]
    fn a_stale_handle_resolves_to_nothing() {
        let drops = Cell::new(0);
        let row: RowLink<Counted<'_>, Cell<u64>> = RowLink::empty();
        let first = row
            .place(counted(1, &drops))
            .expect("an empty row takes a link");
        assert_eq!(row.resolve(&first).map(|link| link.name), Some(1));
        // SAFETY: the row lies where it lay for the whole test.
        assert_eq!(unsafe { first.resolve() }.map(|link| link.name), Some(1));

        assert!(row.retire());
        assert!(row.resolve(&first).is_none());
        // SAFETY: as above.
        assert!(unsafe { first.resolve() }.is_none());
        assert!(
            !row.retire(),
            "a place holding no live link retires nothing"
        );

        // SAFETY: no borrow of the row's link is alive.
        assert!(unsafe { row.drop_retired() });
        let second = row
            .place(counted(2, &drops))
            .expect("a paid row takes the next");
        assert!(
            row.resolve(&first).is_none(),
            "the old generation names nothing"
        );
        assert_eq!(row.resolve(&second).map(|link| link.name), Some(2));
        assert_ne!(first, second);

        let other: RowLink<Counted<'_>, Cell<u64>> = RowLink::empty();
        assert!(other.resolve(&second).is_none(), "a handle of another row");
        assert!(second.of(&row) && !second.of(&other));
    }

    /// A retired link is dropped once, by `drop_retired`, and not by the retire; a second
    /// `drop_retired` and the row's own drop drop nothing more.
    #[test]
    fn a_retired_link_is_dropped_once_by_drop_retired() {
        let drops = Cell::new(0);
        {
            let row: RowLink<Counted<'_>, Cell<u64>> = RowLink::empty();
            // SAFETY: no link was placed, so no borrow of one is alive.
            assert!(
                !unsafe { row.drop_retired() },
                "an empty place owes nothing"
            );
            let link = row
                .place(counted(1, &drops))
                .expect("an empty row takes a link");
            // SAFETY: as above; the place holds a live link, which is not dropped here.
            assert!(!unsafe { row.drop_retired() });
            assert_eq!(drops.get(), 0);
            assert!(row.is_live());

            assert!(row.retire());
            assert!(row.is_owed() && !row.is_live());
            assert_eq!(drops.get(), 0, "the retire leaves the bytes");

            // SAFETY: no borrow of the row's link is alive.
            assert!(unsafe { row.drop_retired() });
            assert_eq!(drops.get(), 1);
            assert!(!row.is_owed() && !row.is_live());
            // SAFETY: as above.
            assert!(!unsafe { row.drop_retired() });
            assert!(row.resolve(&link).is_none());
        }
        assert_eq!(drops.get(), 1, "the row's drop finds nothing to drop");
    }

    /// A place owed a drop refuses the next link and hands it back unplaced; the row's own drop
    /// drops the owed link and a live one alike.
    #[test]
    fn a_place_owed_a_drop_refuses_the_next() {
        let drops = Cell::new(0);
        {
            let row: RowLink<Counted<'_>, Cell<u64>> = RowLink::empty();
            let _first = row
                .place(counted(1, &drops))
                .expect("an empty row takes a link");
            let refused = row
                .place(counted(2, &drops))
                .expect_err("a live place refuses the next");
            assert_eq!(refused.name, 2);
            drop(refused);
            assert_eq!(drops.get(), 1);

            assert!(row.retire());
            let refused = row
                .place(counted(3, &drops))
                .expect_err("an owed place refuses the next");
            assert_eq!(refused.name, 3);
            drop(refused);
            assert_eq!(drops.get(), 2);
            assert!(row.is_owed(), "the refusal leaves the owed link in place");
        }
        assert_eq!(drops.get(), 3, "the row's drop drops the owed link");

        let live_drops = Cell::new(0);
        {
            let row: RowLink<Counted<'_>, Cell<u64>> = RowLink::empty();
            let _live = row
                .place(counted(4, &live_drops))
                .expect("an empty row takes a link");
        }
        assert_eq!(live_drops.get(), 1, "the row's drop drops a live link");
    }

    /// The word of the faces reached from several threads keeps the same rule.
    #[cfg(target_has_atomic = "64")]
    #[test]
    fn a_row_of_an_atomic_word_keeps_the_same_generations() {
        let drops = Cell::new(0);
        let row: RowLink<Counted<'_>, AtomicU64> = RowLink::empty();
        let first = row
            .place(counted(1, &drops))
            .expect("an empty row takes a link");
        assert!(row.retire());
        assert!(row.resolve(&first).is_none());
        // SAFETY: no borrow of the row's link is alive.
        assert!(unsafe { row.drop_retired() });
        let second = row
            .place(counted(2, &drops))
            .expect("a paid row takes the next");
        assert_eq!(row.resolve(&second).map(|link| link.name), Some(2));
        assert_eq!(drops.get(), 1);
    }

    /// A resolve's hold keeps a retired link's bytes until it is let go of: a reclaim made while
    /// a hold is out drops nothing and says so, a resolve made after the retire keeps no hold, and
    /// the reclaim made once the last hold went drops the link, once. Turned red by a reclaim that
    /// drops under a hold, by a hold its drop does not let go of, or by a stale resolve that keeps
    /// one.
    #[test]
    fn a_reclaim_waits_for_every_hold_a_resolve_took() {
        let drops = Cell::new(0);
        let row: HeldRow<Counted<'_>, Cell<u64>> = HeldRow::empty();
        let handle = row
            .row()
            .place(counted(1, &drops))
            .expect("an empty row takes a link");
        let sender = row.hold(&handle).expect("a live link resolves");
        let nested = row
            .hold(&handle)
            .expect("a hold taken inside another waits for nothing");

        assert!(row.row().retire());
        assert!(
            row.hold(&handle).is_none(),
            "a resolve after the retire lends nothing"
        );
        // SAFETY: this test is the row's one placer.
        assert!(!unsafe { row.reclaim() }, "two holds are out");
        assert_eq!(sender.name, 1, "the held link is whole");
        assert_eq!(drops.get(), 0);

        drop(nested);
        // SAFETY: as above.
        assert!(!unsafe { row.reclaim() }, "one hold is out");
        assert_eq!(drops.get(), 0);

        drop(sender);
        // SAFETY: as above.
        assert!(unsafe { row.reclaim() }, "no hold is out");
        assert_eq!(drops.get(), 1);
        // SAFETY: as above.
        assert!(unsafe { row.reclaim() }, "a paid place owes nothing");
        assert_eq!(drops.get(), 1);

        let next = row
            .row()
            .place(counted(2, &drops))
            .expect("a paid row takes the next");
        assert!(
            row.hold(&handle).is_none(),
            "the old generation names nothing"
        );
        assert_eq!(row.hold(&next).map(|link| link.name), Some(2));
    }

    /// A word kept from a placement resolves while its generation is live and to nothing once the
    /// link is retired, keeping no hold either way, and the next placement's word is another.
    /// Turned red by a stale word that resolves, or by a refused resolve that keeps its hold (the
    /// reclaim would then find one out).
    #[test]
    fn a_stale_word_resolves_to_nothing() {
        let drops = Cell::new(0);
        let row: HeldRow<Counted<'_>, Cell<u64>> = HeldRow::empty();
        let first = row
            .row()
            .place_word(counted(1, &drops))
            .expect("an empty row takes a link");
        assert_eq!(row.hold_word(first).map(|link| link.name), Some(1));

        assert!(row.row().retire());
        assert!(row.hold_word(first).is_none(), "a retired generation");
        // SAFETY: this test is the row's one placer.
        assert!(unsafe { row.reclaim() }, "the refused resolve kept no hold");
        assert_eq!(drops.get(), 1);

        let second = row
            .row()
            .place_word(counted(2, &drops))
            .expect("a paid row takes the next");
        assert_ne!(first, second);
        assert!(
            row.hold_word(first).is_none(),
            "the old generation names nothing"
        );
        assert_eq!(row.hold_word(second).map(|link| link.name), Some(2));
        let refused = row
            .row()
            .place_word(counted(3, &drops))
            .expect_err("a live place refuses the next");
        assert_eq!(refused.name, 3);
    }

    /// A word that names no live link resolves to nothing, whatever state the row's word is in:
    /// the empty row's own word, and the word of a link retired and not yet reclaimed. Turned red by
    /// a word resolved by its equality with the row's alone, which lends the bytes of an empty
    /// place.
    #[test]
    fn a_word_of_no_live_link_resolves_to_nothing() {
        let drops = Cell::new(0);
        let row: HeldRow<Counted<'_>, Cell<u64>> = HeldRow::empty();
        assert!(row.hold_word(EMPTY).is_none(), "the empty row's own word");
        let live = row
            .row()
            .place_word(counted(1, &drops))
            .expect("an empty row takes a link");
        assert!(row.row().retire());
        let owed = next_generation(live, OWED);
        assert!(row.hold_word(owed).is_none(), "the retired row's own word");
        // SAFETY: this test is the row's one placer.
        assert!(unsafe { row.reclaim() }, "no hold was kept");
        assert!(
            row.hold_word(next_generation(live, EMPTY)).is_none(),
            "the paid row's own word"
        );
    }

    /// A word names a generation and no address: the row moved after its link was placed still
    /// resolves the word to that link, and holds it until the answer is dropped. Turned red by a
    /// word resolved against the place the row lay in when the link was placed.
    #[test]
    fn a_word_survives_the_row_being_moved_before_the_hold() {
        let drops = Cell::new(0);
        let row: HeldRow<Counted<'_>, Cell<u64>> = HeldRow::empty();
        let word = row
            .row()
            .place_word(counted(1, &drops))
            .expect("an empty row takes a link");
        let moved = [row];
        let held = moved[0]
            .hold_word(word)
            .expect("the moved row holds the word's link");
        assert_eq!(held.name, 1);
        assert!(moved[0].row().retire());
        // SAFETY: this test is the row's one placer.
        assert!(!unsafe { moved[0].reclaim() }, "the hold is out");
        drop(held);
        // SAFETY: as above.
        assert!(unsafe { moved[0].reclaim() });
        assert_eq!(drops.get(), 1);
    }

    /// A link read as a trait object of it.
    trait Named {
        fn name(&self) -> u32;
    }

    impl Named for Counted<'_> {
        fn name(&self) -> u32 {
            self.name
        }
    }

    /// A gate's generation moves at each placement and at each retire, and nowhere else: a read
    /// between two of them answers what the first answered, and a link placed again is at another
    /// generation than the one before it. The CONTROL is the gate read twice with nothing placed or
    /// retired between. Turned red by a generation read off the state's bits, which the second
    /// placement sets as the first did.
    #[test]
    fn a_gates_generation_moves_at_each_placement_and_retire() {
        let drops = Cell::new(0);
        let link = counted(1, &drops);
        let gate: RowGate<Cell<u64>> = RowGate::empty();
        let empty = gate.generation();
        assert_eq!(gate.generation(), empty, "CONTROL: nothing moved it");
        // SAFETY: the gate and the link lie where they lie for the whole test.
        assert!(!gate.link_went(), "no link was placed on it yet");
        let _place = unsafe { gate.place(NonNull::from(&link)) };
        assert!(!gate.link_went(), "the link is live");
        let live = gate.generation();
        assert_ne!(live, empty, "a placement moves it");
        assert!(gate.retire());
        let retired = gate.generation();
        assert_ne!(retired, live, "a retire moves it");
        assert!(!gate.retire());
        assert_eq!(
            gate.generation(),
            retired,
            "a retire of no live link moves nothing"
        );
        // SAFETY: as above.
        assert!(gate.link_went(), "the link was retired, none placed since");
        let _again = unsafe { gate.place(NonNull::from(&link)) };
        assert!(!gate.link_went(), "the next link is live");
        assert_ne!(gate.generation(), live, "the next link's is another");
    }

    /// A gate's handle resolves to the link while the gate holds its generation, and to nothing
    /// once it was retired or the gate placed the next link, whose handle is another. Turned red
    /// by a resolve that does not compare the whole word, or a retire or placement that leaves the
    /// generation where it was.
    #[test]
    fn a_stale_gate_handle_resolves_to_nothing() {
        let drops = Cell::new(0);
        let first_link = counted(1, &drops);
        let next_link = counted(2, &drops);
        let gate: RowGate<Cell<u64>> = RowGate::empty();
        assert!(!gate.is_live());
        // SAFETY: the gate and both links lie where they lie for the whole test.
        let first = unsafe { gate.place(NonNull::from(&first_link)) };
        assert!(gate.is_live() && first.of(&gate));
        assert_eq!(first.resolve().map(|link| link.name), Some(1));

        assert!(gate.retire());
        assert!(
            first.resolve().is_none(),
            "a retired link resolves to nothing"
        );
        assert!(!gate.retire(), "a gate with no live link retires nothing");

        // SAFETY: as above.
        let next = unsafe { gate.place(NonNull::from(&next_link)) };
        assert!(
            first.resolve().is_none(),
            "the old generation names nothing"
        );
        assert_eq!(next.resolve().map(|link| link.name), Some(2));
        assert_ne!(first, next);

        // SAFETY: as above.
        let third = unsafe { gate.place(NonNull::from(&first_link)) };
        assert!(
            next.resolve().is_none(),
            "a placement over a live link retires it"
        );
        assert_eq!(third.resolve().map(|link| link.name), Some(1));
        assert_eq!(drops.get(), 0, "the gate drops no link");
    }

    /// A table's gate is taken by one link at a time: a full table refuses the next link, a place
    /// resolved after its link went answers that it is gone, and a gate the next link takes again
    /// does not resolve an old place, whose generation it left. Turned red by a table that takes a
    /// live gate, a retire that leaves the generation where it was, or a placement that writes a
    /// gate back to its first generation.
    /// The table of no gate gates no link and is all zero bytes, so a form that takes no gate of
    /// it writes it with the zeroed words beside it. Turned red by an empty table that names a
    /// place, or by a placement on it that answers a gate.
    #[test]
    fn the_empty_gate_table_is_zero_bytes_and_gates_no_link() {
        let table = GateTable::<Cell<u64>>::EMPTY;
        // SAFETY: `GateTable` is plain data; its bytes are read, not its gates.
        let bytes: [u8; core::mem::size_of::<GateTable<Cell<u64>>>()] =
            unsafe { core::mem::transmute(GateTable::<Cell<u64>>::EMPTY) };
        assert!(bytes.iter().all(|byte| *byte == 0), "all zero bytes");
        assert_eq!((table.len(), table.live()), (0, 0));
        let drops = Cell::new(0);
        let link = counted(1, &drops);
        // SAFETY: the link lies here for the whole test.
        assert!(
            unsafe { table.place(NonNull::from(&link)) }.is_none(),
            "no gate to take"
        );
    }

    #[test]
    fn a_gate_table_takes_a_gate_once_and_answers_a_stale_place_gone() {
        let drops = Cell::new(0);
        let first_link = counted(1, &drops);
        let next_link = counted(2, &drops);
        let gates: [RowGate<Cell<u64>>; 2] = [RowGate::empty(), RowGate::empty()];
        // SAFETY: the gates lie here, written by the table alone, for the whole test.
        let table =
            unsafe { GateTable::over(NonNull::from(&gates).cast::<RowGate<Cell<u64>>>(), 2) };
        assert_eq!((table.len(), table.live()), (2, 0));
        // SAFETY: the table and the links lie where they lie for the whole test.
        let first = unsafe { table.place(NonNull::from(&first_link)) }.expect("a gate is free");
        // SAFETY: as above.
        let second = unsafe { table.place(NonNull::from(&next_link)) }.expect("a gate is free");
        assert!(
            !first.of(&gates[1]) || !second.of(&gates[1]),
            "two gates, one each"
        );
        assert_eq!(table.live(), 2);
        // SAFETY: as above.
        assert!(
            unsafe { table.place(NonNull::from(&first_link)) }.is_none(),
            "every gate holds a live link"
        );

        assert!(first.retire());
        assert!(
            first.resolve().is_none(),
            "the link went: its place answers gone"
        );
        // SAFETY: as above.
        let again = unsafe { table.place(NonNull::from(&next_link)) }.expect("the retired gate");
        assert!(
            again.of(&gates[0]) == first.of(&gates[0]),
            "the retired gate is taken again"
        );
        assert!(
            first.resolve().is_none(),
            "the gate taken again does not resolve the old place"
        );
        assert!(
            !first.retire(),
            "the old place retires nothing of the new link"
        );
        assert_eq!(again.resolve().map(|link| link.name), Some(2));
        assert_eq!(second.resolve().map(|link| link.name), Some(2));
        assert_eq!(drops.get(), 0, "the table drops no link");
    }

    /// The heap's gates make a table of as many gates, each holding no link, and are given back
    /// with their owner. Turned red by an owner that makes fewer gates than asked, or gates that
    /// hold a link at first.
    #[cfg(feature = "alloc")]
    #[test]
    fn the_heaps_gates_make_a_table_of_gates_holding_no_link() {
        let drops = Cell::new(0);
        let link = counted(4, &drops);
        let owner = HeapGates::<Cell<u64>>::try_new(3).expect("the heap has room");
        // SAFETY: the table and its places are let go of before the owner, at the test's end.
        let table = unsafe { owner.table() };
        assert_eq!((table.len(), table.live()), (3, 0));
        // SAFETY: the link lies here for the whole test.
        let place = unsafe { table.place(NonNull::from(&link)) }.expect("a gate is free");
        assert_eq!(place.resolve().map(|link| link.name), Some(4));
        assert_eq!(table.live(), 1);
        assert!(place.retire());
        drop(owner);
        assert_eq!(drops.get(), 0);
    }

    /// A handle retires the link it names and no other: after the gate placed the next link, the
    /// old handle's retire moves nothing and the next link stays live. Turned red by a retire that
    /// moves the gate whatever generation it holds.
    #[test]
    fn a_handle_retires_its_own_generation_alone() {
        let drops = Cell::new(0);
        let first_link = counted(1, &drops);
        let next_link = counted(2, &drops);
        let gate: RowGate<Cell<u64>> = RowGate::empty();
        // SAFETY: the gate and both links lie where they lie for the whole test.
        let first = unsafe { gate.place(NonNull::from(&first_link)) };
        // SAFETY: as above.
        let next = unsafe { gate.place(NonNull::from(&next_link)) };
        assert!(
            !first.retire(),
            "the gate left the first handle's generation"
        );
        assert_eq!(next.resolve().map(|link| link.name), Some(2));
        assert!(next.retire());
        assert!(next.resolve().is_none() && !gate.is_live());
        assert!(!next.retire(), "a retired handle retires nothing more");
    }

    /// A handle that reads the link as a trait object resolves as one of its own type does, and a
    /// handle of another gate is told apart.
    #[test]
    fn a_gate_handle_reads_the_link_as_a_trait_object() {
        let drops = Cell::new(0);
        let link = counted(7, &drops);
        let gate: RowGate<Cell<u64>> = RowGate::empty();
        let other: RowGate<Cell<u64>> = RowGate::empty();
        let named: NonNull<dyn Named + '_> = NonNull::from(&link);
        // SAFETY: the gate and the link lie where they lie for the whole test.
        let place = unsafe { gate.place(named) };
        assert_eq!(place.resolve().map(|link| link.name()), Some(7));
        assert!(place.of(&gate) && !place.of(&other));
        assert!(gate.retire());
        assert!(place.resolve().is_none());
    }

    /// A stale handle resolved once its link's bytes are gone reads the gate alone. Turned red by a
    /// resolve that reads the link before it compares the generation (a read of the freed box,
    /// which a run under Miri reports), or by a retire that leaves the generation where it was.
    #[test]
    fn a_handle_of_a_link_whose_bytes_are_gone_reads_the_gate_alone() {
        let gate: RowGate<Cell<u64>> = RowGate::empty();
        let bytes = std::boxed::Box::new(41u32);
        // SAFETY: the gate lies here for the whole test; the box is let go of below, after the
        // retire, from when no resolve of the handle reaches it.
        let link = unsafe { gate.place(NonNull::from(&*bytes)) };
        assert_eq!(link.resolve().copied(), Some(41));
        assert!(gate.retire());
        assert!(link.resolve().is_none(), "retired, its bytes still there");
        drop(bytes);
        assert!(link.resolve().is_none(), "retired, its bytes gone");
    }

    /// The order a face's link is let go of beside a sender that holds its send place, in every
    /// schedule and every store each step may read that the model checker searches.
    #[cfg(feature = "model")]
    mod schedules {
        use super::*;
        use std::boxed::Box;
        use std::sync::atomic::AtomicUsize as Seen;
        use std::sync::Arc;
        use wz_host_sync::atomic::AtomicU64;
        use wz_host_sync::model::{check, scope, switch_point};
        use wz_host_sync::Mutex;

        /// What a link's bytes hold once they are let go of, which no resolve may answer.
        const GONE: u32 = 0;

        /// The gate is retired, then the place tried: free, the bytes are let go of at once; held,
        /// they are owed until the sender lets go of the place. A sender inside its place finds the
        /// link whole or gone at each resolve, never its bytes let go of, and gone for good once it
        /// found it so. The CONTROLs are that a search paid at once, owed the pay, and retired the
        /// gate between a sender's two resolves. Turned red by a pay that does not take the place,
        /// a retire with no order before it, or a resolve that answers the link of a retired gate.
        #[test]
        fn a_sender_that_holds_the_place_across_the_retire_finds_the_link_gone() {
            let seen = Arc::new([Seen::new(0), Seen::new(0), Seen::new(0)]);
            let counted = Arc::clone(&seen);
            check(move || {
                let gate: RowGate<AtomicU64> = RowGate::empty();
                let place = Mutex::new(Box::new(41u32));
                // SAFETY: the gate lies here for the whole run; the bytes lie in the box the place
                // holds, written below only after the retire and with the place held.
                let link = unsafe { gate.place(NonNull::from(&**place.lock())) };
                scope(|threads| {
                    let sender = threads.spawn(|| {
                        let _held = place.lock();
                        let before = link.resolve().copied();
                        switch_point();
                        (before, link.resolve().copied())
                    });
                    assert!(gate.retire());
                    let paid = place.try_lock().map(|mut bytes| **bytes = GONE).is_some();
                    counted[usize::from(paid)].fetch_add(1, Ordering::Relaxed);
                    match sender.join() {
                        (Some(41), None) => {
                            counted[2].fetch_add(1, Ordering::Relaxed);
                        }
                        (Some(41), Some(41)) | (None, None) => {}
                        found => panic!("a sender found {found:?}"),
                    }
                });
                **place.lock() = GONE;
                assert!(link.resolve().is_none(), "a stale handle finds nothing");
            });
            assert!(
                seen.iter().all(|runs| runs.load(Ordering::Relaxed) > 0),
                "CONTROL: {seen:?}"
            );
        }
    }
}
