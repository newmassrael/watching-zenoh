// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The changes of the session's declarations an operation decided under its take, where the faces
//! share the session's send lock (`wz_send_lock`), kept until they are written once that take is
//! let go of, as zenoh-pico registers a declaration under its session's lock and sends it after
//! (`vendor/zenoh-pico/src/net/primitives.c` @
//! `z_result_t res = _z_send_declare(_Z_RC_IN_VAL(zn), &n_msg);`). A wait for a link's room is then
//! made with nothing of the session held (`Session::write_kept`).
//!
//! Each change is copied once, its texts into the keep's own text (`super::copied`), and owed to
//! the faces its decision told it. A face is written what it is owed in the order the changes were
//! kept, by whichever operation writes it, so no change reaches a face before one kept ahead of it
//! there. A retraction of a declaration still owed to a face takes that declaration back there and
//! is owed nothing itself: a peer told neither holds what a peer told both does. A change the keep
//! has no room for is answered as such, never dropped unsaid. The keep lies under the session's
//! send lock, which each decision of the form takes before the session's lock and each write after
//! a take holds, so no two of them read it at once.

use core::mem::MaybeUninit;

use wz_session_control::{Change, Texts};
use wz_session_core::caps;
use wz_session_core::named_key::KeyShape;
use wz_session_core::session_tables::DeclaredRow;

use super::copied::{self, Copies, Kept, Span};
use super::replay::Delta;
use crate::arena::FACE_SLOT_WORDS;

/// The changes the keep holds at once: the changes of the operations that wait at once for their
/// links' room, one each for most declarations and the few of an undeclaration.
pub(crate) const KEPT_CHANGES: usize = 16;

/// The bytes of text the keep holds at once: the keys of four changes of the longest key the
/// session takes.
pub(crate) const KEPT_TEXT: usize = 4 * caps::MAX_KEYEXPR_BYTES;

/// The bits of one word of a [`FaceBits`].
const WORD_BITS: usize = u64::BITS as usize;

/// A set of the places of the session's faces, one bit each, from which a place is taken out again
/// as its face is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FaceBits([u64; FACE_SLOT_WORDS]);

impl FaceBits {
    /// No place.
    pub(super) const NONE: Self = Self([0; FACE_SLOT_WORDS]);

    /// Add place `at`: whether the set has a bit for it.
    pub(super) fn insert(&mut self, at: usize) -> bool {
        let Some(word) = self.0.get_mut(at / WORD_BITS) else {
            return false;
        };
        *word |= 1u64 << (at % WORD_BITS);
        true
    }

    /// Take place `at` out.
    fn remove(&mut self, at: usize) {
        if let Some(word) = self.0.get_mut(at / WORD_BITS) {
            *word &= !(1u64 << (at % WORD_BITS));
        }
    }

    /// Whether place `at` is in the set.
    pub(super) fn contains(&self, at: usize) -> bool {
        self.0
            .get(at / WORD_BITS)
            .is_some_and(|word| word & (1u64 << (at % WORD_BITS)) != 0)
    }

    /// Whether the set names no place.
    pub(super) fn is_empty(&self) -> bool {
        self.0.iter().all(|word| *word == 0)
    }

    /// Add every place of `other`.
    fn join(&mut self, other: &Self) {
        for (word, more) in self.0.iter_mut().zip(other.0) {
            *word |= more;
        }
    }

    /// The places of the set, the lowest first.
    pub(super) fn places(self) -> impl Iterator<Item = usize> {
        (0..FACE_SLOT_WORDS * WORD_BITS).filter(move |at| self.contains(*at))
    }
}

/// One change kept: its copy, the faces it is still owed to and those whose links refused it, and
/// the operation that kept it.
#[derive(Clone, Copy)]
struct Entry {
    change: Kept,
    /// The faces it is still owed to, in the keep's order of each.
    owed: FaceBits,
    /// The faces whose link did not take it, which the operation that kept it answers.
    refused: FaceBits,
    /// The operation that kept it ([`KeptChanges::begin`]).
    ticket: u64,
    /// The name every write of it gives its send (`SessionLinkActions::set_chain_sender`), one
    /// whoever writes it, so a chain a link keeps for it goes on with whoever comes back.
    sender: u64,
    /// The declaration it tells, where it is one: what an operation that fails whole where a link
    /// refuses its declaration reads its refusal by.
    row: Option<DeclaredRow>,
    /// Where its texts lie in the keep's text, together.
    from: usize,
    len: usize,
}

/// Who keeps a change ([`KeptChanges::keep`]): the operation of `ticket`, whose sends are named
/// `sender`, for the declaration `row` where the change tells one.
#[derive(Clone, Copy)]
pub(super) struct By {
    pub(super) ticket: u64,
    pub(super) sender: u64,
    pub(super) row: Option<DeclaredRow>,
}

/// What came of keeping a change for one face ([`KeptChanges::keep`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Keep {
    /// The face is owed it.
    Owed,
    /// A retraction that took back its declaration, still owed to the face: the face is owed
    /// neither.
    TakenBack,
    /// The keep has no room for it, nor for its texts.
    NoRoom,
}

