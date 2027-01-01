// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The samples an advanced subscriber holds back while what comes before them is on its way, each
//! one record of the subscriber's share ([`Record`], the form a cache keeps its samples in), linked
//! in its source's tree in the order its key is read in ([`Order`]), so a sample finds its place among
//! the others without a walk of them, whichever order they come in. The share is the subscriber's
//! alone, so holding a sample asks no lock of its session's memory.

use core::num::NonZeroU32;
use core::ptr::NonNull;

use wz_heap::tlsf::GRANULE;
use wz_session_core::bounded::ZeroEmpty;
use wz_session_core::sink::SampleRef;

use super::state::{numbered_key, sn_follows};
#[cfg(feature = "advanced-history")]
use crate::advanced_cache::records::{answered, mark_answered, Answered};
use crate::advanced_cache::records::{at, back_of, give, set_back, set_next, take};
use crate::advanced_cache::records::{CacheTable, Chain, Record};

/// The samples one source holds back, as a search tree of their records by their keys in the source's
/// [`Order`]: those before a record hang from the word a cache's queue names the one before it in, those
/// after it from its link, so a record takes no more bytes than a cache's. A record hangs from none of a
/// lower [`rank`], which is as good as drawn for each block, so the way to any of them is about as long
/// whatever order they came in: some thirty records at a hundred thousand held (a treap: Seidel and
/// Aragon, 1996). Plain data its source's row keeps beside the share.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tree {
    root: Option<NonZeroU32>,
    len: u32,
}

// SAFETY: every field is empty in zeroed memory: no record, a count of none.
unsafe impl ZeroEmpty for Tree {}

impl Tree {
    /// How many records the tree holds.
    pub(crate) fn len(&self) -> usize {
        self.len as usize
    }
}

