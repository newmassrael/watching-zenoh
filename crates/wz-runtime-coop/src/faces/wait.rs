// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The read task's wait over a session's links and ports: what a read waits for before it steps
//! the session, put in the reader's [`WaitRows`] in place, the faces' entries first
//! ([`put_face_entries`]) and the session's own after them
//! ([`LinkSupervisor::put_session_waits`]), bounded ([`wait_bound`]) and made ([`wait_rows`]),
//! each port's entry named by its row ([`LinkWait::port_row`]).
//!
//! A module of its own so the size ledger reads it as the read task's work (the `tasks` job of
//! `deploy/size_ledger.json`), as zenoh-pico's read task waits over its peers' sockets
//! (`vendor/zenoh-pico/src/transport/unicast/read.c` @
//! `static z_result_t _z_unicast_wait_peer_event(`), while the rest of the supervisor, the
//! session's set of links, ports and dials, is the unicast transport's.

// The wait reads the supervisor's own state (its ports, the moves it counts), which is private to
// the faces module and its children.
use super::*;

/// The rows a read's waits are gathered in: `room` places for an entry at `at`, the first `len`
/// written. They own nothing: their place is their maker's ([`Self::over`]), which outlives every
/// wait made in them, so rows dropped give nothing back. The session's one reader holds them for
/// the session's life and clears them after each wait, so the next finds them empty.
pub struct WaitRows {
    at: core::ptr::NonNull<LinkWait>,
    len: u32,
    room: u32,
}

// SAFETY: the rows are the one reader's, handed to a wait and back with it, and their entries are
// plain values (`LinkWait` is `Copy`); a shared borrow reads them only.
unsafe impl Send for WaitRows {}
// SAFETY: as above.
unsafe impl Sync for WaitRows {}

impl WaitRows {
    /// The rows of `room` entries at `at`, none written.
    ///
    /// # Safety
    /// `at` is aligned for a `LinkWait` and valid for reads and writes of `room` of them for as
    /// long as these rows, or a wait gathered in them, are read, and nothing else reaches them.
    pub const unsafe fn over(at: core::ptr::NonNull<LinkWait>, room: usize) -> Self {
        // No more rows are used than are counted.
        let room = if room > u32::MAX as usize {
            u32::MAX
        } else {
            room as u32
        };
        Self { at, len: 0, room }
    }

    /// Rows for `waits` waits over a block of the heap kept for the test's life; `None` when the
    /// heap refuses it.
    #[cfg(test)]
    pub(crate) fn reserved(waits: usize) -> Option<Self> {
        let mut list = Vec::new();
        list.try_reserve_exact(waits).ok()?;
        let mut list = core::mem::ManuallyDrop::new(list);
        let at = core::ptr::NonNull::new(list.as_mut_ptr())?;
        // SAFETY: the list's block holds `waits` rows at least and is never given back.
        Some(unsafe { Self::over(at, waits) })
    }

    /// How many entries the rows hold at most.
    pub fn room(&self) -> usize {
        self.room as usize
    }

    /// Write `wait` after the last entry, or say the rows are full.
    pub fn put(&mut self, wait: LinkWait) -> bool {
        if self.len >= self.room {
            return false;
        }
        // SAFETY: `len` is below `room`, so the place is one of the rows (`Self::over`).
        unsafe { self.at.as_ptr().add(self.len()).write(wait) };
        // Below `room`, checked above.
        self.len = self.len.saturating_add(1);
        true
    }

    /// No entry written, the rows kept.
    pub fn clear(&mut self) {
        self.len = 0;
    }

    /// The entries that name a face's row let go, the others kept: what a read's next wait puts
    /// anew ([`gather_faces`]) and what it finds as it left it, in whatever order the wait between
    /// them left both.
    #[cfg(any(feature = "listen", feature = "group"))]
    fn keep_beside_faces(&mut self) {
        let mut kept = 0usize;
        for at in 0..self.len() {
            let Some(entry) = self.get(at).copied().filter(|entry| entry.face == 0) else {
                continue;
            };
            if let Some(place) = self.get_mut(kept) {
                *place = entry;
                // At most `at`, below `room`.
                kept = kept.saturating_add(1);
            }
        }
        self.truncate(kept);
    }

    /// The first `len` entries kept, the rest let go.
    pub fn truncate(&mut self, len: usize) {
        self.len = u32::try_from(len).map_or(self.len, |len| self.len.min(len));
    }
}

impl core::ops::Deref for WaitRows {
    type Target = [LinkWait];

    fn deref(&self) -> &[LinkWait] {
        // SAFETY: the first `len` rows are written, within the place `Self::over` was handed.
        unsafe { core::slice::from_raw_parts(self.at.as_ptr(), self.len as usize) }
    }
}

impl core::ops::DerefMut for WaitRows {
    fn deref_mut(&mut self) -> &mut [LinkWait] {
        // SAFETY: as `Deref`, and the rows are reached through this borrow alone.
        unsafe { core::slice::from_raw_parts_mut(self.at.as_ptr(), self.len as usize) }
    }
}

impl core::fmt::Debug for WaitRows {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        <[LinkWait] as core::fmt::Debug>::fmt(self, f)
    }
}

impl<const N: usize> PartialEq<[LinkWait; N]> for WaitRows {
    fn eq(&self, other: &[LinkWait; N]) -> bool {
        **self == *other
    }
}

impl PartialEq<Vec<LinkWait>> for WaitRows {
    fn eq(&self, other: &Vec<LinkWait>) -> bool {
        **self == **other
    }
}

/// The rows of a wait made apart from a session's room: the list's block is kept for the
/// program's life, as nothing gives it back.
impl From<Vec<LinkWait>> for WaitRows {
    fn from(list: Vec<LinkWait>) -> Self {
        let mut list = core::mem::ManuallyDrop::new(list);
        let (len, room) = (list.len(), list.capacity());
        let at = core::ptr::NonNull::from(list.as_mut_slice()).cast();
        // SAFETY: the list's block holds `room` rows, is never given back, and is reached by these
        // rows alone.
        let mut rows = unsafe { Self::over(at, room) };
        rows.len = rows.room;
        rows.truncate(len);
        rows
    }
}

// Each port's row fits the tag its wait's entry names it by (`LinkWait::port`).
#[cfg(feature = "listen")]
const _: () = assert!(ENDPOINT_TEXT_ROWS <= crate::session_drive::PORT_ROWS);

/// The rows of the ports one word of [`PortsFound`] marks.
#[cfg(feature = "listen")]
const WORD_ROWS: usize = u64::BITS as usize;