/// What came of an operation's changes, read as it takes them out of the keep
/// ([`KeptChanges::collect`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Collected {
    /// The faces whose links did not take a change of it, or that it gave up on.
    pub(super) refused: FaceBits,
    /// Whether one of them was refused the declaration the operation fails whole by.
    pub(super) whole_refused: bool,
}

/// The session's keep of changes decided under a take and written after it.
pub(crate) struct KeptChanges {
    entries: [MaybeUninit<Entry>; KEPT_CHANGES],
    len: usize,
    text: [MaybeUninit<u8>; KEPT_TEXT],
    text_len: usize,
    /// For each face, the generation of the link its owed changes were decided on: a change owed
    /// to a link the face holds no more is not written on the next, whose join tells its peer
    /// everything the session holds.
    links: [u16; FACE_SLOT_WORDS * WORD_BITS],
    next_ticket: u64,
    /// What the operation deciding under the take reserved and has not kept yet
    /// ([`Self::reserve`]).
    reserved: Option<Reserved>,
    /// The room reserved for a later operation that an earlier one's decision stands for
    /// ([`Keeping::pledge`]), kept from every other reservation until that operation decides.
    pledged: Reserved,
    /// Whether a declaration's retraction is owed to the peers in the session's tables, to be
    /// sent before any new change is kept (`Session::planned_kept`).
    owes: bool,
}

/// The room an operation reserved of the keep before its decision ([`KeptChanges::reserve`]),
/// less what it kept since.
#[derive(Clone, Copy, Default)]
struct Reserved {
    changes: usize,
    text: usize,
}

impl Reserved {
    /// `self` and `more` together.
    fn and(self, more: Self) -> Self {
        Self {
            changes: self.changes.saturating_add(more.changes),
            text: self.text.saturating_add(more.text),
        }
    }

    /// `self` less `less`; debug builds find a `less` past it.
    #[cfg(feature = "liveliness")]
    fn less(self, less: Self) -> Self {
        debug_assert!(
            self.changes >= less.changes && self.text >= less.text,
            "more given back than was reserved"
        );
        Self {
            changes: self.changes.saturating_sub(less.changes),
            text: self.text.saturating_sub(less.text),
        }
    }
}

impl KeptChanges {
    /// Write an empty keep at `at`: its entries and its text are read only up to what was written.
    ///
    /// # Safety
    /// `at` is valid for writes of a `KeptChanges`.
    pub(crate) unsafe fn init_at(at: *mut Self) {
        // SAFETY: the caller's; the arrays of `MaybeUninit` need no write.
        unsafe {
            core::ptr::addr_of_mut!((*at).len).write(0);
            core::ptr::addr_of_mut!((*at).text_len).write(0);
            core::ptr::addr_of_mut!((*at).links).write([0; FACE_SLOT_WORDS * WORD_BITS]);
            core::ptr::addr_of_mut!((*at).next_ticket).write(0);
            core::ptr::addr_of_mut!((*at).reserved).write(None);
            core::ptr::addr_of_mut!((*at).pledged).write(Reserved::default());
            core::ptr::addr_of_mut!((*at).owes).write(false);
        }
    }

    /// Reserve `changes` more changes and `text` more bytes of text for the operation deciding
    /// under the take, before what they are for changes anything of the session: whether the
    /// keep has that room beside what it holds and what the operation reserved already, nothing
    /// reserved where it has not. An operation refused here changes nothing and answers its caller
    /// so, rather than find no room for a change after its tables changed. No other operation
    /// keeps a change while the take holds the keep, so the room stays the operation's until it
    /// lets the reservation go ([`Self::release`]).
    pub(super) fn reserve(&mut self, changes: usize, text: usize) -> bool {
        let wanted = self
            .reserved
            .unwrap_or_default()
            .and(Reserved { changes, text });
        let held = wanted.and(self.pledged);
        let room = KEPT_CHANGES.saturating_sub(self.len) >= held.changes
            && KEPT_TEXT.saturating_sub(self.text_len) >= held.text;
        if room {
            self.reserved = Some(wanted);
        }
        room
    }

    /// Move `part` of the operation's reservation to the room pledged to a later operation.
    #[cfg(feature = "liveliness")]
    fn pledge(&mut self, part: Reserved) {
        self.reserved = Some(self.reserved.unwrap_or_default().less(part));
        self.pledged = self.pledged.and(part);
    }

    /// Move `part` of the room pledged to a later operation to the reservation of the operation
    /// deciding now, the one it was pledged to.
    #[cfg(feature = "liveliness")]
    fn redeem(&mut self, part: Reserved) {
        self.pledged = self.pledged.less(part);
        self.reserved = Some(self.reserved.unwrap_or_default().and(part));
    }

    /// Give back `part` of the room pledged to a later operation that will not decide.
    #[cfg(feature = "liveliness")]
    pub(super) fn unpledge(&mut self, changes: usize, text: usize) {
        self.pledged = self.pledged.less(Reserved { changes, text });
    }

    /// The changes the keep has room for now beside those it holds: what a test fills it by.
    #[cfg(all(test, feature = "std"))]
    pub(super) fn room(&self) -> usize {
        KEPT_CHANGES.saturating_sub(self.len)
    }