#[cfg(all(test, feature = "advanced-history"))]
std::thread_local! {
    /// How many blocks of notes the thread's [`Held::is_noted`] read, for a test of what they cost.
    pub(crate) static NOTES_READ: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// The words before what a block of notes notes ([`Held::note`]): the two blocks past it by their ids,
/// how many runs it notes and how many it can, the granules it takes, or those all do in the first block,
/// with the block after it in the list of them all, and of the first block alone the latest time handed on
/// ([`Held::passed`]).
#[cfg(feature = "advanced-history")]
const NOTES_HEAD: usize = 4;

/// The words of one note, a run of samples that came: whose it is ([`name_of_notes`]), with the marks
/// below, and the earliest and the latest time of it. All its cache keeps between those two came, so a
/// sample is told from one an answer lost: a name has as many runs as its answers left it in, as an
/// acknowledgement of what arrived in part names the runs that did (RFC 2018, RFC 9000 section 19.3.1).
#[cfg(feature = "advanced-history")]
const NOTE: usize = 3;

/// A run whose samples came the latest first, as zenoh-pico's cache answers.
#[cfg(feature = "advanced-history")]
const LATEST_FIRST: u64 = 1;

/// The samples a note is of are more than one publisher's, which its name does not tell apart.
#[cfg(feature = "advanced-history")]
const SHARED_NAME: u64 = 1 << 1;

/// None of the samples a note is of was handed on: they came once nothing more went for the room.
#[cfg(feature = "advanced-history")]
const NONE_WENT: u64 = 1 << 2;

/// The answer to every publisher's history that is walked brought a sample of the run, and lost nothing
/// since ([`Held::breaks`]): the next it brings of the name follows the run with nothing between.
#[cfg(feature = "advanced-history")]
const GOES_ON: u64 = 1 << 3;

/// As above, of the answer to a get of the source's own, which may come beside the other.
#[cfg(feature = "advanced-history")]
const OWN_GOES_ON: u64 = 1 << 4;

/// Every mark of a note.
#[cfg(feature = "advanced-history")]
const MARKS: u64 = LATEST_FIRST | SHARED_NAME | NONE_WENT | GOES_ON | OWN_GOES_ON;

/// The mark of a run an answer goes on with: one to a get of the source's `own`, or to every publisher's.
#[cfg(feature = "advanced-history")]
const fn goes_on(own: bool) -> u64 {
    if own {
        OWN_GOES_ON
    } else {
        GOES_ON
    }
}

/// 64-bit FNV-1a of `bytes`.
#[cfg(feature = "advanced-history")]
fn fnv(bytes: impl Iterator<Item = u8>) -> u64 {
    bytes.fold(0xcbf2_9ce4_8422_2325, |fnv, byte| {
        (fnv ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// What the notes name the entity `eid` of the node `zid` by, which an answer named as its maker: none of
/// the marks of a note, and zero for an entity zero, by which zenoh-pico names every one of its node.
/// Asked by the engine's host, whose answers name their maker.
#[cfg(any(feature = "engine-host", all(test, feature = "advanced-history")))]
pub(crate) fn answerer_of_notes((zid, eid): (&[u8], u32)) -> u32 {
    if eid == 0 {
        return 0;
    }
    let hash = fnv(zid.iter().copied().chain(eid.to_le_bytes()));
    ((hash >> 32) as u32 ^ hash as u32) & !(MARKS as u32) | (MARKS as u32 + 1)
}

/// What a note names the samples of the key `keyexpr` by that `answerer` answered with
/// (`answerer_of_notes`): the key in its upper half.
#[cfg(feature = "advanced-history")]
pub(crate) fn name_of_notes(keyexpr: &str, answerer: u32) -> u64 {
    let hash = fnv(keyexpr.bytes());
    (hash ^ hash << 32) & !u64::from(u32::MAX) | u64::from(answerer)
}

/// What the notes say of a sample ([`Held::seen`]).
#[cfg(feature = "advanced-history")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Seen {
    /// It came never before.
    New,
    /// It came before, and is held or was let go of for the room.
    Known,
    /// It came before and was handed on.
    Again,
    /// One of that name and a time among those handed on was, and may be another publisher's.
    Unsure,
}

/// How high the record `id` hangs in its tree: another number for each id, and none that follows from
/// where its block lies or the order it was taken in (the finalizer of MurmurHash3).
fn rank(id: NonZeroU32) -> u32 {
    let mut mixed = id.get();
    mixed = (mixed ^ (mixed >> 16)).wrapping_mul(0x85EB_CA6B);
    mixed = (mixed ^ (mixed >> 13)).wrapping_mul(0xC2B2_AE35);
    mixed ^ (mixed >> 16)
}

/// Where a record hangs in a [`Tree`]: from its root, or from the record it names, after it or before.
#[derive(Clone, Copy)]
struct Hangs {
    from: Option<NonZeroU32>,
    after: bool,
}

impl Hangs {
    const ROOT: Self = Self {
        from: None,
        after: false,
    };

    const fn from(id: NonZeroU32, after: bool) -> Self {
        Self {
            from: Some(id),
            after,
        }
    }
}

/// The subscriber's hold-back: its arena, by its address, and where its blocks lie. A handle: every
/// operation reaches the arena for itself alone and forms no reference that outlives it, so a host
/// that reads a kept record with the state let go of reads it while a walk of the state takes and
/// gives other blocks.
#[derive(Clone, Copy)]
pub(crate) struct Held {
    table: NonNull<CacheTable>,
    area: NonNull<u8>,
}

impl Held {
    /// The hold-back over the arena `share` holds; `None` for a share of none.
    ///
    /// # Safety
    /// The arena stays where it is, its blocks standing, and is reached by nothing but the
    /// hold-back while any handle of it, or anything it hands out, lives.
    pub(crate) unsafe fn over(share: &mut Option<CacheTable>) -> Option<Self> {
        let table = share.as_mut()?;
        let area = table.area();
        Some(Self {
            table: NonNull::from(table),
            area,
        })
    }

    /// Where the hold-back's blocks start.
    #[cfg(all(test, feature = "engine-host"))]
    pub(crate) fn first_block_address(&self) -> usize {
        self.area.as_ptr() as usize
    }

    /// Whether `address` lies in the blocks the hold-back's are among.
    #[cfg(feature = "advanced-recovery")]
    pub(crate) fn holds(&self, address: usize) -> bool {
        // SAFETY: `Self::over`'s; the arena's bounds, which no operation writes.
        let table = unsafe { self.table.as_ref() };
        // The place is only compared with the area's bounds, never read through, so it is named
        // by the area's provenance and not made of the bare number.
        core::num::NonZeroUsize::new(address).is_some_and(|at| table.holds(self.area.with_addr(at)))
    }

    /// Whether `sample` finds no room here however few the others hold: its record is longer than
    /// all that lies between two of `rooms`, every one [`Self::take_room`] handed out, or between
    /// one and an end of the arena.
    // Out of line: only a sample a full hold-back has no room for comes here.
    #[cold]
    #[inline(never)]
    pub(crate) fn is_outgrown_by(
        &self,
        sample: &SampleRef<'_>,
        rooms: impl Iterator<Item = NonNull<u8>> + Clone,
    ) -> bool {
        let Some(bytes) = Record::bytes(sample, 0) else {
            return true;
        };
        // SAFETY: `Self::over`'s; the arena's bounds and the blocks of its rooms, which no
        // operation runs to write meanwhile.
        let table = unsafe { self.table.as_ref() };
        let start = self.area.as_ptr() as usize;
        let end = start + table.area_bytes();
        let spans = rooms.map(|room| {
            // SAFETY: a room lies past the head of its block (`Self::take_room`), which is held for
            // as long as the arena stands.
            let (block, long) = unsafe {
                let block = room.sub(GRANULE);
                (block, table.bytes_of(block))
            };
            let at = block.as_ptr() as usize;
            (at, at + long)
        });
        // From the arena's start on, each time to the nearest room past what was read.
        let mut from = start;
        loop {
            let mut nearest = (end, end);
            for span in spans.clone() {
                if span.0 >= from && span.0 < nearest.0 {
                    nearest = span;
                }
            }
            if nearest.0 - from >= bytes {
                return false;
            }
            if nearest.0 == end {
                return true;
            }
            from = nearest.1;
        }
    }

    /// The arena, for one take or give.
    fn table(&mut self) -> &mut CacheTable {
        // SAFETY: the arena stays where it was laid (`Self::over`), and no reference formed by
        // another operation outlives that operation.
        unsafe { self.table.as_mut() }
    }

    /// `bytes` bytes of the arena on a granule, its taker's for as long as the arena stands and gone
    /// with it: none where it has no block free that long. They lie past the head of their block,
    /// whose words the arena reads as it gives back the blocks beside it.
    pub(crate) fn take_room(&mut self, bytes: usize) -> Option<NonNull<u8>> {
        let (id, _) = take(self.table(), bytes.checked_add(GRANULE)?)?;
        // SAFETY: the block just taken is longer than its head.
        Some(unsafe { at(self.area, id).cast::<u8>().add(GRANULE) })
    }

    /// The words of the notes in the block `id` ([`Self::note`]).
    #[cfg(feature = "advanced-history")]
    fn notes_at(&self, id: NonZeroU32) -> NonNull<u64> {
        // SAFETY: a block a note took, longer than its head.
        unsafe { at(self.area, id).cast::<u8>().add(GRANULE).cast() }
    }

    /// The block of notes the way of `key` goes to past `id`, `deep` blocks into it: every note of one key
    /// lies on its one way, so a note is found among any number of them in as many blocks as they are deep.
    /// Where that block's id lies too.
    ///
    /// # Safety
    /// `id` is a block of notes, kept until [`Self::let_go_notes`].
    #[cfg(feature = "advanced-history")]
    unsafe fn next_notes(
        &self,
        id: NonZeroU32,
        key: u32,
        deep: u32,
    ) -> (NonNull<u32>, Option<NonZeroU32>) {
        let side = key.wrapping_mul(0x9E37_79B9).rotate_left(deep + 1) & 1;
        // SAFETY: the caller's: the block's first word is the ids of the two past it.
        unsafe {
            let place = self.notes_at(id).cast::<u32>().add(side as usize);
            (place, NonZeroU32::new(place.read()))
        }
    }

    /// Hand each note of the key of `name` from `first` on to `each`, where it lies, until that says so.
    // Out of line: only a source whose history has no number has any.
    #[cfg(feature = "advanced-history")]
    #[inline(never)]
    fn each_note(
        &self,
        first: Option<NonZeroU32>,
        name: u64,
        each: &mut dyn FnMut(NonNull<[u64; NOTE]>) -> bool,
    ) {
        let key = (name >> 32) as u32;
        let (mut next, mut deep) = (first, 0);
        while let Some(id) = next {
            #[cfg(test)]
            NOTES_READ.with(|read| read.set(read.get() + 1));
            let words = self.notes_at(id);
            // SAFETY: a block of notes, written to its count ([`Self::note`]) and kept until
            // [`Self::let_go_notes`].
            unsafe {
                for nth in 0..words.add(1).read() as u32 as usize {
                    let note = words.add(NOTES_HEAD + nth * NOTE);
                    if (note.read() >> 32) as u32 == key && each(note.cast()) {
                        return;
                    }
                }
                next = self.next_notes(id, key, deep).1;
            }
            deep += 1;
        }
    }

    /// What the notes from `first` on say of the sample at `time` that `name` names, of any answerer where
    /// it is a `live` one, which names none. One between the two ends of a run came ([`Self::note`]), and
    /// no other did; none past the latest handed on was. Of a name with no note, where some came with none
    /// (`unnoted`), one no later than that may have been.
    // Out of line: a sample that waits and one that came late ask it, none of a numbered source.
    #[cfg(feature = "advanced-history")]
    #[inline(never)]
    pub(crate) fn seen(
        &self,
        first: NonZeroU32,
        (name, time): (u64, u64),
        live: bool,
        unnoted: bool,
    ) -> Seen {
        let (mut met, mut several, mut inside, mut marks) = (None, false, false, 0);
        self.each_note(Some(first), name, &mut |note| {
            // SAFETY: a note [`Self::each_note`] hands, read alone.
            let [of, earliest, latest] = unsafe { note.read() };
            let named = of & !MARKS;
            if live || named == name {
                several |= met.is_some_and(|met| met != named);
                met = Some(named);
                // Two publishers of one name are two in each run of it.
                marks |= of & SHARED_NAME;
                if (earliest..=latest).contains(&time) {
                    inside = true;
                    marks |= of & NONE_WENT;
                }
            }
            false
        });
        // SAFETY: the first block's head.
        let passed = time <= unsafe { self.notes_at(first).add(3).read() };
        match (inside, passed && marks & NONE_WENT == 0) {
            (true, false) => Seen::Known,
            (true, true) if !several && marks & SHARED_NAME == 0 => Seen::Again,
            (true, true) => Seen::Unsure,
            (false, true) if met.is_none() && unnoted => Seen::Unsure,
            (false, _) => Seen::New,
        }
    }

    /// Whether a sample `name` names is noted from `first` on.
    #[cfg(feature = "advanced-history")]
    pub(crate) fn notes(&self, first: NonZeroU32, name: u64) -> bool {
        let mut noted = false;
        self.each_note(Some(first), name, &mut |note| {
            // SAFETY: a note [`Self::each_note`] hands, read alone.
            noted = unsafe { note.cast::<u64>().read() } & !MARKS == name;
            noted
        });
        noted
    }

    /// Whether samples `name` names came each after an earlier one, as the notes from `first` on say: the
    /// cache that answered with them gives the oldest first.
    #[cfg(all(feature = "advanced-history", feature = "engine-host"))]
    pub(crate) fn ascends(&self, first: NonZeroU32, name: u64) -> bool {
        let mut ascends = false;
        self.each_note(Some(first), name, &mut |note| {
            // SAFETY: a note [`Self::each_note`] hands, read alone.
            let [of, earliest, latest] = unsafe { note.read() };
            ascends = of & !(MARKS & !LATEST_FIRST) == name && earliest < latest;
            ascends
        });
        ascends
    }

    /// The first block of notes, of none yet, where the share has room for it.
    #[cfg(feature = "advanced-history")]
    pub(crate) fn first_notes(&mut self) -> Option<NonZeroU32> {
        self.take_notes(0)
    }

    /// A block of notes, of none yet, beside `taken` bytes of others: they take half the share at most, as
    /// the samples held back need the rest.
    ///
    /// It is long where the share is, none where that holds but a few samples, its words those of [`NOTES_HEAD`] and each note's ([`NOTE`]).
    // Out of line: the first block of a wait's and each one past it are taken by this one body.
    #[cfg(feature = "advanced-history")]
    #[inline(never)]
    fn take_notes(&mut self, taken: usize) -> Option<NonZeroU32> {
        // SAFETY: the arena's bounds, which no operation writes.
        let share = unsafe { self.table.as_ref().area_bytes() };
        for (most, part) in [(19, 16), (2, 4)] {
            let bytes = (NOTES_HEAD + most * NOTE) * size_of::<u64>() + GRANULE;
            if bytes > share / part || taken + bytes > share / 2 {
                continue;
            }
            if let Some((id, _)) = take(self.table(), bytes) {
                let head = [0, (most as u64) << 32, bytes.div_ceil(GRANULE) as u64, 0];
                // SAFETY: the block just taken, so many words past its head.
                unsafe { self.notes_at(id).cast::<[u64; NOTES_HEAD]>().write(head) };
                return Some(id);
            }
        }
        None
    }

    /// The block of notes after `id` in the list of them all.
    ///
    /// # Safety
    /// As [`Self::next_notes`]'s.
    #[cfg(feature = "advanced-history")]
    unsafe fn listed_notes(&self, id: NonZeroU32) -> Option<NonZeroU32> {
        // SAFETY: the caller's.
        NonZeroU32::new((unsafe { self.notes_at(id).add(2).read() } >> 32) as u32)
    }

    /// An answer to a get of the source's `own`, or to every publisher's history, begins, or lost something:
    /// the next sample it brings follows none noted from `first` on.
    #[cfg(all(feature = "advanced-history", any(test, feature = "engine-host")))]
    #[cold]
    #[inline(never)]
    pub(crate) fn breaks(&mut self, first: NonZeroU32, own: bool) {
        let mut next = Some(first);
        while let Some(id) = next {
            // SAFETY: as [`Self::each_note`]'s, no other reference to a note of it.
            unsafe {
                let words = self.notes_at(id);
                for nth in 0..words.add(1).read() as u32 as usize {
                    let note = words.add(NOTES_HEAD + nth * NOTE);
                    note.write(note.read() & !goes_on(own));
                }
                next = self.listed_notes(id);
            }
        }
    }

    /// Note beside the notes from `first` on that the sample at `time` that `name` names came by an answer
    /// to a get of the source's `own`, or to every publisher's history: whether they had room for it
    /// ([`Self::take_notes`]). `repeats` where an answer may bring one again; else one between two that
    /// came is another publisher's. `none_goes` where nothing more goes for the room.
    ///
    /// A run grows by the sample that comes next of an answer that brought one of it and lost nothing since,
    /// whichever way its cache answers: past its latest, or before its earliest. Where no run is known to be
    /// the one before it, the sample begins another.
    #[cfg(feature = "advanced-history")]
    pub(crate) fn note(
        &mut self,
        first: NonZeroU32,
        (name, time): (u64, u64),
        own: bool,
        repeats: bool,
        none_goes: bool,
    ) -> bool {
        let mut noted = false;
        // The nearest run the answer goes on with on either side, by the end of it that lies there.
        let (mut before, mut after) = (None, None);
        self.each_note(Some(first), name, &mut |note| {
            // SAFETY: a note [`Self::each_note`] hands, no other reference to it.
            let [of, earliest, latest] = unsafe { &mut *note.as_ptr() };
            if *of & !MARKS != name {
                return false;
            }
            if (*earliest..=*latest).contains(&time) {
                if !repeats {
                    *of |= SHARED_NAME;
                }
                *of |= goes_on(own);
                noted = true;
            } else if *of & goes_on(own) != 0 {
                let downward = *of & LATEST_FIRST != 0;
                if *latest < time {
                    if !downward && before.is_none_or(|(near, _)| near < *latest) {
                        before = Some((*latest, note));
                    }
                } else if (downward || earliest == latest)
                    && after.is_none_or(|(near, _)| near > *earliest)
                {
                    after = Some((*earliest, note));
                }
            }
            noted
        });
        if noted {
            return true;
        }
        let grows = match (before, after) {
            (Some((_, run)), None) => Some((run, false)),
            (None, Some((_, run))) => Some((run, true)),
            _ => None,
        };
        if let Some((run, downward)) = grows {
            // SAFETY: a note [`Self::each_note`] handed, no other reference to it.
            let [of, earliest, latest] = unsafe { &mut *run.as_ptr() };
            if downward {
                *of |= LATEST_FIRST;
                *earliest = time;
            } else {
                *latest = time;
            }
            return true;
        }
        let key = (name >> 32) as u32;
        let marks = goes_on(own) | if none_goes { NONE_WENT } else { 0 };
        let (mut id, mut deep) = (first, 0);
        loop {
            let words = self.notes_at(id);
            // SAFETY: as [`Self::each_note`]'s, the note written within the block and the first block's
            // head past its making by this alone.
            unsafe {
                let count = words.add(1).read();
                let (len, most) = (count as u32 as usize, (count >> 32) as usize);
                if len < most {
                    (words.add(NOTES_HEAD + len * NOTE).cast()).write([name | marks, time, time]);
                    words.add(1).write(count + 1);
                    return true;
                }
                let (place, past) = self.next_notes(id, key, deep);
                id = match past {
                    Some(past) => past,
                    None => {
                        let all = self.notes_at(first).add(2);
                        let taken = all.read() as u32;
                        let Some(past) = self.take_notes(taken as usize * GRANULE) else {
                            return false;
                        };
                        place.write(past.get());
                        // It is listed right behind the first.
                        let its = self.notes_at(past).add(2);
                        let after = all.read() & !u64::from(u32::MAX);
                        let sum = u64::from(taken) + its.read();
                        its.write(its.read() | after);
                        all.write(sum | u64::from(past.get()) << 32);
                        past
                    }
                };
            }
            deep += 1;
        }
    }

    /// The sample at `time` that is noted from `first` on was handed on.
    #[cfg(feature = "advanced-history")]
    pub(crate) fn passed(&mut self, first: NonZeroU32, time: u64) {
        // SAFETY: the first block's head, which this alone writes past its making.
        unsafe {
            let latest = self.notes_at(first).add(3);
            latest.write(latest.read().max(time));
        }
    }

    /// The latest time handed on beside the notes from `first` on, if any was.
    #[cfg(feature = "advanced-history")]
    pub(crate) fn latest_noted(&self, first: Option<NonZeroU32>) -> Option<u64> {
        // SAFETY: the first block's head.
        let latest = first.map_or(0, |id| unsafe { self.notes_at(id).add(3).read() });
        (latest != 0).then_some(latest)
    }

    /// The earliest time noted from `first` on.
    #[cfg(all(feature = "advanced-history", feature = "engine-host"))]
    #[cold]
    pub(crate) fn earliest_noted(&self, first: NonZeroU32) -> u64 {
        let (mut next, mut least) = (Some(first), u64::MAX);
        while let Some(id) = next {
            // SAFETY: as [`Self::each_note`]'s, read alone.
            unsafe {
                let words = self.notes_at(id);
                for nth in 0..words.add(1).read() as u32 as usize {
                    least = least.min(words.add(NOTES_HEAD + nth * NOTE + 1).read());
                }
                next = self.listed_notes(id);
            }
        }
        least
    }

    /// Keep of the notes from `first` on those that begin before `time`, and let no answer go on with one:
    /// whether any is left.
    #[cfg(all(feature = "advanced-history", feature = "engine-host"))]
    #[cold]
    pub(crate) fn keep_notes_before(&mut self, first: NonZeroU32, time: u64) -> bool {
        let (mut next, mut any) = (Some(first), false);
        while let Some(id) = next {
            // SAFETY: as [`Self::each_note`]'s, no other reference to a note of it. One let go of gives its
            // place to the block's last, and a note is looked for in all of its block.
            unsafe {
                let words = self.notes_at(id);
                let count = words.add(1).read();
                let (mut nth, mut len) = (0, count as u32 as usize);
                while nth < len {
                    let note = words.add(NOTES_HEAD + nth * NOTE).cast::<[u64; NOTE]>();
                    let [of, earliest, latest] = note.read();
                    if earliest < time {
                        note.write([of & !(goes_on(true) | goes_on(false)), earliest, latest]);
                        nth += 1;
                    } else {
                        len -= 1;
                        note.write(words.add(NOTES_HEAD + len * NOTE).cast().read());
                    }
                }
                words
                    .add(1)
                    .write(count & !u64::from(u32::MAX) | len as u64);
                any |= len != 0;
                next = self.listed_notes(id);
            }
        }
        any
    }

    /// Let go of the notes from `first` on: the latest time handed on beside them, if any was.
    #[cfg(feature = "advanced-history")]
    pub(crate) fn let_go_notes(&mut self, first: Option<NonZeroU32>) -> Option<u64> {
        let latest = self.latest_noted(first);
        let mut next = first;
        while let Some(id) = next {
            // SAFETY: as [`Self::each_note`]'s, each block given back once and read no more.
            unsafe {
                next = self.listed_notes(id);
                give(self.table(), id);
            }
        }
        latest
    }

    /// The key `order` reads off the record `id`: a sequenced source's holds its stamp too
    /// ([`numbered_key`]).
    // Out of line: every way through a tree by its keys reads them through this one body.
    #[inline(never)]
    fn key_at(&self, id: NonZeroU32, order: Order) -> u64 {
        // SAFETY: a record of the hold-back's, kept while its tree or its holder names it.
        let keys = unsafe { Record::keys(at(self.area, id)) };
        match order {
            Order::Sn => numbered_key(keys.0, keys.1),
            #[cfg(feature = "advanced-history")]
            Order::Time => keys.1,
        }
    }

    /// The record that hangs at `place` of `tree`.
    fn hanging(&self, tree: &Tree, place: Hangs) -> Option<NonZeroU32> {
        match place.from {
            None => tree.root,
            Some(id) if place.after => Chain::next(self.area, id),
            Some(id) => back_of(self.area, id),
        }
    }

    /// Hang the record `id`, or none, at `place` of `tree`.
    fn hang(&self, tree: &mut Tree, place: Hangs, id: Option<NonZeroU32>) {
        match place.from {
            None => tree.root = id,
            Some(from) if place.after => set_next(self.area, from, id),
            Some(from) => set_back(self.area, from, id),
        }
    }

    /// Where the first record of `tree` hangs, the one under its least key, and the record.
    fn first_place(&self, tree: &Tree) -> Option<(Hangs, NonZeroU32)> {
        let mut first = (Hangs::ROOT, tree.root?);
        loop {
            let before = Hangs::from(first.1, false);
            let Some(id) = self.hanging(tree, before) else {
                return Some(first);
            };
            first = (before, id);
        }
    }

    /// The first record of `tree`, with its key read in `order`.
    pub(crate) fn first(&self, tree: &Tree, order: Order) -> Option<(u64, NonZeroU32)> {
        let (_, id) = self.first_place(tree)?;
        Some((self.key_at(id, order), id))
    }

    /// Where the record of `tree` held under `key`, read in `order`, hangs, and the record.
    fn place_of(&self, tree: &Tree, order: Order, key: u64) -> Option<(Hangs, NonZeroU32)> {
        let mut place = Hangs::ROOT;
        loop {
            let id = self.hanging(tree, place)?;
            let held = self.key_at(id, order);
            if order.same(held, key) {
                return Some((place, id));
            }
            place = Hangs::from(id, !order.follows(key, held));
        }
    }

    /// Whether `tree` holds a record under `key`, read in `order`.
    #[cfg(any(test, feature = "advanced-history"))]
    pub(crate) fn holds_key(&self, tree: &Tree, order: Order, key: u64) -> bool {
        self.place_of(tree, order, key).is_some()
    }

    /// An answer brought the sample under `key` that `tree` holds in `order`, whichever way it came first,
    /// having lost something right before it where `loose` says so, and `before` is what the answers said
    /// of it until now: whether this is the first answer that brought it, and the first to say that nothing
    /// is missing there where one before did not.
    #[cfg(feature = "advanced-history")]
    pub(crate) fn answered(
        &mut self,
        tree: &Tree,
        (order, key): (Order, u64),
        loose: bool,
        before: Option<Answered>,
    ) -> (bool, bool) {
        let Some((_, id)) = self.place_of(tree, order, key) else {
            return (false, false);
        };
        let record = at(self.area, id);
        let before = before.unwrap_or_else(|| answered(record));
        let now = match before {
            Answered::Linked => Answered::Linked,
            _ if loose => Answered::Loose,
            _ => Answered::Linked,
        };
        mark_answered(record, now);
        let mended = before == Answered::Loose && now == Answered::Linked;
        (before == Answered::Not, mended)
    }

    /// Run `with` over each record `tree` holds, in `order`.
    // Out of line, as [`Self::each_note`] is: each walk of them all had it laid out for its own.
    #[cfg(feature = "advanced-history")]
    #[inline(never)]
    fn each_held(&self, tree: &Tree, order: Order, with: &mut dyn FnMut(NonNull<Record>)) {
        let mut next = self.first(tree, order);
        while let Some((key, id)) = next {
            with(at(self.area, id));
            let (mut below, mut after) = (tree.root, None);
            while let Some(id) = below {
                let held = self.key_at(id, order);
                below = if order.follows(key, held) {
                    after = Some((held, id));
                    back_of(self.area, id)
                } else {
                    Chain::next(self.area, id)
                };
            }
            next = after;
        }
    }

    /// Whether the last sample `tree` holds before the time `time` came live, and no answer brought it.
    #[cfg(all(feature = "advanced-history", feature = "engine-host"))]
    pub(crate) fn is_past_live(&self, tree: &Tree, time: u64) -> bool {
        let (mut below, mut before) = (tree.root, None);
        while let Some(id) = below {
            below = if Order::Time.follows(self.key_at(id, Order::Time), time) {
                before = Some(id);
                Chain::next(self.area, id)
            } else {
                back_of(self.area, id)
            };
        }
        before.is_some_and(|id| answered(at(self.area, id)) == Answered::Not)
    }

    /// Each sample `tree` holds by its time is to be brought by an answer again ([`Self::answered`]).
    #[cfg(feature = "advanced-history")]
    pub(crate) fn unanswered(&mut self, tree: &Tree) {
        self.each_held(tree, Order::Time, &mut |record| {
            mark_answered(record, Answered::Not);
        });
    }

    /// What the answers said of the samples `tree` holds, taken together: that something is missing before
    /// one of them, or before none, or nothing where they brought none. With it the time of the last up to
    /// which they said of each that nothing is missing before it, `None` where they did not of the first.
    // Out of line: whoever asks for either has the tree walked by this one body.
    #[cfg(all(feature = "advanced-history", feature = "engine-host"))]
    #[inline(never)]
    pub(crate) fn all_answered(&self, tree: &Tree, order: Order) -> (Answered, Option<u64>) {
        let (mut all, mut last, mut joined) = (Answered::Not, None, true);
        self.each_held(tree, order, &mut |record| {
            let one = answered(record);
            joined &= one == Answered::Linked;
            if joined {
                // SAFETY: a record of the hold-back's, kept while its tree names it.
                last = Some(unsafe { Record::keys(record) }.1);
            }
            if one != Answered::Not && all != Answered::Loose {
                all = one;
            }
        });
        (all, last)
    }

    /// Whether an answer that begins with the sample of the time `time` says nothing of what lay before that:
    /// some of `tree` an answer brought from the first on is older, and none said yet that nothing is
    /// missing before this one.
    #[cfg(all(feature = "advanced-history", feature = "engine-host"))]
    pub(crate) fn begins_past(&self, tree: &Tree, time: u64) -> bool {
        self.first_answered(tree).is_some_and(|first| first < time)
            && (self.place_of(tree, Order::Time, time))
                .is_none_or(|(_, id)| answered(at(self.area, id)) != Answered::Linked)
    }

    /// The time of the first record of `tree`, where an answer brought it and nothing is missing before it
    /// ([`Self::answered`]).
    #[cfg(feature = "advanced-history")]
    pub(crate) fn first_answered(&self, tree: &Tree) -> Option<u64> {
        let (time, id) = self.first(tree, Order::Time)?;
        (answered(at(self.area, id)) == Answered::Linked).then_some(time)
    }

    /// Whether `name` is the first the notes from `first` on were given, and the samples of that run came in
    /// the order of their times, one publisher's alone.
    #[cfg(feature = "advanced-history")]
    pub(crate) fn is_first_noted(&self, first: NonZeroU32, name: u64) -> bool {
        // SAFETY: the first block's first note, written with its count, read alone.
        unsafe {
            let words = self.notes_at(first);
            let anyhow = NONE_WENT | GOES_ON | OWN_GOES_ON;
            words.add(1).read() as u32 != 0 && words.add(NOTES_HEAD).read() & !anyhow == name
        }
    }

    /// Hold `sample` in `tree`, after every record of it whose key read in `order` is at most its own:
    /// `false` when the arena has no block free that holds it.
    pub(crate) fn hold_in(
        &mut self,
        tree: &mut Tree,
        order: Order,
        sample: &SampleRef<'_>,
    ) -> bool {
        let Some((id, room)) = Record::bytes(sample, 0).and_then(|bytes| take(self.table(), bytes))
        else {
            return false;
        };
        // SAFETY: the block was taken for this record, and nothing else reaches it until it is
        // linked.
        if !unsafe { Record::write(at(self.area, id), room, sample, 0) } {
            self.let_go(Kept(id));
            return false;
        }
        let key = self.key_at(id, order);
        let mut place = Hangs::ROOT;
        let mut below = self.hanging(tree, place);
        while let Some(held) = below.filter(|&held| rank(held) > rank(id)) {
            place = Hangs::from(held, !order.follows(key, self.key_at(held, order)));
            below = self.hanging(tree, place);
        }
        self.hang(tree, place, Some(id));
        // What hung there is parted by the key: each record goes with its own side to the end of the
        // record's before it or after it, and the way on is its other side.
        let (mut before, mut after) = (Hangs::from(id, false), Hangs::from(id, true));
        while let Some(held) = below {
            let follows = order.follows(key, self.key_at(held, order));
            let end = if follows { &mut after } else { &mut before };
            self.hang(tree, *end, below);
            *end = Hangs::from(held, !follows);
            below = self.hanging(tree, *end);
        }
        self.hang(tree, before, None);
        self.hang(tree, after, None);
        tree.len = tree.len.wrapping_add(1);
        true
    }

    /// Take the record `id`, which hangs at `place`, out of `tree`: the two sides it had hang there
    /// joined, all of the one before all of the other.
    // Out of line: a hand-on and a replaced sample leave their tree through this one body.
    #[inline(never)]
    fn unhang(&mut self, tree: &mut Tree, (mut place, id): (Hangs, NonZeroU32)) -> Kept {
        let mut before = back_of(self.area, id);
        let mut after = Chain::next(self.area, id);
        while let (Some(one), Some(other)) = (before, after) {
            let earlier = rank(one) > rank(other);
            let higher = if earlier { one } else { other };
            self.hang(tree, place, Some(higher));
            place = Hangs::from(higher, earlier);
            let side = if earlier { &mut before } else { &mut after };
            *side = self.hanging(tree, place);
        }
        self.hang(tree, place, before.or(after));
        tree.len = tree.len.wrapping_sub(1);
        Kept(id)
    }

    /// Take the first record out of `tree`, kept apart from every tree by the token answered.
    pub(crate) fn take_first(&mut self, tree: &mut Tree) -> Option<Kept> {
        let first = self.first_place(tree)?;
        Some(self.unhang(tree, first))
    }

    /// Take the record held under `key`, read in `order`, out of `tree`, as [`Self::take_first`].
    pub(crate) fn take_at(&mut self, tree: &mut Tree, order: Order, key: u64) -> Option<Kept> {
        let place = self.place_of(tree, order, key)?;
        Some(self.unhang(tree, place))
    }

    /// How much of the share `tree` holds, about: as if each record were as long as its root, one of
    /// them drawn at random ([`rank`]).
    pub(crate) fn weight(&self, tree: &Tree) -> usize {
        let Some(root) = tree.root else {
            return 0;
        };
        // SAFETY: a record of the hold-back's, whose block stands while its tree names it, and no
        // operation runs meanwhile.
        let one = unsafe { self.table.as_ref().bytes_of(at(self.area, root).cast()) };
        one.saturating_mul(tree.len())
    }

    /// Let go of the newest sample but one of those `tree` holds, read in `order`, and the one under
    /// `key`, where one is named, which it does not hold: the key of what went, `key` itself where
    /// that is the one, and whether an answer had brought it ([`Self::answered`]), as which none of
    /// `key` is told. `None` where there is no such sample.
    pub(crate) fn let_go_newest_but_one(
        &mut self,
        tree: &mut Tree,
        order: Order,
        key: Option<u64>,
    ) -> Option<(u64, bool)> {
        let (mut before, mut last) = (None, tree.root?);
        while let Some(after) = Chain::next(self.area, last) {
            (before, last) = (Some(last), after);
        }
        if let Some(mut id) = back_of(self.area, last) {
            while let Some(after) = Chain::next(self.area, id) {
                id = after;
            }
            before = Some(id);
        }
        let last = self.key_at(last, order);
        let before = before.map(|id| self.key_at(id, order));
        let goes = match key {
            Some(key) if order.follows(last, key) => last,
            Some(key) => before
                .filter(|&before| order.follows(key, before))
                .unwrap_or(key),
            None => before?,
        };
        #[cfg_attr(not(feature = "advanced-history"), allow(unused_mut))]
        let mut brought = false;
        if let Some(kept) = self.take_at(tree, order, goes) {
            #[cfg(feature = "advanced-history")]
            {
                brought = self.answer_of(&kept) != Answered::Not;
            }
            self.let_go(kept);
        }
        Some((goes, brought))
    }

    /// What the answers said of the record `kept` holds ([`Self::answered`]).
    #[cfg(feature = "advanced-history")]
    pub(crate) fn answer_of(&self, kept: &Kept) -> Answered {
        answered(at(self.area, kept.0))
    }

    /// The key `order` reads off the record `kept` holds.
    pub(crate) fn key_of(&self, kept: &Kept, order: Order) -> u64 {
        self.key_at(kept.0, order)
    }

    /// Let every record of `tree` go: the source that held them goes.
    #[cfg(feature = "advanced-retention")]
    pub(crate) fn let_go_all(&mut self, tree: &mut Tree) {
        while let Some(kept) = self.take_first(tree) {
            self.let_go(kept);
        }
    }

    /// Let the record `kept` holds go.
    pub(crate) fn let_go(&mut self, kept: Kept) {
        // SAFETY: the record's block was taken by [`Self::hold_in`] and left its tree with the
        // token, given up here.
        unsafe { give(self.table(), kept.0) };
    }

    /// The record of `tree` at `id`, read where it lies for as long as the tree is borrowed: a
    /// test's look at what a tree holds, as the machine reads a record only as it hands it on.
    #[cfg(test)]
    pub(crate) fn record_in<'c>(&self, _tree: &'c Tree, id: NonZeroU32) -> SampleRef<'c> {
        // SAFETY: a record the tree holds while it is borrowed.
        unsafe { Record::view(at(self.area, id)) }
    }

    /// The record `kept` holds, read where it lies for as long as the token is borrowed: its
    /// holder's alone, so it is read with nothing else held.
    pub(crate) fn read<'k>(&self, kept: &'k Kept) -> SampleRef<'k> {
        // SAFETY: a record its token keeps while it is borrowed.
        unsafe { Record::view(at(self.area, kept.0)) }
    }
}