/// The words of [`PortsFound`], a bit for each row of the ports.
#[cfg(feature = "listen")]
const PORT_WORDS: usize = ENDPOINT_TEXT_ROWS.div_ceil(WORD_ROWS);

/// The ports a read's wait found ready (`LinkWait::port_row`), a bit a row, marked by the reader
/// as the wait ends and kept to the session's turn: asked by the read's accept before the ports it
/// asks at every step, the lowest row first, each until it answers that it holds no connection,
/// with no walk of the ports and nothing of the wait's buffer kept for it.
#[cfg(feature = "listen")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortsFound([u64; PORT_WORDS]);

#[cfg(feature = "listen")]
impl PortsFound {
    /// No port found.
    pub const NONE: Self = Self([0; PORT_WORDS]);

    /// Mark the port of row `row` found. A row past the ports' rows names none.
    pub fn mark(&mut self, row: usize) {
        let word = row.checked_div(WORD_ROWS).and_then(|at| self.0.get_mut(at));
        if let (Some(word), Some(bit)) = (word, row.checked_rem(WORD_ROWS)) {
            *word |= 1u64.wrapping_shl(bit as u32);
        }
    }

    /// The row of the next port to ask, the lowest marked.
    pub fn row(&self) -> Option<usize> {
        let (at, word) = self.0.iter().enumerate().find(|(_, word)| **word != 0)?;
        at.checked_mul(WORD_ROWS)?
            .checked_add(word.trailing_zeros() as usize)
    }

    /// Pass the port [`Self::row`] named: it holds no connection now.
    pub fn pass(&mut self) {
        if let Some(word) = self.0.iter_mut().find(|word| **word != 0) {
            // The lowest bit set cleared: a word not clear less one clears it and sets those below.
            *word &= word.wrapping_sub(1);
        }
    }
}

/// The rows of a session's face table a read's wait passes over ([`wait_bound`]):
/// each lent to a step of its face under way on another thread, which gives the row back once its
/// step is done. A wait on such a face's input, or a look at what its link holds, finds what that
/// step is reading, and ends at once for nothing the waiting thread may read. A session with one
/// reader lends none ([`NoRowsLent`]), and its wait reads no word.
pub trait RowsLent: Copy {
    /// Whether no row is lent.
    fn none(self) -> bool;

    /// Whether the row `at` is lent.
    fn holds(self, at: usize) -> bool;
}

/// No row lent: the wait of a session with one reader.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoRowsLent;

impl RowsLent for NoRowsLent {
    #[inline(always)]
    fn none(self) -> bool {
        true
    }

    #[inline(always)]
    fn holds(self, _at: usize) -> bool {
        false
    }
}

/// The faces a read's wait is gathered over ([`LinkSupervisor::put_session_waits`]): the session's table of
/// faces, each face whose row is lent to a step on another thread ([`RowsLent`]) passed over.
pub struct WaitedFaces<'a, P, R> {
    table: &'a P,
    lent: R,
}

impl<'a, P> WaitedFaces<'a, P, NoRowsLent> {
    /// Every face of `table`: the wait of a session with one reader.
    pub fn every(table: &'a P) -> Self {
        Self {
            table,
            lent: NoRowsLent,
        }
    }
}

impl<'a, P, R: RowsLent> WaitedFaces<'a, P, R> {
    /// The faces of `table` whose rows `lent` does not hold.
    pub fn beside(table: &'a P, lent: R) -> Self {
        Self { table, lent }
    }
}

/// The rows lent as bits of words, the row `at` the bit `at % 64` of the word `at / 64`: a row
/// past the words is not lent.
#[derive(Clone, Copy, Debug)]
pub struct LentRows<'a>(&'a [u64]);

impl<'a> LentRows<'a> {
    /// The rows whose bits `words` holds.
    pub const fn of(words: &'a [u64]) -> Self {
        Self(words)
    }
}

impl RowsLent for LentRows<'_> {
    #[inline]
    fn none(self) -> bool {
        self.0.iter().all(|word| *word == 0)
    }

    #[inline]
    fn holds(self, at: usize) -> bool {
        self.0
            .get(at / 64)
            .is_some_and(|word| (*word >> (at % 64)) & 1 != 0)
    }
}

/// What a face's row gives a read's wait ([`put_face_entries`]), read off the row's facts with nothing
/// of the session's record held ([`super::row_wait`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceEntry {
    /// The link holds input it already took from its stack: the read waits for nothing.
    Holds,
    /// Its input waits in its stack until another link gives a receive buffer back, which that
    /// link's own input wakes the read for, or until the holder of the face's place lets it go,
    /// which wakes the read: no entry, and a wait the reader gathers again, since one made once
    /// more on the same entries would not find this face's input.
    Unnamed,
    /// The link waits in its own loop: no entry, and the wait is a look.
    OwnLoop,
    /// An entry of the wait, named by the face's row (`LinkWait::face_row`), so the read steps
    /// the face a wait found ready with no list of the faces beside the wait.
    Wait {
        /// The entry.
        on: LinkWait,
        /// The time left, in milliseconds, on a timer the link's stack keeps of its own, which
        /// steps the link when it falls due whatever its input.
        #[cfg(wz_link_steps)]
        left_ms: Option<u64>,
    },
}

/// What a walk that puts the faces' entries reads of a row ([`super::read_row`]).
#[cfg(any(feature = "listen", feature = "group"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryRead {
    /// The row's place in the face table.
    pub at: usize,
    /// How often the row had told what its link waits on before its entry was read, where that alone
    /// is its entry (`RowLook::told`).
    pub told: Option<u32>,
    /// What the row gives the wait.
    pub entry: Option<FaceEntry>,
}

impl FaceEntry {
    /// The time left on a timer the link's stack keeps of its own, in microseconds: what bounds
    /// a wait on the entry beside its input. `None` for an entry that names none, and in a build
    /// whose stacks keep none.
    pub fn stack_left_us(&self) -> Option<u64> {
        #[cfg(wz_link_steps)]
        if let FaceEntry::Wait {
            left_ms: Some(left_ms),
            ..
        } = self
        {
            return Some(left_ms.saturating_mul(1_000));
        }
        None
    }