    /// Whether a declaration's retraction is owed to the peers ([`Self::owe_retraction`]).
    pub(super) fn owes_retraction(&self) -> bool {
        self.owes
    }

    /// Mark a declaration's retraction owed to the peers, its operation having had no room for
    /// it, or, with `owed` false, none owed any more: every one owed was kept for its write.
    pub(super) fn owe_retraction(&mut self, owed: bool) {
        self.owes = owed;
    }

    /// Give back what the reservation holds past what the operation kept.
    pub(super) fn release(&mut self) {
        self.reserved = None;
    }

    /// Count the change of `len` bytes of text just kept against the reservation: an operation
    /// that keeps more than it reserved is a fault of its decision, found in a debug build.
    fn charge(&mut self, len: usize) {
        if let Some(reserved) = self.reserved.as_mut() {
            debug_assert!(
                reserved.changes > 0 && reserved.text >= len,
                "an operation kept more than it reserved"
            );
            reserved.changes = reserved.changes.saturating_sub(1);
            reserved.text = reserved.text.saturating_sub(len);
        }
    }

    /// The ticket of an operation about to keep changes, which its changes carry.
    pub(super) fn begin(&mut self) -> u64 {
        let ticket = self.next_ticket;
        self.next_ticket = ticket.wrapping_add(1);
        ticket
    }

    /// Keep `delta` for the face at `at`, whose link's generation is `link`, as `by` says.
    /// `made` is where the change's entry stands for the faces before this one: one entry is kept
    /// for every face it is told to. A retraction of a declaration still owed to the face takes
    /// that back instead.
    pub(super) fn keep(
        &mut self,
        made: &mut Option<Option<usize>>,
        by: By,
        at: usize,
        link: u16,
        delta: &Delta<'_>,
    ) -> Keep {
        self.on_link(at, link);
        if delta.is_retraction() && self.take_back(at, delta) {
            return Keep::TakenBack;
        }
        let index = match *made {
            Some(Some(index)) => index,
            Some(None) => return Keep::NoRoom,
            None => {
                let entry = self.make(by, delta);
                *made = Some(entry);
                match entry {
                    Some(index) => index,
                    None => return Keep::NoRoom,
                }
            }
        };
        match self.entry_mut(index) {
            Some(entry) => {
                if entry.owed.insert(at) {
                    Keep::Owed
                } else {
                    Keep::NoRoom
                }
            }
            None => Keep::NoRoom,
        }
    }

    /// The face at `at` holds the link of generation `link`: what it is owed of another link is
    /// forgotten.
    pub(super) fn on_link(&mut self, at: usize, link: u16) {
        let Some(held) = self.links.get_mut(at) else {
            return;
        };
        if *held != link {
            *held = link;
            self.forget(at);
        }
    }

    /// The face at `at` is owed nothing more: its link ended, and its next is told everything by
    /// its join.
    pub(super) fn forget(&mut self, at: usize) {
        for index in 0..self.len {
            if let Some(entry) = self.entry_mut(index) {
                entry.owed.remove(at);
            }
        }
    }

    /// Take back the latest declaration still owed to the face at `at` that `gone` retracts:
    /// whether there was one.
    fn take_back(&mut self, at: usize, gone: &Delta<'_>) -> bool {
        for index in (0..self.len).rev() {
            let Some(entry) = self.entry_mut(index) else {
                continue;
            };
            if entry.owed.contains(at) && gone.retracts(&entry.change) {
                entry.owed.remove(at);
                return true;
            }
        }
        false
    }

    /// A new entry for `delta`, its texts copied: its index, or `None` with nothing copied where
    /// the keep has no room for it.
    fn make(&mut self, by: By, delta: &Delta<'_>) -> Option<usize> {
        let index = self.len;
        if index >= KEPT_CHANGES {
            return None;
        }
        let from = self.text_len;
        let Some(change) = copied::kept_of(self, delta) else {
            self.text_len = from;
            return None;
        };
        let entry = Entry {
            change,
            owed: FaceBits::NONE,
            refused: FaceBits::NONE,
            ticket: by.ticket,
            sender: by.sender,
            row: by.row,
            from,
            len: self.text_len.saturating_sub(from),
        };
        let len = entry.len;
        self.entries.get_mut(index)?.write(entry);
        self.len = index.saturating_add(1);
        self.charge(len);
        Some(index)
    }

    /// The entry at `index`, while the keep holds one there.
    fn entry(&self, index: usize) -> Option<&Entry> {
        let entry = self.entries.get(index).filter(|_| index < self.len)?;
        // SAFETY: every entry before `len` was written by `make` or `collect`.
        Some(unsafe { entry.assume_init_ref() })
    }

    /// [`Self::entry`], to change.
    fn entry_mut(&mut self, index: usize) -> Option<&mut Entry> {
        let len = self.len;
        let entry = self.entries.get_mut(index).filter(|_| index < len)?;
        // SAFETY: as `Self::entry`'s.
        Some(unsafe { entry.assume_init_mut() })
    }