/// A record kept apart from every source's tree, held by this token alone: what a drain took out
/// of its source's tree, until its host handed it on. Read only through it ([`Held::read`]) and
/// let go of by giving it up ([`Held::let_go`]).
#[must_use = "a kept record is let go of, or its block stays taken"]
pub(crate) struct Kept(NonZeroU32);

/// Which number of its records orders what one source holds: a sample's sequence number, or its
/// timestamp's time.
#[derive(Clone, Copy)]
pub(crate) enum Order {
    Sn,
    #[cfg(feature = "advanced-history")]
    Time,
}

impl Order {
    /// Whether two keys read in this order are one place in it: one sequence number, whatever the
    /// stamps beside it.
    fn same(self, one: u64, other: u64) -> bool {
        match self {
            Self::Sn => one as u32 == other as u32,
            #[cfg(feature = "advanced-history")]
            Self::Time => one == other,
        }
    }

    /// Whether the key `later` comes after `earlier` read in this order: a sequence number on its
    /// ring ([`sn_follows`]), so samples held across `u32::MAX` keep the order their source sent
    /// them in; a time as a plain number.
    pub(crate) fn follows(self, earlier: u64, later: u64) -> bool {
        match self {
            // The two keys were read off a record's `u32` (`Held::key_at`).
            Self::Sn => sn_follows(earlier as u32, later as u32),
            #[cfg(feature = "advanced-history")]
            Self::Time => later > earlier,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::advanced_cache::records::tests::{block_holding, Span as Memory};
    use alloc::vec::Vec;
    use wz_session_core::reliability::Reliability;
    use wz_session_core::sample::{QosLevel, SampleKind, SourceInfo};

    /// The block a sample [`numbered`] makes takes.
    fn block() -> usize {
        block_holding(&numbered(1).record())
    }

    /// An arena of some bytes of blocks, and the share over it.
    struct Span {
        _memory: Memory,
        share: alloc::boxed::Box<Option<CacheTable>>,
    }

    impl Span {
        /// A share whose blocks are `blocks` bytes.
        fn of(blocks: usize) -> Self {
            let mut memory = Memory::of_blocks(blocks);
            let table = memory.table();
            Self {
                _memory: memory,
                share: alloc::boxed::Box::new(Some(table)),
            }
        }

        /// The hold-back over the share.
        fn held(&mut self) -> Held {
            // SAFETY: the share stays in its box, reached by nothing but the hold-back, while the
            // span stands.
            unsafe { Held::over(&mut self.share) }.expect("a share")
        }
    }

    impl Held {
        /// How many bytes of the share no record holds.
        fn free(&self) -> usize {
            // SAFETY: no operation of the hold-back runs meanwhile.
            unsafe { self.table.as_ref() }.free_bytes()
        }
    }

    /// A sample on `k/a` numbered `sn` by one publisher, one byte of payload.
    fn numbered(sn: u32) -> wz_session_core::sample::Sample {
        let mut sample = wz_session_core::sample::Sample::new_put("k/a", alloc::vec![sn as u8]);
        sample.source_info = Some(SourceInfo::new(&[0x02], 7, sn));
        sample
    }

    /// Hold `sample` in `tree` by its sequence number.
    fn hold(held: &mut Held, tree: &mut Tree, sample: &wz_session_core::sample::Sample) -> bool {
        held.hold_in(tree, Order::Sn, &sample.record())
    }

    /// The sequence numbers `tree` hands on, first to last, each record let go as it goes.
    fn handed(held: &mut Held, tree: &mut Tree) -> Vec<u64> {
        let mut sns = Vec::new();
        while let Some(kept) = held.take_first(tree) {
            sns.push(held.key_of(&kept, Order::Sn));
            held.let_go(kept);
        }
        sns
    }

    /// A share of none makes no hold-back. Turned red by a hold-back over nothing.
    #[test]
    fn a_share_of_none_makes_no_hold_back() {
        // SAFETY: the share is the test's and holds no arena.
        assert!(unsafe { Held::over(&mut None) }.is_none());
    }

    /// The newest record but one goes, whichever way the records hang, the one to be held counted among
    /// them. Turned red by the last let go of, or by one before the one that is to go.
    #[test]
    fn the_newest_but_one_goes() {
        let cases: [(&[u32], Option<u64>, Option<u64>); 8] = [
            (&[], Some(1), None),
            (&[1], None, None),
            (&[1, 2, 3, 4], None, Some(3)),
            (&[1, 2, 3, 4], Some(5), Some(4)),
            (&[1, 2, 3, 5], Some(4), Some(4)),
            (&[1, 2, 4, 6], Some(3), Some(4)),
            (&[7], Some(3), Some(3)),
            (&[u32::MAX, 0], Some(1), Some(0)),
        ];
        for (numbers, key, went) in cases {
            for backwards in [false, true] {
                let mut span = Span::of(8 * block());
                let (mut held, mut tree) = (span.held(), Tree::default());
                let mut order = numbers.to_vec();
                if backwards {
                    order.reverse();
                }
                for sn in order {
                    assert!(hold(&mut held, &mut tree, &numbered(sn)));
                }
                let gone = held
                    .let_go_newest_but_one(&mut tree, Order::Sn, key)
                    .map(|(gone, _)| gone);
                assert_eq!(gone, went, "{numbers:?} and {key:?}");
                let stays = numbers.iter().map(|sn| u64::from(*sn));
                let stays: Vec<u64> = stays.filter(|sn| went != Some(*sn)).collect();
                assert_eq!(
                    handed(&mut held, &mut tree),
                    stays,
                    "{numbers:?} and {key:?}"
                );
                assert_eq!(held.free(), 8 * block(), "every record was let go");
            }
        }
    }

    /// A held record reads back every part it came with, its key included, and is reached by its
    /// number and by its time alike. Turned red by a part the hold drops, or a key read from
    /// another's place.
    #[test]
    fn a_held_record_reads_back_whole() {
        let mut span = Span::of(1024);
        let mut held = span.held();
        let zid = [0xA5u8; 16];
        let source = SourceInfo::new(&zid, 9, 41);
        let payload = [0x5Au8; 150];
        let key = "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES);
        let view = SampleRef {
            attachment: Some(b"att"),
            timestamp: Some((0x1234_5678_9ABC_DEF0, &zid[..])),
            source_info: Some(source.view()),
            encoding: Some((5, Some(b"schema"))),
            qos: Some(QosLevel::from_raw(3)),
            ..SampleRef::new(&key, &payload, SampleKind::Put, Reliability::BestEffort)
        };
        let mut tree = Tree::default();
        assert!(held.hold_in(&mut tree, Order::Sn, &view));
        let (sn, id) = held.first(&tree, Order::Sn).expect("a held record");
        assert_eq!(sn, numbered_key(41, 0x1234_5678_9ABC_DEF0));
        #[cfg(feature = "advanced-history")]
        assert_eq!(
            held.first(&tree, Order::Time),
            Some((0x1234_5678_9ABC_DEF0, id))
        );
        let record = held.record_in(&tree, id);
        assert_eq!((record.keyexpr, record.payload), (&key[..], &payload[..]));
        assert_eq!(record.attachment, Some(&b"att"[..]));
        assert_eq!(record.encoding, Some((5, Some(&b"schema"[..]))));
        assert_eq!(record.timestamp, Some((0x1234_5678_9ABC_DEF0, &zid[..])));
        let source = record.source_info.expect("the record keeps its source");
        assert_eq!((source.eid(), source.sn()), (9, 41));
        assert_eq!(record.qos.map(|qos| qos.raw), Some(3));
        assert!(matches!(record.reliability, Reliability::BestEffort));
        assert!(matches!(record.kind, SampleKind::Put));
    }

    /// A sample too long for the bytes free is refused, takes none and lets no held record go.
    /// Turned red by a hold that frees a record for room.
    #[test]
    fn a_sample_too_long_for_the_free_bytes_is_refused_and_takes_none() {
        let mut span = Span::of(2 * block());
        let mut held = span.held();
        let mut tree = Tree::default();
        assert!(hold(&mut held, &mut tree, &numbered(1)));
        let free = held.free();
        let long = wz_session_core::sample::Sample::new_put("k/a", alloc::vec![0u8; block()]);
        assert!(!hold(&mut held, &mut tree, &long));
        assert_eq!(held.free(), free, "nothing taken");
        assert_eq!(handed(&mut held, &mut tree), [1], "the held record stays");
        assert_eq!(held.free(), 2 * block(), "every block comes back");
    }

    /// Two sources' held samples, taken as they arrived, are handed per source in sequence order:
    /// each source's tree holds its own records alone. Turned red by a tree linked out of key
    /// order, or one walked past another source's record.
    #[test]
    fn two_sources_interleaved_are_handed_each_in_its_order() {
        let mut span = Span::of(8 * block());
        let mut held = span.held();
        let (mut a, mut b) = (Tree::default(), Tree::default());
        for (in_a, sn) in [
            (true, 5),
            (false, 2),
            (true, 3),
            (false, 9),
            (true, 4),
            (false, 1),
        ] {
            let tree = if in_a { &mut a } else { &mut b };
            assert!(hold(&mut held, tree, &numbered(sn)));
        }
        assert_eq!((a.len(), b.len()), (3, 3));
        assert!(held.holds_key(&b, Order::Sn, 9), "found in its own tree");
        assert!(!held.holds_key(&a, Order::Sn, 9), "and not in the other's");
        assert_eq!(handed(&mut held, &mut a), [3, 4, 5]);
        assert_eq!(handed(&mut held, &mut b), [1, 2, 9]);
        assert_eq!(held.free(), 8 * block(), "every record was let go");
    }

    /// Room taken among held records is its taker's to its last byte, whatever is written there: the
    /// records beside it are let go of, before it and after it, and their blocks join and are taken
    /// again. Turned red by room that starts at its block's head, whose size the arena reads of what
    /// the taker wrote.
    #[test]
    fn room_taken_among_held_records_leaves_the_blocks_beside_it_whole() {
        const ROOM: usize = 5 * GRANULE;
        let mut span = Span::of(8 * block() + ROOM + GRANULE);
        let mut held = span.held();
        let whole = held.free();
        for fill in [0u8, 0xA5, 0xFF] {
            let mut tree = Tree::default();
            for sn in 1..=3 {
                assert!(hold(&mut held, &mut tree, &numbered(sn)));
            }
            let room = held.take_room(ROOM).expect("room of the arena");
            assert!((room.as_ptr() as usize).is_multiple_of(GRANULE));
            // SAFETY: so many bytes, the test's alone.
            unsafe { room.write_bytes(fill, ROOM) };
            for sn in 4..=6 {
                assert!(hold(&mut held, &mut tree, &numbered(sn)));
            }
            assert_eq!(handed(&mut held, &mut tree), [1, 2, 3, 4, 5, 6]);
            assert_eq!(held.free(), whole - ROOM - GRANULE, "all but the room");
            // SAFETY: as above.
            let bytes = unsafe { core::slice::from_raw_parts(room.as_ptr(), ROOM) };
            assert!(bytes.iter().all(|&byte| byte == fill), "the taker's alone");
            // SAFETY: the room's block, taken once and read no more.
            unsafe { held.table().give(room.sub(GRANULE)) };
            assert_eq!(held.free(), whole);
        }
    }

    /// Room taken of the share is no sample's for as long as the share stands: a sample is too long
    /// for it once it is longer than each part the rooms leave, however many bytes they leave
    /// together, and one as long as such a part is held once the others left theirs. Turned red by
    /// the share's whole length read, or the sum of what is left.
    #[test]
    fn a_sample_is_too_long_for_a_share_by_the_longest_part_its_rooms_leave() {
        const ROOM: usize = 5 * GRANULE;
        let of_blocks = |blocks: usize| {
            let mut sample = numbered(1);
            sample.payload = alloc::vec![0u8; 1 + (blocks - 1) * block()].into();
            sample
        };
        let outgrown = |held: &Held, blocks, rooms: &[NonNull<u8>]| {
            held.is_outgrown_by(&of_blocks(blocks).record(), rooms.iter().copied())
        };
        for before in [3, 5] {
            let mut span = Span::of(8 * block() + ROOM + GRANULE);
            let mut held = span.held();
            assert!(!outgrown(&held, 8, &[]), "with no room taken, the whole");
            let mut tree = Tree::default();
            for sn in 1..=before {
                assert!(hold(&mut held, &mut tree, &numbered(sn)));
            }
            let room = held.take_room(ROOM).expect("room of the arena");
            assert!(!outgrown(&held, 5, &[room]), "five blocks lie together");
            assert!(outgrown(&held, 6, &[room]), "eight, but no six together");
            assert_eq!(handed(&mut held, &mut tree).len(), before as usize);
            assert_eq!(held.free(), 8 * block(), "CONTROL: all but the room");
            assert!(!hold(&mut held, &mut tree, &of_blocks(6)), "as it says");
            assert!(hold(&mut held, &mut tree, &of_blocks(5)), "as it says");
        }
    }

    /// A source let go of frees its tree's records once, and the other source's tree stands.
    /// Turned red by a record of the tree left held, or one of another tree let go with it.
    #[cfg(feature = "advanced-retention")]
    #[test]
    fn a_source_let_go_of_frees_its_trees_records_once() {
        let mut span = Span::of(8 * block());
        let mut held = span.held();
        let (mut gone, mut stays) = (Tree::default(), Tree::default());
        for sn in [3, 1, 2] {
            assert!(hold(&mut held, &mut gone, &numbered(sn)));
        }
        assert!(hold(&mut held, &mut stays, &numbered(7)));
        held.let_go_all(&mut gone);
        assert_eq!(gone.len(), 0);
        assert!(held.first(&gone, Order::Sn).is_none());
        let one = 7 * block();
        assert_eq!(held.free(), one, "only the other source's record stands");
        assert_eq!(handed(&mut held, &mut stays), [7]);
    }

    /// A record taken out of its tree is held by its token and reads back unchanged through it
    /// while other records are taken and given beside it; its block comes back once it is let go
    /// of. Turned red by a take that reuses a kept record's block, or an unlink that leaves the
    /// record in its tree.
    #[test]
    fn a_kept_record_reads_back_unchanged_while_others_are_taken_and_given() {
        let mut span = Span::of(4 * block());
        let mut held = span.held();
        let mut tree = Tree::default();
        assert!(hold(&mut held, &mut tree, &numbered(1)));
        let kept = held.take_first(&mut tree).expect("the record is held");
        assert_eq!(tree.len(), 0, "the record left its tree");
        let mut written = 0;
        for sn in 2..40 {
            if hold(&mut held, &mut tree, &numbered(sn)) {
                written += 1;
                let (_, id) = held.first(&tree, Order::Sn).expect("just held");
                let gone = held.take_first(&mut tree).expect("just held");
                assert_eq!(gone.0, id);
                held.let_go(gone);
            }
        }
        assert!(
            written >= 6,
            "CONTROL: records were taken and given beside the kept one"
        );
        assert_eq!(held.free(), 3 * block(), "the kept record's block is taken");
        let read = held.read(&kept);
        assert_eq!((read.keyexpr, read.payload), ("k/a", &[1u8][..]));
        held.let_go(kept);
        assert_eq!(held.free(), 4 * block(), "let go of, its block comes back");
    }

    /// What a tree holds under every key, whatever order they came in, were replaced in and were let go
    /// of in, is what a sorted map of the same keys holds: each found, the first the least, and the rest
    /// left whole by one taken out from any place. No way through it is longer than its bound for as many
    /// records. Turned red by a side hung in the other's place, a side lost as a record is taken out, or
    /// a record that hangs from one of a lower rank.
    #[test]
    fn a_tree_holds_what_a_sorted_map_does_whatever_the_order() {
        const HELD: u32 = 600;
        /// Read every record of `tree` below `place`: how many, and the longest way to one.
        fn below(held: &Held, tree: &Tree, place: Hangs, most: u32) -> (usize, usize) {
            let Some(id) = held.hanging(tree, place) else {
                return (0, 0);
            };
            assert!(rank(id) < most || most == u32::MAX, "the higher first");
            let sides =
                [false, true].map(|after| below(held, tree, Hangs::from(id, after), rank(id)));
            (1 + sides[0].0 + sides[1].0, 1 + sides[0].1.max(sides[1].1))
        }
        let mut random = 0x2545_F491u32;
        let mut next = move |bound: u32| {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            random % bound
        };
        /// The next number to hold, of how many were held and one drawn.
        type Next = fn(u32, u32) -> u32;
        let orders: [(&str, Next); 3] = [
            ("ascending", |at, _| at),
            ("descending", |at, _| HELD - 1 - at),
            ("mixed", |_, drawn| drawn),
        ];
        for (named, order) in orders {
            let long = block_holding(&numbered(u32::MAX).record());
            let mut span = Span::of(HELD as usize * long);
            let mut held = span.held();
            let whole = held.free();
            let mut tree = Tree::default();
            let mut map = std::collections::BTreeMap::new();
            // Across the wrap of the ring, which the map counts from its start.
            let start = u32::MAX - HELD / 2;
            for at in 0..HELD {
                let place = order(at, next(HELD));
                let sn = start.wrapping_add(place);
                let gone = held.take_at(&mut tree, Order::Sn, u64::from(sn));
                assert_eq!(gone.is_some(), map.insert(place, sn).is_some(), "{named}");
                if let Some(gone) = gone {
                    held.let_go(gone);
                }
                assert!(hold(&mut held, &mut tree, &numbered(sn)));
                assert_eq!(tree.len(), map.len());
            }
            let (count, longest) = below(&held, &tree, Hangs::ROOT, u32::MAX);
            assert_eq!(count, map.len(), "{named}");
            assert!(longest <= 32, "{named}: {longest}");
            for _ in 0..HELD / 2 {
                let place = next(HELD);
                let sn = u64::from(start.wrapping_add(place));
                assert_eq!(
                    held.holds_key(&tree, Order::Sn, sn),
                    map.contains_key(&place)
                );
                let gone = held.take_at(&mut tree, Order::Sn, sn);
                assert_eq!(gone.is_some(), map.remove(&place).is_some(), "{named}");
                if let Some(gone) = gone {
                    assert_eq!(held.key_of(&gone, Order::Sn) as u32, sn as u32);
                    held.let_go(gone);
                }
                assert_eq!(below(&held, &tree, Hangs::ROOT, u32::MAX).0, map.len());
            }
            assert!(map.len() > 100, "CONTROL: {}", map.len());
            let left: Vec<u32> = handed(&mut held, &mut tree)
                .into_iter()
                .map(|sn| sn as u32)
                .collect();
            assert_eq!(left, map.into_values().collect::<Vec<_>>(), "{named}");
            assert_eq!(held.free(), whole, "every block comes back");
        }
    }

    /// Of each name noted every time between two that came is found, in the order either cache answers
    /// in, and none of another name of its key or beside them, up to half the share, in few blocks
    /// however many they are; the blocks come back with the latest time handed on. One more time of a
    /// name takes no more room. Turned red by a note that writes past its block, by a search that leaves
    /// its way, or by a note for each time.
    #[cfg(feature = "advanced-history")]
    #[test]
    fn a_name_noted_is_found_between_its_times_until_the_notes_are_let_go_of() {
        for blocks in [40 * block(), 4000 * block()] {
            let mut span = Span::of(blocks);
            let mut held = span.held();
            let mut tree = Tree::default();
            assert!(hold(&mut held, &mut tree, &numbered(7)));
            let whole = held.free();
            let first = held.first_notes().expect("room for the notes");
            // Two answerers of each key.
            let name = |nth: u64| {
                let answerer = answerer_of_notes((&[1, 2], 1 + (nth % 2) as u32));
                name_of_notes(&alloc::format!("demo/{}", nth / 2), answerer)
            };
            let at = |nth: u64| 100 * nth + 50;
            let mut noted = 0;
            while held.note(first, (name(noted), at(noted)), false, false, false) {
                noted += 1;
            }
            assert!(whole - held.free() < blocks / 2 + blocks / 16 + GRANULE);
            assert!(noted > 5, "CONTROL: {noted}");
            let taken = held.free();
            let all = at(noted);
            held.passed(first, all);
            NOTES_READ.with(|read| read.set(0));
            let seen = |held: &Held, nth, time| held.seen(first, (name(nth), time), false, false);
            for nth in 0..noted {
                let latest_first = nth % 3 == 0;
                let to = |by: u64| {
                    if latest_first {
                        at(nth) - by
                    } else {
                        at(nth) + by
                    }
                };
                for by in [5, 9] {
                    assert_eq!(seen(&held, nth, to(by)), Seen::New);
                    assert!(held.note(first, (name(nth), to(by)), false, false, false));
                }
                for by in [0, 3, 9] {
                    assert_eq!(seen(&held, nth, to(by)), Seen::Again, "{nth}, {by}");
                }
                assert_eq!(seen(&held, nth, to(10)), Seen::New);
                let live = |time| held.seen(first, (name(nth), time), true, false);
                // It names neither of the two that answer on its key.
                let alone = nth + 1 == noted && nth % 2 == 0;
                let met = if alone { Seen::Again } else { Seen::Unsure };
                assert_eq!((live(to(3)), live(to(10))), (met, Seen::New));
            }
            let read = NOTES_READ.with(core::cell::Cell::get) as u64;
            assert!(read < 14 * 16 * noted, "{read} blocks for {noted} names");
            assert_eq!(held.free(), taken, "no more room");
            // Of a name not noted, nothing past the latest handed on is taken to have been.
            let unnoted = |time| held.seen(first, (name(noted + 1), time), false, true);
            assert_eq!((unnoted(all), unnoted(all + 1)), (Seen::Unsure, Seen::New));
            assert_eq!(seen(&held, noted + 1, 70), Seen::New);
            // One more inside what came is another publisher's under the same name, but where answers
            // bring one again.
            for (repeats, met) in [(true, Seen::Again), (false, Seen::Unsure)] {
                assert!(held.note(first, (name(1), at(1) + 4), false, repeats, false));
                assert_eq!(seen(&held, 1, at(1) + 4), met);
            }
            assert!(held.note(first, (name(noted - 1), all + 1), false, true, false));
            assert_eq!(seen(&held, noted - 1, all + 1), Seen::Known, "none went");
            assert_eq!(held.let_go_notes(Some(first)), Some(all));
            assert_eq!(held.free(), whole, "every block comes back");
            assert_eq!(
                handed(&mut held, &mut tree),
                [7],
                "the held record is whole"
            );
        }
    }

    /// Of many notes those that begin before a time stay, each found as before and no answer going on with
    /// it, and the others are let go of: whether any stays is told, and the earliest. Turned red by a note
    /// that took another's place and is looked for no more, or by a run the next answer goes on with.
    #[cfg(all(feature = "advanced-history", feature = "engine-host"))]
    #[test]
    fn the_notes_from_before_a_time_stay_and_no_answer_goes_on_with_them() {
        let mut span = Span::of(4000 * block());
        let mut held = span.held();
        let whole = held.free();
        let first = held.first_notes().expect("room for the notes");
        let name = |nth: u64| name_of_notes(&alloc::format!("demo/{nth}"), 0);
        // Every other name is noted late.
        let at = |nth: u64| 1_000 * (nth % 2) + 10 * nth + 10;
        const NAMES: u64 = 90;
        for nth in 0..NAMES {
            for by in [0, 3] {
                assert!(held.note(first, (name(nth), at(nth) + by), false, true, true));
            }
        }
        assert_eq!(held.earliest_noted(first), at(0));
        assert!(held.keep_notes_before(first, 1_000));
        for nth in 0..NAMES {
            let seen = held.seen(first, (name(nth), at(nth) + 2), false, false);
            let stays = nth % 2 == 0;
            assert_eq!(seen, if stays { Seen::Known } else { Seen::New }, "{nth}");
        }
        assert!(held.note(first, (name(0), at(0) + 8), false, true, true));
        let between = held.seen(first, (name(0), at(0) + 5), false, false);
        assert_eq!(between, Seen::New, "another answer's run");
        assert!(!held.keep_notes_before(first, at(0)), "none is left");
        assert_eq!(held.let_go_notes(Some(first)), None);
        assert_eq!(held.free(), whole, "every block comes back");
    }

    /// Two answers of one cache, one after the other or beside each other in every order their samples can
    /// come in, each having lost any of them: a sample is noted as come where one of the two brought it, and
    /// in no other case, whichever way the cache answers and whether a get of the source's own is one of the
    /// two. Turned red by a run that grows past what an answer lost (`Held::breaks`), by one that grows by a
    /// sample of the other answer (`goes_on`), or by a sample left out of the runs.
    #[cfg(feature = "advanced-history")]
    #[test]
    fn a_sample_is_noted_as_come_where_an_answer_brought_it_and_nowhere_else() {
        const KEPT: u32 = 4;
        let mut span = Span::of(40 * block());
        let mut held = span.held();
        let whole = held.free();
        let name = name_of_notes("demo/data", answerer_of_notes((&[1, 2], 7)));
        let (mut runs, mut several) = (0, 0);
        for latest_first in [false, true] {
            // What an answer that lost `lost` brings, and whether it goes on from the one before.
            let brings = |lost: u32| -> Vec<(u32, bool)> {
                let kept = |nth: u32| lost & 1 << nth == 0;
                let brought = (0..KEPT).filter(|&nth| kept(nth));
                brought
                    .map(|nth| {
                        let place = if latest_first { KEPT - nth } else { nth + 1 };
                        (place, nth != 0 && kept(nth - 1))
                    })
                    .collect()
            };
            for (one, other) in (0..1 << KEPT).flat_map(|a| (0..1 << KEPT).map(move |b| (a, b))) {
                let answers = [brings(one), brings(other)];
                let all = answers[0].len() + answers[1].len();
                for order in 0u32..1 << all {
                    if order.count_ones() as usize != answers[1].len() {
                        continue;
                    }
                    let first = held.first_notes().expect("room for the notes");
                    let (mut at, mut came) = ([0, 0], 0u32);
                    for step in 0..all {
                        let own = order & 1 << step != 0;
                        let nth = &mut at[usize::from(own)];
                        let (time, follows) = answers[usize::from(own)][*nth];
                        *nth += 1;
                        if !follows {
                            held.breaks(first, own);
                        }
                        assert!(held.note(first, (name, time.into()), own, true, false));
                        came |= 1 << time;
                        for time in 1..=KEPT {
                            let seen = held.seen(first, (name, time.into()), false, false);
                            assert_eq!(
                                seen == Seen::Known,
                                came & 1 << time != 0,
                                "{answers:?} by {order:b}, latest first {latest_first}: {time}"
                            );
                        }
                    }
                    // SAFETY: the first block's count.
                    several +=
                        usize::from(unsafe { held.notes_at(first).add(1).read() } as u32 > 1);
                    runs += 1;
                    held.let_go_notes(Some(first));
                }
            }
        }
        assert!(
            several > 100,
            "CONTROL: {several} of {runs} of several runs"
        );
        assert_eq!(held.free(), whole, "every block comes back");
    }

    /// Records under one key hang in the order they came. Turned red by one hung before its equal.
    #[test]
    fn records_under_one_key_keep_the_order_they_came_in() {
        let mut span = Span::of(40 * block());
        let mut held = span.held();
        let mut tree = Tree::default();
        for byte in 0..40u8 {
            let mut sample = numbered(3);
            sample.payload = alloc::vec![byte].into();
            assert!(hold(&mut held, &mut tree, &sample));
        }
        let mut bytes = Vec::new();
        while let Some(kept) = held.take_first(&mut tree) {
            bytes.push(held.read(&kept).payload[0]);
            held.let_go(kept);
        }
        assert_eq!(bytes, (0..40).collect::<Vec<u8>>());
    }
}