    /// What the link of the face at the row `at` gives, as its read last told it (`look`), `on`
    /// what its input is waited on by (none for a link that waits in its own loop), in the order
    /// the wait takes them. A link that owes its stack a write, or whose reader answers it had no
    /// room for, is waited on for its room as well as its input: its read goes on, so its peer's
    /// stream drains and the peer finds room for what it owes in turn. One whose reader waits for
    /// the holder of the face's place is waited on for its input alone: that holder wakes the read,
    /// and the link may have room all along. A link whose reader stopped
    /// reading it is woken by its room alone: the input it holds stays unread until the room lets
    /// the reader send what it owes, and a wait on that input would end at once.
    pub fn of(
        at: usize,
        look: WireLook,
        on: Option<WaitOn>,
        #[cfg(wz_link_steps)] left_ms: Option<u64>,
    ) -> Self {
        let on = match look {
            WireLook::HoldsInput => return FaceEntry::Holds,
            WireLook::WaitsForBuffer => return FaceEntry::Unnamed,
            look => match on {
                None => return FaceEntry::OwnLoop,
                Some(on) => match look {
                    WireLook::StoppedForRoom => LinkWait::room(on),
                    WireLook::OwesWrite | WireLook::WaitsForRoom => LinkWait::input_or_room(on),
                    _ => LinkWait::input(on),
                },
            },
        };
        // A stack timer due now is read as a link that holds input: a call over another user of
        // the same socket (its listener, a keep-alive's write) may have taken its input off the
        // port into the stack, where no wait on the port finds it, so a look of no time on the
        // port would leave it unread. quinn, at the version upstream's lock pins (0.11.12), wakes
        // a blocked reader so, on the stream's `Readable` event whichever task drove the
        // connection (`src/connection.rs`, `wake_stream(id, &mut self.blocked_readers)`).
        #[cfg(wz_link_steps)]
        if left_ms == Some(0) {
            return FaceEntry::Holds;
        }
        FaceEntry::Wait {
            on: on.of_face(at),
            #[cfg(wz_link_steps)]
            left_ms,
        }
    }
}

/// The faces' entries of a read's wait as a walk of the faces puts them in the wait's rows, after
/// what those hold already ([`gather_faces`]). One body for every read's faces: the rows' and the
/// one face's.
pub struct FacesPut<'r> {
    rows: &'r mut WaitRows,
    /// Whether the wait is bounded at a look: a link in its own loop, or an entry left out for want
    /// of room, as the read looks again rather than grow the rows the open reserved.
    look: bool,
    /// The earliest time left on a timer a link's stack keeps of its own, in microseconds,
    /// `u64::MAX` where none does.
    stack_us: u64,
}

impl<'r> FacesPut<'r> {
    /// No face's entry put in `rows` yet.
    #[inline(always)]
    fn into_rows(rows: &'r mut WaitRows) -> Self {
        Self {
            rows,
            look: false,
            stack_us: u64::MAX,
        }
    }

    /// Put what a face's row gives, `entry`, none for a row that gives the wait nothing. Whether the
    /// walk goes on: a face that holds input already ends it, as such a read waits for nothing.
    #[inline(always)]
    #[must_use]
    pub fn put(&mut self, entry: Option<FaceEntry>) -> bool {
        let Some(entry) = entry else {
            return true;
        };
        self.stack_us = entry
            .stack_left_us()
            .map_or(self.stack_us, |left| self.stack_us.min(left));
        match entry {
            FaceEntry::Holds => return false,
            // A link that waits for a buffer gives the wait no entry.
            FaceEntry::Unnamed => {}
            FaceEntry::OwnLoop => self.look = true,
            FaceEntry::Wait { on, .. } => self.look |= !self.rows.put(on),
        }
        true
    }

    /// What bounds the wait: whether it is a look, and the earliest timer of a link's stack.
    #[inline(always)]
    fn bounds(self) -> (bool, u64) {
        (self.look, self.stack_us)
    }
}

/// Put the entries `faces` give a read's wait in `rows`, after what they hold already: `None`
/// where a face holds input already, the entries put for the faces before it let go. Otherwise what
/// bounds the wait: whether it is a look, and the earliest timer of a link's stack.
pub fn put_face_entries(
    rows: &mut WaitRows,
    faces: impl IntoIterator<Item = FaceEntry>,
) -> Option<(bool, u64)> {
    let held = rows.len;
    let mut put = FacesPut::into_rows(rows);
    let whole = faces.into_iter().all(|entry| put.put(Some(entry)));
    let bounds = put.bounds();
    if !whole {
        // No more than the rows held as the walk began.
        rows.len = held;
        return None;
    }
    Some(bounds)
}

/// What the faces' entries of a read's wait were read from: how often the rows walked had told
/// what their links wait on ([`super::SiteFacts::look_row`]), and how far the walk reached. Two walks
/// that read the same read the same entries. Each row's count only grows, and a row once made stays
/// a row of its table, one whose count is still 0 naming nothing: so where the walks reach
/// equally far no row's count can fall to make up for another's that rose. The sum alone does not
/// say it, since a row the walk no longer reaches takes its count with it. A sum comes back to a
/// value it had only past 2^31 tells between two walks one after the other.
///
/// Packed to the alignment of its reach, so what holds one keeps a flag or two in the room left.
#[cfg(any(feature = "listen", feature = "group"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C, packed(2))]
pub struct FacesNamed {
    told: u32,
    rows: u16,
}

#[cfg(any(feature = "listen", feature = "group"))]
impl FacesNamed {
    /// A walk that has reached no row yet.
    pub const NO_ROW: Self = Self { told: 0, rows: 0 };
    /// A walk whose entries its counts do not tell: one that passed a row over, or met one whose
    /// entry is more than what its link waits on.
    pub const UNTOLD: Self = Self {
        told: 0,
        rows: u16::MAX,
    };

    /// The walk once it reached the row `at`, whose entry its count `told` tells, or does not.
    #[inline(always)]
    #[must_use]
    pub fn and(self, at: usize, told: Option<u32>) -> Self {
        match told {
            Some(told) if self.is_told() => Self {
                told: self.told.wrapping_add(told),
                rows: u16::try_from(at).unwrap_or(u16::MAX).saturating_add(1),
            },
            _ => Self::UNTOLD,
        }
    }

    /// Whether the walk's counts tell its entries.
    #[inline(always)]
    pub fn is_told(self) -> bool {
        self.rows != u16::MAX
    }
}