    /// The first change still owed to the face at `at`, the next its writes tell it.
    pub(super) fn head(&self, at: usize) -> Option<usize> {
        (0..self.len).find(|&index| {
            self.entry(index)
                .is_some_and(|entry| entry.owed.contains(at))
        })
    }

    /// Whether the face at `at` is still owed a change of the operation of `ticket`.
    pub(super) fn owes(&self, at: usize, ticket: u64) -> bool {
        (0..self.len).any(|index| {
            self.entry(index)
                .is_some_and(|entry| entry.ticket == ticket && entry.owed.contains(at))
        })
    }

    /// The operation that kept the change at `index`, and the name its writes give their sends.
    pub(super) fn owner(&self, index: usize) -> Option<(u64, u64)> {
        self.entry(index).map(|entry| (entry.ticket, entry.sender))
    }

    /// The change at `index`, read off the keep: [`Change::Unnamed`] for none.
    pub(super) fn delta(&self, index: usize) -> Delta<'_> {
        match self.entry(index) {
            Some(entry) => copied::delta_of(self, &entry.change),
            None => Change::Unnamed,
        }
    }

    /// The change at `index` was written to the face at `at`, which took it where `took`.
    pub(super) fn written(&mut self, index: usize, at: usize, took: bool) {
        if let Some(entry) = self.entry_mut(index) {
            entry.owed.remove(at);
            if !took {
                entry.refused.insert(at);
            }
        }
    }

    /// The operation of `ticket` gives up what the face at `at` is still owed of it, as refused
    /// there: its wait for that face's room is spent.
    pub(super) fn give_up(&mut self, at: usize, ticket: u64) {
        for index in 0..self.len {
            if let Some(entry) = self.entry_mut(index) {
                if entry.ticket == ticket && entry.owed.contains(at) {
                    entry.owed.remove(at);
                    entry.refused.insert(at);
                }
            }
        }
    }

    /// Take the changes of the operation of `ticket` out of the keep, the others' texts moved
    /// down over theirs: what came of them, a face still owed one counting as refused, and of
    /// those the declaration `whole` names, which the operation fails whole by.
    pub(super) fn collect(&mut self, ticket: u64, whole: Option<DeclaredRow>) -> Collected {
        let mut collected = Collected {
            refused: FaceBits::NONE,
            whole_refused: false,
        };
        let mut left = 0usize;
        let mut text_to = 0usize;
        for index in 0..self.len {
            let Some(&entry) = self.entry(index) else {
                continue;
            };
            if entry.ticket == ticket {
                let mut refused = entry.refused;
                refused.join(&entry.owed);
                if !refused.is_empty() {
                    collected.refused.join(&refused);
                    collected.whole_refused |= entry.row.is_some() && entry.row == whole;
                }
                continue;
            }
            let mut moved = entry;
            if entry.from > text_to {
                self.text
                    .copy_within(entry.from..entry.from.saturating_add(entry.len), text_to);
                let by = u32::try_from(entry.from.saturating_sub(text_to)).unwrap_or(u32::MAX);
                moved.change = entry
                    .change
                    .in_form(&mut Moving(by))
                    .unwrap_or(entry.change);
                moved.from = text_to;
            }
            if let Some(place) = self.entries.get_mut(left) {
                place.write(moved);
            }
            left = left.saturating_add(1);
            text_to = text_to.saturating_add(entry.len);
        }
        self.len = left;
        self.text_len = text_to;
        collected
    }

    /// How many changes the keep holds.
    #[cfg(all(test, feature = "std"))]
    fn held(&self) -> usize {
        self.len
    }
}

impl Copies for KeptChanges {
    fn copy(&mut self, text: &str) -> Option<Span> {
        let end = self.text_len.checked_add(text.len())?;
        let room = self.text.get_mut(self.text_len..end)?;
        for (place, byte) in room.iter_mut().zip(text.bytes()) {
            place.write(byte);
        }
        let span = Span {
            at: u32::try_from(self.text_len).ok()?,
            len: u32::try_from(text.len()).ok()?,
        };
        self.text_len = end;
        Some(span)
    }

    fn text(&self, span: Span) -> &str {
        let at = span.at as usize;
        let end = at.saturating_add(span.len as usize).min(self.text_len);
        let bytes = self.text.get(at..end).unwrap_or(&[]);
        // SAFETY: the bytes up to `text_len` were written by `copy`, or moved there whole by
        // `collect` with every span that names them, and every span is a whole copy of a `str` or
        // a tail of one at a char boundary (`Span::tail`), so they are initialized UTF-8;
        // `MaybeUninit<u8>` is laid out as `u8`.
        unsafe { core::str::from_utf8_unchecked(&*(core::ptr::from_ref(bytes) as *const [u8])) }
    }
}

/// A kept change's spans moved down by the bytes of text taken out before them
/// ([`KeptChanges::collect`]).
struct Moving(u32);

impl Moving {
    fn moved(&self, span: Span) -> Span {
        Span {
            at: span.at.saturating_sub(self.0),
            len: span.len,
        }
    }
}

impl Texts<Span, (Span, KeyShape)> for Moving {
    type Out = Span;
    type OutKey = (Span, KeyShape);

    fn text(&mut self, text: Span) -> Option<Span> {
        Some(self.moved(text))
    }

    fn rest(&mut self, _: Span, _: Span, rest: Span) -> Option<Span> {
        Some(self.moved(rest))
    }

    fn key(&mut self, (key, shape): (Span, KeyShape)) -> Option<(Span, KeyShape)> {
        Some((self.moved(key), shape))
    }
}

/// The generation of each face's link, as an operation's decision reads it to keep a change for
/// the face ([`Keeping`]).
pub(super) trait LinksOf {
    /// The generation of the link of the face at place `at`, while the table has a row there.
    fn link_of(&self, at: usize) -> Option<u16>;
}

/// What a decision kept ([`Keeping`]), which the write after its take reads
/// (`Session::write_kept`).
#[derive(Clone, Copy)]
pub(super) struct Made {
    /// The operation's ticket, which its changes carry.
    pub(super) ticket: u64,
    /// The faces it kept a change for.
    pub(super) to: FaceBits,
    /// Whether it made an entry of the keep, which it takes out once written.
    pub(super) kept: bool,
    /// Whether a change found no room in the keep, which the operation fails by.
    pub(super) short: bool,
    /// The declaration the operation fails whole where a link refuses it.
    pub(super) whole: Option<DeclaredRow>,
}

/// What a decision keeps its changes through (`Legs::tell`): the session's keep, under the send
/// lock the decision's take holds, and each face's link.
pub(super) struct Keeping<'a> {
    keep: &'a mut KeptChanges,
    links: &'a dyn LinksOf,
    sender: u64,
    /// Whether the operation answers a change the keep has no room for as its own failure, as a
    /// declaration does (`Session::planned_whole`), rather than as the refusal of the face it
    /// was for.
    fails_short: bool,
    made: Made,
}

impl<'a> Keeping<'a> {
    /// The keeping of an operation whose sends are named `sender`, its changes kept in `keep`
    /// for the faces whose links `links` reads; one that fails by a change the keep has no room
    /// for where `fails_short`.
    pub(super) fn new(
        keep: &'a mut KeptChanges,
        links: &'a dyn LinksOf,
        sender: u64,
        fails_short: bool,
    ) -> Self {
        let ticket = keep.begin();
        Self {
            keep,
            links,
            sender,
            fails_short,
            made: Made {
                ticket,
                to: FaceBits::NONE,
                kept: false,
                short: false,
                whole: None,
            },
        }
    }

    /// Reserve room in the keep for what the operation may keep next ([`KeptChanges::reserve`]).
    pub(super) fn reserve(&mut self, changes: usize, text: usize) -> bool {
        self.keep.reserve(changes, text)
    }

    /// Move `changes` and `text` of the operation's reservation to the room pledged to a later
    /// operation its decision stands for, which redeems it ([`Self::redeem`]) or gives it back
    /// ([`KeptChanges::unpledge`]).
    #[cfg(feature = "liveliness")]
    pub(super) fn pledge(&mut self, changes: usize, text: usize) {
        self.keep.pledge(Reserved { changes, text });
    }

    /// Take the room pledged to this operation ([`Self::pledge`]) as its reservation.
    #[cfg(feature = "liveliness")]
    pub(super) fn redeem(&mut self, changes: usize, text: usize) {
        self.keep.redeem(Reserved { changes, text });
    }

    /// Give back what the operation reserved and has not kept ([`KeptChanges::release`]).
    pub(super) fn unreserve(&mut self) {
        self.keep.release();
    }

    /// Whether a declaration's retraction is owed ([`KeptChanges::owes_retraction`]).
    pub(super) fn owes_retraction(&self) -> bool {
        self.keep.owes_retraction()
    }

    /// Mark a retraction owed, or none owed any more ([`KeptChanges::owe_retraction`]).
    pub(super) fn owe_retraction(&mut self, owed: bool) {
        self.keep.owe_retraction(owed);
    }

    /// Keep `delta`, which the declaration `row` tells where it is one, for the face at `at`
    /// (`KeptChanges::keep`), its entry where `entry` says: `Some(true)` where the face is owed it
    /// or owed nothing of it, as a leg of a plan; `None` where the keep has no room for it and the
    /// operation fails by that; `Some(false)`, the face's refusal, where it has none and the
    /// operation does not. A face with no row is told nothing.
    pub(super) fn keep(
        &mut self,
        at: usize,
        row: Option<DeclaredRow>,
        delta: &Delta<'_>,
        entry: &mut Option<Option<usize>>,
    ) -> Option<bool> {
        let Some(link) = self.links.link_of(at) else {
            return Some(true);
        };
        let by = By {
            ticket: self.made.ticket,
            sender: self.sender,
            row,
        };
        match self.keep.keep(entry, by, at, link, delta) {
            Keep::Owed => {
                self.made.to.insert(at);
                self.made.kept = true;
                Some(true)
            }
            Keep::TakenBack => Some(true),
            Keep::NoRoom if self.fails_short => {
                self.made.short = true;
                None
            }
            Keep::NoRoom => Some(false),
        }
    }