/// The faces' entries of a read's wait in `rows`, beside the session's where they are kept from the
/// wait before (`looks`), and what bounds the wait by them ([`put_face_entries`]); `None` where a
/// face holds input. `walk` is one walk of the faces, which answers what the rows told
/// ([`FacesNamed`]) and none where it met held input: handed nothing, it looks at the rows alone;
/// handed the wait's rows, it puts each row's entry there too, told with the count it was read after
/// ([`super::read_row`]). `kept` is what the entries in `rows` were read after: where a look finds
/// the same, `rows` holds the wait as it is, and no entry is read. Elsewhere, and where the session's
/// entries are put anew too, the walk puts them, so a link told anew meanwhile leaves a count the
/// next look does not find.
// One call of `walk`, in a loop that runs at most twice: its body, which reads every row, is
// written once for the look and the put.
#[cfg(any(feature = "listen", feature = "group"))]
#[inline(always)]
pub fn gather_faces(
    rows: &mut WaitRows,
    kept: &mut FacesNamed,
    looks: bool,
    mut walk: impl FnMut(Option<&mut FacesPut<'_>>) -> Option<FacesNamed>,
) -> Option<(bool, u64)> {
    const PLAIN: (bool, u64) = (false, u64::MAX);
    let mut puts = !looks;
    if puts {
        *kept = FacesNamed::UNTOLD;
        rows.clear();
    }
    loop {
        let held = rows.len;
        let mut put = if puts {
            Some(FacesPut::into_rows(rows))
        } else {
            None
        };
        let named = walk(put.as_mut());
        let Some(bounds) = put.map(FacesPut::bounds) else {
            if named.is_some_and(|named| named.is_told() && named == *kept) {
                return Some(PLAIN);
            }
            named?;
            *kept = FacesNamed::UNTOLD;
            rows.keep_beside_faces();
            puts = true;
            continue;
        };
        let Some(named) = named else {
            // No more than the rows held as the walk began.
            rows.len = held;
            return None;
        };
        if bounds == PLAIN {
            *kept = named;
        }
        return Some(bounds);
    }
}

/// What a look that asked everything a step asks and found nothing leaves for the steps after it:
/// the earliest due it read and the bits of what the session waits on in its links' marks. A step
/// reads it with no seat taken and ends by it, so it says too that nothing the look read was moved
/// since.
///
/// The due is the one word of it all: a look begun takes what was kept ([`Self::begin_look`]) before
/// it reads anything, and keeps its due ([`Self::keep`]) only where the word is still as it began;
/// a writer beside the reader's seat writes what it moves, then takes the word from either
/// ([`Self::stir`]). Each is an exchange of the one word, so one of them is first: the writer's, and
/// the look reads what it wrote; or the look's, and it keeps nothing, or what it kept is gone.
///
/// A step reads the due first, then what moves with no stir, the links' marks and the dues of the
/// links' own words, and the due once more ([`Self::stands`]): a reader that took any of those began
/// its look before, so the step finds the due gone, or finds the one that reader left.
#[cfg(any(feature = "listen", feature = "group"))]
pub struct QuietKept<W> {
    /// The earliest due, or no look kept: [`Self::ASK`] or [`Self::LOOKING`], each a due that came
    /// by every reading of a clock past 0.
    due_us: W,
    marks: crate::atomic::AtomicU32,
}

#[cfg(any(feature = "listen", feature = "group"))]
impl<W: wz_session_core::runtime_cell::WordCell> QuietKept<W> {
    /// Nothing is kept: nothing was asked yet, or something was moved since.
    const ASK: u64 = 0;
    /// A look began, and nothing was moved since.
    const LOOKING: u64 = 1;

    /// No look kept: the next step asks.
    pub fn none() -> Self {
        Self {
            due_us: W::new(Self::ASK),
            marks: crate::atomic::AtomicU32::new(0),
        }
    }

    /// Something a look reads was moved, its write made before this call, by a writer beside the
    /// seat.
    // An exchange whatever the word holds: one read as asked already may be the word before a look
    // began, by a look that read what was moved as it was.
    #[inline(always)]
    pub fn stir(&self) {
        self.due_us.fetch_and(Self::ASK, Ordering::AcqRel);
    }

    /// A read of the one who holds the seat begins: what the last look kept is this read's to move,
    /// and what was moved before is read by it.
    // One that finds the word as the last read left it finds nothing moved since.
    #[inline(always)]
    pub fn begin_look(&self) {
        let mut seen = self.due_us.load(Ordering::Acquire);
        while seen != Self::LOOKING {
            match self.due_us.compare_exchange(
                seen,
                Self::LOOKING,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return,
                Err(now) => seen = now,
            }
        }
    }

    /// Begin a read that goes on by the look of the due `due_us`: whether that look was kept still.
    #[inline(always)]
    pub fn goes_on(&self, due_us: u64) -> bool {
        self.due_us
            .compare_exchange(due_us, Self::LOOKING, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
    }

    /// Keep the due `due_us` a look read, past the last reading of the clock, where nothing was
    /// moved since it began: whether it is kept.
    #[inline(always)]
    pub fn keep(&self, due_us: u64) -> bool {
        self.due_us
            .compare_exchange(Self::LOOKING, due_us, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
    }

    /// Leave `marks`, the bits of all a look waits on, for the steps after it: before the look is
    /// kept, by the one who holds the seat.
    #[inline(always)]
    pub fn leave_marks(&self, marks: u32) {
        self.marks.store(marks, Ordering::Release);
    }

    /// The due of the look kept, one that came by every reading of a clock past 0 where none is.
    #[inline(always)]
    pub fn due_us(&self) -> u64 {
        self.due_us.load(Ordering::Acquire)
    }

    /// The bits of the last look, which stand past the look: who holds the seat knows whether they
    /// are still those of what the session waits on.
    #[inline(always)]
    pub fn marks(&self) -> u32 {
        self.marks.load(Ordering::Acquire)
    }

    /// Whether a look of the due `due_us` is kept still, asked after everything else was read.
    #[inline(always)]
    pub fn stands(&self, due_us: u64) -> bool {
        self.due_us.load(Ordering::Acquire) == due_us
    }
}

/// The bound of a read's wait over `rows`, the session's half put after the faces'
/// (`LinkSupervisor::put_session_waits`): `most_us` microseconds, at most a look where `look`;
/// bounded at nothing, a look of no time where the rows name something to look at, so what it
/// finds ready is told as any wait's is, and no wait where they name nothing (`None`). The
/// session's wake `beside` joins a wait that is made, after the rows, so it ends a sleep too;
/// refused for want of room, the wait still ends at its bound. Where rows are `lent` to steps on
/// other threads, the wake is waited on whatever the wait: their give-back ends it, and a wake
/// left out for want of room bounds it at a look.
pub fn wait_bound(
    rows: &mut WaitRows,
    lent: impl RowsLent,
    most_us: u64,
    look: bool,
    beside: Option<LinkWait>,
) -> Option<u64> {
    let mut look = look;
    let beside = if lent.none() {
        beside
    } else {
        if let Some(wake) = beside {
            look |= !rows.put(wake);
        }
        None
    };
    let us = if most_us > 0 {
        if look {
            most_us.min(LOOK_US)
        } else {
            most_us
        }
    } else if rows.is_empty() {
        return None;
    } else {
        0
    };
    if let Some(wake) = beside {
        rows.put(wake);
    }
    Some(us)
}

/// Make the wait bounded at `bound` (`wait_bound`) over `rows` with `waits`, the waits of the
/// session's stack (`SessionLinks::waits`), sleeping with `sleep` (microseconds) where the rows
/// name nothing: how many entries of `rows`, from the first, the wait found ready. A build with
/// ports or groups, the only one that reads them, has the stack move those to the front
/// (`LinkWaits::wait_ready`); one without has every entry read as found. No wait (`None`), and a
/// sleep, find nothing. Out of line: a session's open and each of its reads wait.
#[inline(never)]
pub fn wait_rows(
    waits: &impl LinkWaits,
    rows: &mut WaitRows,
    bound: Option<u64>,
    sleep: impl FnOnce(u64),
) -> usize {
    let Some(us) = bound else {
        return 0;
    };
    if rows.is_empty() {
        sleep(us);
        return 0;
    }
    #[cfg(any(feature = "listen", feature = "group"))]
    {
        waits.wait_ready(rows, us).min(rows.len())
    }
    #[cfg(not(any(feature = "listen", feature = "group")))]
    {
        waits.wait(rows, us);
        rows.len()
    }
}

impl<
        L: SessionLinks<N>,
        K: PeerLink<N, Pump = L::Pump, Dial = Dial<L::Dial>>,
        N: CountKind,
        S: SeqsGrow,
    > LinkSupervisor<L, K, N, S>
{
    /// The session's own entries of a read's wait, put in `waits` after the faces' half: what
    /// a dial whose stack gives word of its answer waits on, a connection on every port that gives
    /// one, and `others` after them. A dial's answer ends the wait, and the face's life is looked at
    /// once the reader reads the answer off the entry: each entry names its face's row, so a read
    /// that holds the session's entries apart from the faces' passes over a row lent to another
    /// read's step. A port is asked at each gather: a listener whose own work is under way, or that
    /// takes no connection now, gives no wait on its port until that changes, and each change of
    /// what a port names is counted (`Self::moves`). `wakes`: the session's wake is
    /// waited on beside the entries. Answered: whether the wait is bounded at a look (an entry left
    /// out for want of room, or a port that gives no wait), the time left on the earliest timer
    /// a port's stack keeps of its own, in microseconds, `u64::MAX` where none does, and whether a
    /// dial under way names its answer, put or left out with its lent row, which no count
    /// of moves tells of coming back. Under the session's lock, by the reader in the seat, at each
    /// wait.
    pub fn put_session_waits<P: FacePlaces<K, N>, R: RowsLent>(
        &mut self,
        waits: &mut WaitRows,
        dials: WaitedFaces<'_, P, R>,
        others: impl IntoIterator<Item = LinkWait>,
        wakes: bool,
    ) -> (bool, u64, bool) {
        let mut look_again = false;
        #[cfg(all(
            feature = "listen",
            any(feature = "quic", all(feature = "dtls", feature = "udp-listen")),
            not(feature = "session-slot")
        ))]
        let mut stack_us = u64::MAX;
        #[cfg(not(all(
            feature = "listen",
            any(feature = "quic", all(feature = "dtls", feature = "udp-listen")),
            not(feature = "session-slot")
        )))]
        let stack_us = u64::MAX;
        #[cfg(not(all(feature = "listen", any(feature = "quic", feature = "serial"))))]
        let _ = wakes;
        // In a table of the dial role's face alone, an entry put by now is that face's own input: its
        // link is placed, and it dials nothing.
        let dialling = (P::TAKES || waits.is_empty())
            && self.dial_answers(dials, |on| look_again |= !waits.put(on));
        // Asked at each wait: a listener whose own work is under way (a WebSocket handshake) or
        // that takes no connection now gives no wait on its port until that changes. Held ports
        // give none either, nor a look again: what waits on them is taken once they are let go.
        // A port asked when ready that gives no wait sleeps where the session's wake is waited on
        // beside the links and the port was given it: its own work wakes the read.
        #[cfg(all(feature = "listen", any(feature = "quic", feature = "serial")))]
        let wakes_ports = self.port_waker.is_some() && wakes;
        // The change of the ports ends with the walk, so their readings are written once, here.
        #[cfg(feature = "listen")]
        {
            let mut ports = self.ports.edit();
            // The states whose ports give no wait, a bit a state. Each port's own state is asked for in
            // it: a held flag asked beside the state does not change in the walk, and the compiler
            // then writes the walk out twice, once for each value of the flag.
            let quiet = PortState::quiet(ports.held());
            for (row, listening) in ports
                .rows()
                .iter_mut()
                .enumerate()
                .filter_map(|(row, port)| port.held_mut().map(|listening| (row, listening)))
            {
                // A port refused holds no listener and gives nothing to wait on: its time to be
                // listened on again is the session's due.
                let Some(listener) = listening.listener.as_ref() else {
                    continue;
                };
                // A held port that listens gives no wait either; one whose open is under way is
                // still waited on, as its open takes no connection.
                if listening.is_quiet(quiet) {
                    continue;
                }
                // A port whose stack has a timer of its own is asked when it falls due, whatever its
                // input.
                #[cfg(all(
                    any(
                        feature = "quic",
                        all(feature = "dtls", feature = "udp-listen", feature = "listen")
                    ),
                    not(feature = "session-slot")
                ))]
                if let Some(left_ms) = listener.step_due_ms() {
                    stack_us = stack_us.min(left_ms.saturating_mul(1_000));
                }
                let on = listener.input_wait();
                // A port whose own work waits for room on what it names is waited on for that too.
                #[cfg(feature = "secure-stream")]
                let room = listener.waits_for_room();
                #[cfg(not(feature = "secure-stream"))]
                let room = false;
                let was = listening.on;
                // A port that names no wait is asked how it stands only where it may sleep.
                #[cfg(any(feature = "quic", feature = "serial"))]
                let woke = {
                    let was_asleep = listening.asleep();
                    let asked = (on.is_some() || wakes_ports) && listener.asked_when_ready();
                    listening.on = on.filter(|_| asked);
                    listening.sleep(on.is_none() && asked && wakes_ports);
                    was_asleep && !listening.asleep()
                };
                // A build with no port that sleeps asks a port only where it names a wait.
                #[cfg(not(any(feature = "quic", feature = "serial")))]
                let woke = {
                    listening.on = on.filter(|_| listener.asked_when_ready());
                    false
                };
                if (listening.on.is_none() && was.is_some()) || woke {
                    self.moves = self.moves.wrapping_add(1);
                }
                match on {
                    Some(on) => {
                        // Named by its row, so the read asks the port a wait found ready with no
                        // walk of the ports (`LinkWait::port_row`).
                        if !waits.put(LinkWait::port(on, row, room)) {
                            // No wait can find a port ready that the read has no room to wait on:
                            // it is asked at every look until a read has room for it.
                            if listening.on.take().is_some() {
                                self.moves = self.moves.wrapping_add(1);
                            }
                            look_again = true;
                        }
                    }
                    // A sleeping port's wake, waited on beside the links, ends the wait for it.
                    None if listening.asleep() => {}
                    None => look_again = true,
                }
            }
        }
        for other in others {
            look_again |= !waits.put(other);
        }
        (look_again, stack_us, dialling)
    }

    /// The time left on the earliest timer a port's stack keeps of its own, in microseconds, as a
    /// wait on the ports reads it ([`Self::put_session_waits`]): `None` where no port keeps one now,
    /// and `u64::MAX` where each that does is held, whose timer runs once it is let go.
    #[cfg(all(
        feature = "listen",
        any(feature = "quic", all(feature = "dtls", feature = "udp-listen")),
        not(feature = "session-slot")
    ))]
    pub fn ports_due_us(&self) -> Option<u64> {
        let quiet = PortState::quiet(self.ports.held());
        self.ports
            .rows()
            .iter()
            .filter_map(|port| {
                let PortRow::Held(listening) = port else {
                    return None;
                };
                let left_ms = listening.listener.as_ref()?.step_due_ms()?;
                Some(if listening.is_quiet(quiet) {
                    u64::MAX
                } else {
                    left_ms.saturating_mul(1_000)
                })
            })
            .min()
    }

    /// The faces' entries of a wait read off the wires the records of `faces` keep, each face whose
    /// row is lent passed over: what a test of the supervisor, whose faces lie in no rows, puts in
    /// a wait's rows (`put_face_entries`) in the place of the rows' entries (`super::row_wait`).
    #[cfg(test)]
    pub(crate) fn wire_entries<'f, P: FacePlaces<K, N>, R: RowsLent + 'f>(
        &'f self,
        faces: WaitedFaces<'f, P, R>,
    ) -> impl Iterator<Item = FaceEntry> + 'f {
        let WaitedFaces { table, lent } = faces;
        table
            .placed()
            .filter(move |(at, _)| !lent.holds(*at))
            .filter_map(|(at, place)| {
                let wire = place.link.wire()?;
                let look = wire.look();
                let on = wire.input_wait();
                #[cfg(wz_link_steps)]
                let left_ms = on
                    .filter(|_| !matches!(look, WireLook::HoldsInput | WireLook::WaitsForBuffer))
                    .and_then(|_| wire.step_due_ms());
                Some(FaceEntry::of(
                    at,
                    look,
                    on,
                    #[cfg(wz_link_steps)]
                    left_ms,
                ))
            })
    }

    /// Whether the session's dials may name their answers to a wait
    /// ([`PendingDial::NAMES_ANSWER`]): known when compiled, so a stack whose dials never do
    /// builds neither the entry nor the look for one.
    #[inline(always)]
    pub fn dials_name_answers(&self) -> bool {
        <L::Dial as PendingDial<L::Body, N>>::NAMES_ANSWER
    }

    /// Each dial's answer a read waits on, handed to `each` as its entry, named by its face's row:
    /// the dial of each face of `dials` whose row is not lent and whose link has no wire yet, where
    /// the stack's dials name their answers ([`Self::dials_name_answers`]), and none elsewhere.
    /// Whether any dial names one, that of a lent row among them: its entry is owed to the first
    /// wait after the row comes back.
    /// Read by the session's half of every read's wait (`Self::put_session_waits`).
    fn dial_answers<P: FacePlaces<K, N>, R: RowsLent>(
        &self,
        dials: WaitedFaces<'_, P, R>,
        mut each: impl FnMut(LinkWait),
    ) -> bool {
        let mut dialling = false;
        if !self.dials_name_answers() {
            return dialling;
        }
        let WaitedFaces { table, lent } = dials;
        let mut look = |(at, place): (usize, &PeerLocked<K>)| {
            if place.link.wire().is_some() {
                return;
            }
            if let Some(answer) = place
                .dial
                .as_ref()
                .and_then(|dial| dial.begun.pending.as_ref()?.answer_wait())
            {
                dialling = true;
                if !lent.holds(at) {
                    each(answer.for_dial(at));
                }
            }
        };
        // Known when compiled: a table of the dial role's face alone is one look, not a walk.
        if P::TAKES {
            table.placed().for_each(look);
        } else if let Some(face) = table.face(0) {
            look((0, face));
        }
        dialling
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows over a place hold the waits put in them up to their room and refuse the one past it,
    /// read as a slice of what was put; a clear keeps the rows, a truncate keeps the first. Turned
    /// red by rows that write past their room, read past what was put, or let their room go.
    #[test]
    fn rows_over_a_place_hold_up_to_their_room() {
        let mut place = [LinkWait::input(WaitOn::Socket(0)); 2];
        let at = core::ptr::NonNull::from(&mut place).cast::<LinkWait>();
        // SAFETY: the place is two waits, aligned for them, reached through the rows alone until
        // they go.
        let mut rows = unsafe { WaitRows::over(at, 2) };
        let first = LinkWait::input(WaitOn::Socket(3));
        let second = LinkWait::input(WaitOn::Wake(1));
        assert!(rows.is_empty());
        assert_eq!(rows.room(), 2);
        assert!(rows.put(first));
        assert!(rows.put(second));
        assert!(
            !rows.put(LinkWait::room(WaitOn::Socket(5))),
            "no row past the room"
        );
        assert_eq!(rows, [first, second]);
        rows.truncate(1);
        assert_eq!(rows, [first]);
        rows.clear();
        assert!(rows.is_empty());
        assert_eq!(rows.room(), 2, "the rows are kept");
    }

    /// Where the entries of a session are kept from one wait to the next, those of its faces go,
    /// whichever order the wait left them in, and the next wait's faces are put after the kept ones;
    /// a face that holds input lets go of the faces' alone. CONTROL: rows of faces' entries keep
    /// none. Turned red by a keep that leaves a face's entry or drops a port's or the wake's, or by
    /// held input that clears the kept ones too.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn the_sessions_entries_are_kept_beside_the_faces_put_anew() {
        let face = |row| LinkWait::input(WaitOn::Socket(row)).of_face(row);
        let port = LinkWait::port(WaitOn::Socket(9), 0, false);
        let wake = LinkWait::input(WaitOn::Wake(1));
        let mut rows = WaitRows::reserved(4).expect("the test's heap");
        for entry in [face(1), port, face(2), wake] {
            assert!(rows.put(entry));
        }
        rows.keep_beside_faces();
        assert_eq!(rows, [port, wake]);
        let entry = |on| FaceEntry::Wait {
            on,
            #[cfg(wz_link_steps)]
            left_ms: None,
        };
        assert_eq!(
            put_face_entries(&mut rows, [entry(face(1)), FaceEntry::Holds]),
            None,
            "held input: no wait"
        );
        assert_eq!(rows, [port, wake], "what was kept stays");
        assert!(put_face_entries(&mut rows, [entry(face(2))]).is_some());
        assert_eq!(rows, [port, wake, face(2)]);
        rows.clear();
        assert!(rows.put(face(1)));
        rows.keep_beside_faces();
        assert!(rows.is_empty(), "CONTROL: no entry beside the faces'");
    }

    /// A wait whose rows told what they told before is the one the reader has: no entry is read, and
    /// the entries stand in whatever order the wait before left them. One whose rows told more, or
    /// whose walk reached less far with the same sum, reads each face's entry anew beside the
    /// session's; one whose session's entries are not kept reads them too. Entries that bound the
    /// wait at a look, and a walk its counts do not tell, are read at each wait. CONTROL: the first
    /// wait reads the faces. Turned red by a gather that keeps entries of another count, or that
    /// compares the counts alone and not how far the walk reached (`FacesNamed`).
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn a_wait_whose_rows_told_the_same_reads_no_entry() {
        let entry = |row| FaceEntry::Wait {
            on: LinkWait::input(WaitOn::Socket(row)).of_face(row),
            #[cfg(wz_link_steps)]
            left_ms: None,
        };
        let face = |row| LinkWait::input(WaitOn::Socket(row)).of_face(row);
        let wake = LinkWait::input(WaitOn::Wake(1));
        let two = FacesNamed::NO_ROW.and(0, Some(2)).and(1, Some(4));
        let mut kept = FacesNamed::UNTOLD;
        let mut rows = WaitRows::reserved(4).expect("the test's heap");
        let reads = core::cell::Cell::new(0);
        let row = |at, told, entry| EntryRead {
            at,
            told,
            entry: Some(entry),
        };
        let mut gather = |rows: &mut WaitRows, look: Option<FacesNamed>, faces: &[EntryRead]| {
            gather_faces(rows, &mut kept, look.is_some(), |put| {
                let Some(put) = put else {
                    return look;
                };
                reads.set(reads.get() + 1);
                let mut named = FacesNamed::NO_ROW;
                for row in faces.iter().copied() {
                    if !put.put(row.entry) {
                        return None;
                    }
                    named = named.and(row.at, row.told);
                }
                Some(named)
            })
        };
        let plain = Some((false, u64::MAX));
        let (first, second) = (row(0, Some(2), entry(0)), row(1, Some(4), entry(1)));
        assert_eq!(gather(&mut rows, None, &[first, second]), plain);
        assert_eq!(reads.get(), 1, "CONTROL: the first wait reads them");
        assert!(rows.put(wake));
        rows.swap(0, 1);
        assert_eq!(gather(&mut rows, Some(two), &[]), plain);
        assert_eq!(reads.get(), 1, "the same counts: none read");
        assert_eq!(rows, [face(1), face(0), wake], "as the wait left them");
        let reached_one = FacesNamed::NO_ROW.and(0, Some(6));
        let alone = [row(0, Some(6), entry(0))];
        assert_eq!(gather(&mut rows, Some(reached_one), &alone), plain);
        assert_eq!(reads.get(), 2, "the same sum over fewer rows");
        assert_eq!(rows, [wake, face(0)]);
        assert_eq!(gather(&mut rows, None, &alone), plain);
        assert_eq!(reads.get(), 3, "the session's entries not kept");
        assert_eq!(rows, [face(0)]);
        let looked = Some((true, u64::MAX));
        let more = FacesNamed::NO_ROW.and(0, Some(8));
        for _ in 0..2 {
            let put = gather(
                &mut rows,
                Some(more),
                &[row(0, Some(8), FaceEntry::OwnLoop)],
            );
            assert_eq!(put, looked);
        }
        assert_eq!(reads.get(), 5, "a wait bounded at a look is read each time");
        let untold = more.and(1, None);
        assert!(!untold.is_told() && !untold.and(2, Some(2)).is_told());
        for _ in 0..2 {
            let faces = [row(0, Some(8), entry(0)), row(1, None, entry(1))];
            assert_eq!(gather(&mut rows, Some(untold), &faces), plain);
        }
        assert_eq!(reads.get(), 7, "and so is one the counts do not tell");
    }

    /// Held input ends a gather with no wait, whichever walk finds it: the look, which leaves the
    /// wait before as it is, for the next look to find; or the walk that puts the entries, which lets
    /// go of those it put and leaves the session's, with nothing said of the faces. The walk is made
    /// once where the look answers, and once more only where it told other entries. Turned red by a
    /// look that lets the wait before go, by entries a put left behind held input, by a put that is
    /// read as kept, or by a walk made more than twice.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn held_input_ends_a_gather_whichever_walk_finds_it() {
        let entry = |row| FaceEntry::Wait {
            on: LinkWait::input(WaitOn::Socket(row)).of_face(row),
            #[cfg(wz_link_steps)]
            left_ms: None,
        };
        let wake = LinkWait::input(WaitOn::Wake(1));
        let named = FacesNamed::NO_ROW.and(0, Some(2));
        let told_anew = FacesNamed::NO_ROW.and(0, Some(4));
        let mut kept = FacesNamed::UNTOLD;
        let mut rows = WaitRows::reserved(3).expect("the test's heap");
        let first = gather_faces(&mut rows, &mut kept, false, |put| {
            assert!(put?.put(Some(entry(0))));
            Some(named)
        });
        assert_eq!(first, Some((false, u64::MAX)), "CONTROL: a wait is made");
        assert!(rows.put(wake) && kept == named, "CONTROL: and kept");

        let mut walks = 0;
        let looked = gather_faces(&mut rows, &mut kept, true, |put| {
            walks += 1;
            assert!(put.is_none(), "the look puts nothing");
            None
        });
        assert_eq!((looked, walks), (None, 1), "the look found held input");
        assert!(rows.len() == 2 && kept == named, "the wait before stands");

        let mut walks = 0;
        let put = gather_faces(&mut rows, &mut kept, true, |put| {
            walks += 1;
            let Some(put) = put else {
                return Some(told_anew);
            };
            assert!(put.put(Some(entry(0))), "the first face waits");
            assert!(put.put(None), "a row that gives nothing is passed");
            assert!(!put.put(Some(FaceEntry::Holds)), "held input ends the walk");
            None
        });
        assert_eq!((put, walks), (None, 2), "the put found held input");
        assert_eq!(rows, [wake], "the session's entry alone");
        assert!(!kept.is_told(), "nothing is said of the faces");
    }

    /// Rows over a place are that place's: written and cleared there, with nothing of the heap
    /// taken; an entry that names no timer of its stack bounds no wait by one. Turned red by rows
    /// that are not the place's or take a block, or a timer read off an entry that names none.
    #[test]
    fn rows_over_a_place_are_the_places_and_take_nothing_of_the_heap() {
        let mut place = [LinkWait::input(WaitOn::Socket(0)); 3];
        let at = core::ptr::NonNull::from(&mut place).cast::<LinkWait>();
        let ((mut rows, put), made) = crate::table_tests::allocations(|| {
            // SAFETY: the place is three waits, aligned for them, reached through the rows alone
            // until they go.
            let mut rows = unsafe { WaitRows::over(at, 3) };
            let put = rows.put(LinkWait::input(WaitOn::Socket(3)));
            (rows, put)
        });
        assert!(put, "CONTROL: the wait was put in the rows");
        assert_eq!(made, 0, "nothing of the heap");
        assert_eq!(rows.len(), 1);
        assert!(
            core::ptr::eq(rows.as_ptr(), at.as_ptr()),
            "the place's rows"
        );
        rows.clear();
        assert!(rows.is_empty() && rows.room() == 3, "cleared in place");
        assert_eq!(FaceEntry::Holds.stack_left_us(), None);
        assert_eq!(FaceEntry::OwnLoop.stack_left_us(), None);
        assert_eq!(FaceEntry::Unnamed.stack_left_us(), None);
    }

    /// The faces' entries are put in the rows in their order and stop at held input, which clears
    /// the rows and makes no wait; an entry past the rows' room, and a link in its own loop, bound
    /// the wait at a look, and a link that waits for a buffer gives no entry. CONTROL: one face
    /// waited on, no look. Turned red by a put that goes on past held input or leaves its entries
    /// in the rows, one that grows the rows or drops an entry without a look, or a link in its own
    /// loop read as quiet (`put_face_entries`).
    #[test]
    fn the_faces_entries_stop_at_held_input_and_never_grow_the_rows() {
        let mut rows = WaitRows::reserved(1).expect("the test's heap");
        let (one, two) = (
            LinkWait::input(WaitOn::Socket(1)).of_face(0),
            LinkWait::input(WaitOn::Socket(2)).of_face(1),
        );
        let entry = |on| FaceEntry::Wait {
            on,
            #[cfg(wz_link_steps)]
            left_ms: None,
        };
        assert_eq!(
            put_face_entries(&mut rows, [entry(one)]),
            Some((false, u64::MAX)),
            "CONTROL: one face, no look"
        );
        assert_eq!(rows, [one]);
        rows.clear();
        assert_eq!(
            put_face_entries(&mut rows, [entry(one), entry(two)]),
            Some((true, u64::MAX)),
            "an entry past the rows: a look"
        );
        assert_eq!(rows, [one], "the rows are not grown");
        rows.clear();
        assert_eq!(
            put_face_entries(&mut rows, [FaceEntry::Unnamed, FaceEntry::OwnLoop]),
            Some((true, u64::MAX)),
            "a link in its own loop: a look"
        );
        assert!(rows.is_empty(), "neither gives an entry");
        assert_eq!(
            put_face_entries(&mut rows, [entry(one), FaceEntry::Holds, entry(two)]),
            None,
            "held input: no wait"
        );
        assert!(rows.is_empty(), "and the rows cleared");
    }

    /// A wait is bounded by its time, at most a look where it is to look again; bounded at
    /// nothing, it is a look of no time at what the rows name, and none where they name nothing,
    /// which puts no wake either. The session's wake joins a wait that is made, after the rows, so
    /// a sleep becomes a wait on it; with rows lent it is waited on whatever the wait, and left out
    /// for want of room it bounds the wait at a look. CONTROL: a sleep with no wake names nothing.
    /// Turned red by a wait bounded at nothing that is none, a look that waits its whole time, or a
    /// wake left out of a wait (`wait_bound`).
    #[test]
    fn a_wait_is_bounded_by_its_time_a_look_or_nothing() {
        let mut rows = WaitRows::reserved(2).expect("the test's heap");
        let link = LinkWait::input(WaitOn::Socket(3)).of_face(0);
        let wake = LinkWait::input(WaitOn::Wake(5));
        let lent = [1u64];
        assert_eq!(
            wait_bound(&mut rows, NoRowsLent, 4_000, false, None),
            Some(4_000),
            "CONTROL: a sleep"
        );
        assert!(rows.is_empty(), "CONTROL: naming nothing");
        assert_eq!(
            wait_bound(&mut rows, NoRowsLent, 4_000, false, Some(wake)),
            Some(4_000)
        );
        assert_eq!(rows, [wake], "a sleep beside the wake waits on it");
        rows.clear();
        assert_eq!(
            wait_bound(&mut rows, NoRowsLent, 0, false, Some(wake)),
            None,
            "nothing to look at makes no wait"
        );
        assert!(rows.is_empty(), "and puts no wake");
        rows.put(link);
        assert_eq!(
            wait_bound(&mut rows, NoRowsLent, 0, false, None),
            Some(0),
            "bounded at nothing, a look of no time"
        );
        assert_eq!(rows, [link]);
        assert_eq!(
            wait_bound(&mut rows, NoRowsLent, 10_000, true, None),
            Some(LOOK_US),
            "a look"
        );
        assert_eq!(
            wait_bound(&mut rows, LentRows::of(&lent), 10_000, false, Some(wake)),
            Some(10_000)
        );
        assert_eq!(rows, [link, wake], "with rows lent, the wake is waited on");
        rows.clear();
        rows.put(link);
        rows.put(link);
        assert_eq!(
            wait_bound(&mut rows, LentRows::of(&lent), 10_000, false, Some(wake)),
            Some(LOOK_US),
            "a wake left out for want of room: a look"
        );
    }
}