    /// Mark `row` as the declaration the operation fails whole where a link refuses it.
    pub(super) fn fails_whole(&mut self, row: DeclaredRow) {
        self.made.whole = Some(row);
    }

    /// What the decision kept.
    pub(super) fn made(&self) -> Made {
        self.made
    }
}

impl Drop for Keeping<'_> {
    /// The decision is over: what it reserved and did not keep goes back to the keep.
    fn drop(&mut self) {
        self.keep.release();
    }
}

/// The changes the keep owes a face ahead of a send made under the take (`Legs::now`): written
/// first, so no send reaches a face before a change kept for it ahead of the send.
pub(super) struct Ahead<'a> {
    keep: &'a mut KeptChanges,
    links: &'a dyn LinksOf,
}

impl<'a> Ahead<'a> {
    /// What `keep` owes the faces whose links `links` reads.
    pub(super) fn new(keep: &'a mut KeptChanges, links: &'a dyn LinksOf) -> Self {
        Self { keep, links }
    }

    /// Write what the keep owes the face at `at`, in the order it was kept, each change through
    /// `write` named by the sender that kept it, which answers whether the link took it and
    /// whether it had no room for it, `None` where the face's place lends no link: whether the
    /// face is owed nothing more. A change the link had no room for stays owed, and so does every
    /// one after it; a face whose place holds another link than the one the changes were kept for,
    /// or none, is owed nothing, as at their write after the take (`Session::write_kept_on`).
    pub(super) fn written(
        &mut self,
        at: usize,
        mut write: impl FnMut(&Delta<'_>, u64) -> Option<(bool, bool)>,
    ) -> bool {
        match self.links.link_of(at) {
            Some(link) => self.keep.on_link(at, link),
            None => self.keep.forget(at),
        }
        while let Some(index) = self.keep.head(at) {
            let Some((_, sender)) = self.keep.owner(index) else {
                break;
            };
            match write(&self.keep.delta(index), sender) {
                None => {
                    self.keep.forget(at);
                    break;
                }
                Some((_, true)) => return false,
                Some((took, false)) => self.keep.written(index, at, took),
            }
        }
        true
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    extern crate std;

    use std::boxed::Box;

    use super::super::{OPERATION_CHANGES, OPERATION_TEXT};
    use super::*;
    use wz_session_core::declare_form::DeclaredKind;
    use wz_session_core::named_key::NamedKey;

    /// An empty keep, made where it stays.
    fn empty() -> Box<KeptChanges> {
        let mut place = Box::<KeptChanges>::new_uninit();
        // SAFETY: the box's place is aligned and valid for writes of a keep.
        unsafe { KeptChanges::init_at(place.as_mut_ptr()) };
        // SAFETY: written whole above.
        unsafe { place.assume_init() }
    }

    fn subscriber(id: u32, key: &str) -> Delta<'_> {
        Change::Entity {
            kind: DeclaredKind::Subscriber,
            id,
            key: NamedKey::literal(key).expect("a key"),
            complete: false,
            #[cfg(feature = "group")]
            origin: wz_session_core::locality::Locality::Any,
        }
    }

    fn gone(id: u32) -> Delta<'static> {
        Change::EntityGone {
            kind: DeclaredKind::Subscriber,
            id,
            names: None,
            #[cfg(feature = "group")]
            groups: None,
            #[cfg(feature = "interest-answer")]
            key: None,
        }
    }

    /// The operation of `ticket`, for the declaration `row`.
    fn by(ticket: u64, row: Option<DeclaredRow>) -> By {
        By {
            ticket,
            sender: 0,
            row,
        }
    }

    /// Keep `delta` for the face at `at` on link 1, an entry of its own, by operation `ticket`.
    fn kept(keep: &mut KeptChanges, ticket: u64, at: usize, delta: &Delta<'_>) -> Keep {
        keep.keep(&mut None, by(ticket, None), at, 1, delta)
    }

    /// The id of the entity the change at `index` declares or retracts.
    fn id_at(keep: &KeptChanges, index: usize) -> Option<(bool, u32)> {
        match keep.delta(index) {
            Change::Entity { id, .. } => Some((true, id)),
            Change::EntityGone { id, .. } => Some((false, id)),
            _ => None,
        }
    }

    /// A face is owed its changes in the order they were kept, and a retraction of a declaration
    /// still owed to it takes that declaration back and is owed nothing, on that face alone; a
    /// retraction of one already written is owed after what was kept before it. The CONTROL is
    /// the order of two declarations. Turned red by `head` reading any but the first change owed,
    /// by a retraction kept beside the declaration it retracts, or by a take back on another face.
    #[test]
    fn a_face_is_owed_its_changes_in_order_and_a_retraction_takes_back_its_declaration() {
        let mut keep = empty();
        assert_eq!(kept(&mut keep, 0, 0, &subscriber(5, "demo/a")), Keep::Owed);
        assert_eq!(kept(&mut keep, 0, 1, &subscriber(5, "demo/a")), Keep::Owed);
        assert_eq!(kept(&mut keep, 1, 0, &subscriber(6, "demo/b")), Keep::Owed);
        assert_eq!(
            id_at(&keep, keep.head(0).unwrap()),
            Some((true, 5)),
            "CONTROL"
        );
        assert_eq!(kept(&mut keep, 2, 0, &gone(5)), Keep::TakenBack);
        assert_eq!(id_at(&keep, keep.head(0).unwrap()), Some((true, 6)));
        assert_eq!(
            id_at(&keep, keep.head(1).unwrap()),
            Some((true, 5)),
            "the other face is still owed the declaration"
        );
        let index = keep.head(0).unwrap();
        keep.written(index, 0, true);
        assert_eq!(kept(&mut keep, 3, 0, &gone(6)), Keep::Owed, "6 was written");
        assert!(keep.owes(0, 3) && !keep.owes(0, 1));
        assert!(
            keep.owes(1, 0) && !keep.owes(1, 3),
            "face 1 is not owed 6's end"
        );
    }

    /// A change owed to a face's earlier link is forgotten once the face holds another, and the
    /// changes kept for the new link are owed to it. The CONTROL is the change owed while the link
    /// stands. Turned red by `on_link` keeping what the face's last link was owed.
    #[test]
    fn what_a_faces_ended_link_was_owed_is_forgotten() {
        let mut keep = empty();
        keep.keep(&mut None, by(0, None), 0, 1, &subscriber(5, "demo/a"));
        assert!(keep.owes(0, 0), "CONTROL");
        keep.keep(&mut None, by(1, None), 0, 2, &subscriber(6, "demo/b"));
        assert!(!keep.owes(0, 0), "the change owed to link 1 is forgotten");
        assert!(keep.owes(0, 1));
    }

    /// A change the keep has no room for, its texts or its entry, is answered as such with nothing
    /// of it copied, and the faces after it on the same change are answered alike. The CONTROL is
    /// a change that fits. Turned red by a refused copy that keeps the text it copied before it
    /// found no room, or by an entry past the keep's room.
    #[test]
    fn a_change_the_keep_has_no_room_for_is_answered_as_such() {
        let mut keep = empty();
        let long = "k".repeat(caps::MAX_KEYEXPR_BYTES);
        let mut fitted = 0usize;
        let mut ticket = 0u64;
        while kept(&mut keep, ticket, 0, &subscriber(ticket as u32, &long)) == Keep::Owed {
            fitted += 1;
            ticket += 1;
        }
        assert_eq!(
            fitted,
            KEPT_TEXT / caps::MAX_KEYEXPR_BYTES,
            "CONTROL: the text's room"
        );
        let used = keep.text_len;
        assert_eq!(
            kept(&mut keep, ticket, 0, &subscriber(99, &long)),
            Keep::NoRoom
        );
        assert_eq!(
            keep.text_len, used,
            "nothing of the refused change was copied"
        );
        let mut made = Some(None);
        assert_eq!(
            keep.keep(&mut made, by(ticket, None), 1, 1, &subscriber(99, "demo/x")),
            Keep::NoRoom,
            "a change refused for one face is refused for the next"
        );
        let mut keep = empty();
        for id in 0..KEPT_CHANGES {
            assert_eq!(kept(&mut keep, 0, 0, &gone(id as u32)), Keep::Owed);
        }
        assert_eq!(
            kept(&mut keep, 0, 0, &gone(99)),
            Keep::NoRoom,
            "every entry held"
        );
    }

    /// An operation reserves the most one keeps before it decides, and is refused that reservation,
    /// with nothing kept, where the keep lacks the room; what it reserved and did not keep goes
    /// back as its keeping ends. The CONTROL is the reservation of an empty keep. Turned red by a
    /// reservation that ignores the entries or the text held, or one never given back.
    #[test]
    fn an_operation_reserves_its_most_before_it_decides() {
        let mut keep = empty();
        let links = OneLink(Some(1));
        let most = |keep: &mut KeptChanges| {
            Keeping::new(keep, &links, 0, true).reserve(OPERATION_CHANGES, OPERATION_TEXT)
        };
        assert!(most(&mut keep), "CONTROL");
        assert!(keep.reserved.is_none(), "given back as the keeping ends");
        for id in 0..(KEPT_CHANGES - OPERATION_CHANGES) {
            assert_eq!(kept(&mut keep, 0, 0, &gone(id as u32)), Keep::Owed);
        }
        assert!(most(&mut keep), "room for one more");
        assert_eq!(kept(&mut keep, 0, 0, &gone(99)), Keep::Owed);
        assert!(!most(&mut keep), "no room for the most one keeps");
        {
            let mut keeping = Keeping::new(&mut keep, &links, 0, true);
            assert!(
                keeping.reserve(OPERATION_CHANGES - 1, 0),
                "the room left fits a part of it"
            );
            assert!(
                !keeping.reserve(1, 0),
                "what it reserved counts against what it asks next"
            );
        }
        assert_eq!(
            keep.held(),
            KEPT_CHANGES - OPERATION_CHANGES + 1,
            "nothing kept by it"
        );
        let mut keep = empty();
        let long = "k".repeat(caps::MAX_KEYEXPR_BYTES);
        for ticket in 0..(KEPT_TEXT - OPERATION_TEXT) / caps::MAX_KEYEXPR_BYTES {
            assert_eq!(
                kept(
                    &mut keep,
                    ticket as u64,
                    0,
                    &subscriber(ticket as u32, &long)
                ),
                Keep::Owed
            );
        }
        assert!(most(&mut keep), "text for one more");
        assert_eq!(kept(&mut keep, 9, 0, &subscriber(9, "demo/x")), Keep::Owed);
        assert!(!most(&mut keep), "no text for the most one keeps");
    }

    /// An operation that keeps more changes than it reserved is a fault of its decision, which a
    /// debug build stops at. Turned red by a keep that does not count a change against the
    /// reservation (`KeptChanges::charge`).
    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "an operation kept more than it reserved")]
    fn an_operation_that_keeps_past_its_reservation_is_stopped() {
        let mut keep = empty();
        let links = OneLink(Some(1));
        let mut keeping = Keeping::new(&mut keep, &links, 0, true);
        assert!(
            keeping.reserve(OPERATION_CHANGES, OPERATION_TEXT),
            "an empty keep"
        );
        for id in 0..=OPERATION_CHANGES {
            let _ = keeping.keep(0, None, &gone(id as u32), &mut None);
        }
    }

    /// The links of one face, its link `link`.
    struct OneLink(Option<u16>);

    impl LinksOf for OneLink {
        fn link_of(&self, _at: usize) -> Option<u16> {
            self.0
        }
    }

    /// A send made under the take has the changes owed to its face written first, in the order
    /// they were kept, and stops at the first its link has no room for, which stays owed with the
    /// ones after it; a refused one is written as refused. The CONTROL is a face owed nothing.
    /// Turned red by `Ahead::written` writing out of order, going past a change that found no
    /// room, or answering a face still owed as clear.
    #[test]
    fn a_send_under_the_take_has_its_faces_kept_changes_written_first() {
        let mut keep = empty();
        let links = OneLink(Some(1));
        assert!(
            Ahead::new(&mut keep, &links).written(0, |_, _| panic!("nothing is owed")),
            "CONTROL"
        );
        kept(&mut keep, 0, 0, &subscriber(5, "demo/a"));
        kept(&mut keep, 1, 0, &subscriber(6, "demo/b"));
        kept(&mut keep, 2, 0, &subscriber(7, "demo/c"));
        let mut seen = std::vec::Vec::new();
        let clear = Ahead::new(&mut keep, &links).written(0, |delta, _| {
            let id = match *delta {
                Change::Entity { id, .. } => id,
                _ => 0,
            };
            seen.push(id);
            match id {
                5 => Some((false, false)),
                6 => Some((false, true)),
                _ => Some((true, false)),
            }
        });
        assert!(!clear, "the face is still owed what had no room");
        assert_eq!(seen, [5, 6], "in order, up to the one with no room");
        assert_eq!(id_at(&keep, keep.head(0).unwrap()), Some((true, 6)));
        assert!(
            keep.collect(0, None).refused.contains(0),
            "5 written as refused"
        );
        assert!(Ahead::new(&mut keep, &links).written(0, |_, _| Some((true, false))));
        assert!(keep.head(0).is_none());
    }

    /// An operation takes its changes out of the keep and reads what came of them: a face that did
    /// not take one, or is still owed one, as refused, and the declaration it fails whole by among
    /// them; the other operations' changes stay, their texts moved down and read back whole. The
    /// CONTROL is the change of another operation read before the take out. Turned red by
    /// `collect` taking another's change, losing a refusal, or moving a text without its spans.
    #[test]
    fn an_operation_takes_its_changes_out_and_reads_their_refusals() {
        let mut keep = empty();
        let row = DeclaredRow {
            table: wz_session_core::session_tables::DeclaredTable::Subscribers,
            row: core::num::NonZeroU32::MIN,
        };
        keep.keep(
            &mut None,
            by(0, Some(row)),
            0,
            1,
            &subscriber(5, "demo/first"),
        );
        keep.keep(&mut None, by(1, None), 0, 1, &subscriber(6, "demo/second"));
        keep.keep(&mut None, by(0, None), 1, 1, &subscriber(7, "demo/third"));
        assert_eq!(id_at(&keep, 1), Some((true, 6)), "CONTROL");
        keep.written(0, 0, false);
        let collected = keep.collect(0, Some(row));
        assert!(collected.refused.contains(0), "refused at its write");
        assert!(collected.refused.contains(1), "still owed");
        assert!(collected.whole_refused, "the declaration it fails whole by");
        assert_eq!(keep.held(), 1, "the other operation's change stays");
        match keep.delta(0) {
            Change::Entity { id, key, .. } => {
                assert_eq!((id, key.text()), (6, "demo/second"), "read back whole")
            }
            _ => panic!("the change stays a declaration"),
        }
        assert!(keep.owes(0, 1));
        keep.give_up(0, 1);
        let collected = keep.collect(1, None);
        assert!(collected.refused.contains(0) && !collected.whole_refused);
        assert_eq!((keep.held(), keep.text_len), (0, 0));
    }
}
