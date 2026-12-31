// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A block whose addresses are reserved whole and whose pages are committed in two steps:
//! at the reservation everything but the rows past each table's guaranteed count,
//! and those a chunk at a time, as the table first adds a slot that lies past what is committed.
//!
//! # Who commits
//!
//! The memory that reserved the block hands out the function that commits a part of it
//! ([`CommitDoor`]): `VirtualAlloc` with `MEM_COMMIT` on Windows; on a POSIX host a function that
//! answers yes, as the system finds a private page as it is first written. The block's account
//! ([`LateBlock`]) holds the door and the bytes not committed yet, so a report states what is reserved
//! and what is committed apart. [`OpenCommit`] commits a block as it is laid, in one walk over its
//! columns in address order, and leaves each column what it needs to commit the rest
//! ([`LateRows`]). Nothing is given back before the block is, and nothing commits from a fault: a
//! refused commit is the answer of the call that asked for the row, which changes nothing.
//!
//! # What is whole pages
//!
//! Only a page that lies wholly past a column's guaranteed rows and wholly before its end waits: a
//! page shared with the next column is committed with it. So each page is committed once, and the
//! bytes waiting are a count of pages.

use core::ptr::NonNull;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicUsize, Ordering};

/// The bytes a commit is counted in: the smallest page of every host whose memory has a door.
pub const PAGE: usize = 4096;

/// The start of the page byte `at` lies in.
const fn page_of(at: usize) -> usize {
    const WITHIN: usize = PAGE - 1;
    at & !WITHIN
}

/// The least bytes a table commits at once past its guaranteed rows, where so many wait: 64 KiB, so
/// a table that fills its rows asks the system once for each chunk and not once for each row.
pub const CHUNK: usize = 16 * PAGE;

/// Commit the bytes from the address, on a page, of a block the memory that hands this out
/// reserved: `false`, with nothing changed, when the system has none to give. Once it answers
/// `true` they read zero until they are written.
///
/// # Safety
/// The bytes lie in a block that memory reserved and has not been given back, rounded out to whole
/// pages.
pub type CommitDoor = unsafe fn(NonNull<u8>, usize) -> bool;

/// Commit the bytes from `from` to `to` of the block at `base`, rounded out to whole pages: `false`
/// when the memory of `door` has none to give.
///
/// # Safety
/// `base` is a block the memory of `door` reserved, on a page and not given back, of `to` bytes at
/// least.
pub unsafe fn commit_span(door: CommitDoor, base: NonNull<u8>, from: usize, to: usize) -> bool {
    let start = page_of(from);
    // SAFETY: the caller's: the bytes lie in the block, from a page.
    to <= from || unsafe { door(base.add(start), to.wrapping_sub(start)) }
}

/// The account of one reserved block: the door its pages are committed by and the bytes of it that
/// wait, not committed yet.
#[derive(Debug)]
pub struct LateBlock {
    door: CommitDoor,
    waiting: AtomicUsize,
    /// The end of the block's one column several tables share, whose rows lie down from it
    /// ([`OpenCommit::column_shared`]), null where it has none, and the bytes under it that are committed: one count for every table
    /// whose rows that column holds.
    down: AtomicPtr<u8>,
    down_till: AtomicU32,
}

impl LateBlock {
    /// The account of a block committed through `door`, nothing of it waiting until its walk says
    /// so ([`OpenCommit::column`]).
    pub const fn new(door: CommitDoor) -> Self {
        Self {
            door,
            waiting: AtomicUsize::new(0),
            down: AtomicPtr::new(core::ptr::null_mut()),
            down_till: AtomicU32::new(0),
        }
    }

    /// The bytes of the block reserved and not committed yet: whole pages.
    pub fn waiting(&self) -> usize {
        self.waiting.load(Ordering::Relaxed)
    }

    /// Commit `bytes` from `at`, which were counted waiting.
    ///
    /// # Safety
    /// As the door's ([`CommitDoor`]); no other call commits a byte of them.
    unsafe fn commit(&self, at: NonNull<u8>, bytes: usize) -> bool {
        // SAFETY: the caller's contract.
        if !unsafe { (self.door)(at, bytes) } {
            return false;
        }
        // Columns of one account grow beside one another, each under its own holder.
        #[cfg(target_has_atomic = "ptr")]
        self.waiting.fetch_sub(bytes, Ordering::Relaxed);
        // No memory of a target without such a step commits its blocks in parts.
        #[cfg(not(target_has_atomic = "ptr"))]
        self.waiting
            .store(self.waiting().saturating_sub(bytes), Ordering::Relaxed);
        true
    }

    /// Commit the next chunk of a column of the block that is committed `till` bytes from its `edge`,
    /// up from there or `down`, of the `end` it has, for `needed` bytes of it: how far it is then,
    /// `None`, with nothing changed, when the system has none to give.
    ///
    /// # Safety
    /// `edge` is the end of the column its rows lie from, in the block or one past it, `till` lies
    /// before `end` and `needed` past `till` and in the column, whose bytes past `till` were counted
    /// waiting, from a page to a page; and nothing else grows it during the call.
    // Out of line: a column grows once a chunk, and every table that adds a row asks whether it must.
    #[cold]
    #[inline(never)]
    unsafe fn grown(
        &self,
        edge: NonNull<u8>,
        (till, end): (u32, u32),
        needed: usize,
        down: bool,
    ) -> Option<u32> {
        let (from, waiting) = (till as usize, end.saturating_sub(till) as usize);
        let bytes = chunk_past(needed.saturating_sub(from), waiting);
        // At most `end`, a `u32`.
        let past = till.saturating_add(bytes as u32);
        // SAFETY: the caller's contract: the bytes from `till` to `past` are the column's, inside its
        // block, from a page to a page, and were counted waiting.
        unsafe {
            let at = if down {
                edge.sub(past as usize)
            } else {
                edge.add(from)
            };
            self.commit(at, bytes).then_some(past)
        }
    }
}

/// Where a block's account lies, named by each column that commits by it and by the report that
/// reads it.
#[derive(Clone, Copy, Debug)]
#[repr(transparent)]
pub struct LateRef(NonNull<LateBlock>);

// SAFETY: the account is an atomic count and a function pointer, shared by every thread that holds
// the block (`LateRef::new`).
unsafe impl Send for LateRef {}
// SAFETY: as above.
unsafe impl Sync for LateRef {}

impl LateRef {
    /// The account at `at`.
    ///
    /// # Safety
    /// A [`LateBlock`] lies at `at`, written by nothing but through this name, for as long as any copy
    /// of the name is held.
    pub const unsafe fn new(at: NonNull<LateBlock>) -> Self {
        Self(at)
    }

    /// The account.
    pub fn block(&self) -> &LateBlock {
        // SAFETY: the account stands while the name is held (`Self::new`).
        unsafe { self.0.as_ref() }
    }
}

/// How far one column of rows is committed: the bytes from its first row, up to its last whole
/// page. All zero bytes are a column committed whole, with nothing to ask at a growth.
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct LateRows {
    block: Option<LateRef>,
    /// The bytes from the first row that are committed, ending on a page.
    till: u32,
    /// The bytes from the first row to the last whole page of the column's own: past it every byte
    /// was committed with the column after it.
    end: u32,
}

impl LateRows {
    /// A column committed whole.
    pub const WHOLE: Self = Self {
        block: None,
        till: 0,
        end: 0,
    };

    /// The bytes of the column reserved and not committed yet.
    pub const fn waiting(&self) -> usize {
        self.end.saturating_sub(self.till) as usize
    }

    /// The first rows of `stride` bytes that lie whole in what is committed, at most `room`, the
    /// rows of the column.
    pub const fn committed_rows(&self, stride: usize, room: usize) -> usize {
        if self.waiting() == 0 {
            return room;
        }
        match (self.till as usize).checked_div(stride) {
            Some(rows) if rows < room => rows,
            _ => room,
        }
    }

    /// Whether the first `needed` bytes of the column whose first row is at `rows` are committed, the
    /// next chunk committed here where they are not: `false`, with nothing changed, when the system
    /// has none to give. Asked as a slot is added to the table, and at no other step of it.
    ///
    /// # Safety
    /// `rows` is the first row of the column this was made for by [`OpenCommit::column`] or
    /// [`Self::place`], whose block stands; `needed` bytes lie in the column; and nothing else grows
    /// the column during the call.
    pub unsafe fn reach(&mut self, rows: NonNull<u8>, needed: usize) -> bool {
        let Some(block) = self.block else {
            return true;
        };
        if needed <= self.till as usize || self.waiting() == 0 {
            return true;
        }
        let account = block.block();
        // SAFETY: the caller's contract: the rows lie up from the column's first, and it waits.
        match unsafe { account.grown(rows, (self.till, self.end), needed, false) } {
            Some(past) => {
                self.till = past;
                true
            }
            None => false,
        }
    }

    /// The column of the bytes of one place of this one, a run of places that wait whole each longer
    /// than two pages, whose first lies at `rows`: the place `at` bytes into the run, `bytes` long, the
    /// first `kept` of it committed here and the column handed back starting `from` bytes into the
    /// place, before those end. `None`, with nothing changed, when the system has none to give.
    ///
    /// A page two places share is the later one's, so no two calls commit one page and the bytes on the
    /// last page of a place are none its holder may reach.
    ///
    /// # Safety
    /// `rows` is the first row of the column this was made for by [`OpenCommit::column`] with no row
    /// kept, which nothing grew, whose block stands; the place lies in the column, a page longer than
    /// `kept` at least, and is asked for once.
    pub unsafe fn place(
        &self,
        rows: NonNull<u8>,
        at: usize,
        bytes: usize,
        kept: usize,
        from: usize,
    ) -> Option<Self> {
        let Some(block) = self.block else {
            return Some(Self::WHOLE);
        };
        let run = rows.as_ptr() as usize;
        let start = run.wrapping_add(at);
        // What lies before the run's first page that waits was committed with what the run follows.
        let first = page_of(start).max(run.wrapping_add(self.till as usize));
        let past = page_of(start.wrapping_add(kept).wrapping_add(PAGE).wrapping_sub(1));
        let end = page_of(start.wrapping_add(bytes));
        debug_assert!(first <= past && past <= end, "a place of a page or more");
        let committed = past.saturating_sub(first);
        // SAFETY: the caller's contract: the bytes are the place's pages, inside the block, from a page
        // to a page, counted waiting and committed by this call alone.
        if committed != 0
            && !unsafe {
                block
                    .block()
                    .commit(rows.add(first.wrapping_sub(run)), committed)
            }
        {
            return None;
        }
        let column = start.wrapping_add(from);
        Some(Self {
            block: Some(block),
            till: u32::try_from(past.checked_sub(column)?).ok()?,
            end: u32::try_from(end.checked_sub(column)?).ok()?,
        })
    }

    /// [`Self::reach`] of a column whose rows lie down from its end, one each `stride` bytes and the
    /// table's first at `first`: whether the `needed` bytes under that end are committed. Every table
    /// that keeps a copy of a shared column's ([`OpenCommit::column_shared`]) asks by the one count its
    /// block holds, so a chunk one of them committed is asked for by no other; the table of a column
    /// of its own ([`OpenCommit::column_down`]) asks by its own.
    ///
    /// # Safety
    /// `first` lies in the last stride of the column this was made for, whose block stands; `needed`
    /// bytes lie in the column; and nothing else grows the column, or another table's copy of it,
    /// during the call.
    pub unsafe fn reach_down(&mut self, first: NonNull<u8>, stride: usize, needed: usize) -> bool {
        let Some(block) = self.block else {
            return true;
        };
        let account = block.block();
        // A table of the shared column has its first row within a stride of that column's end.
        let shared = NonNull::new(account.down.load(Ordering::Relaxed)).filter(|down| {
            (down.as_ptr() as usize).wrapping_sub(first.as_ptr() as usize) <= stride
        });
        let till = match shared {
            Some(_) => account.down_till.load(Ordering::Relaxed),
            None => self.till,
        };
        if needed <= till as usize || till >= self.end {
            return true;
        }
        // SAFETY: the caller's contract: the end of a column of the table's own is a stride past its
        // first row, in the block or one past it.
        let top = shared.unwrap_or_else(|| unsafe { first.add(stride) });
        // SAFETY: the caller's contract: the rows lie down from that end, and the column waits.
        let Some(past) = (unsafe { account.grown(top, (till, self.end), needed, true) }) else {
            return false;
        };
        match shared {
            Some(_) => account.down_till.store(past, Ordering::Relaxed),
            None => self.till = past,
        }
        true
    }
}

/// How far one column of rows is committed that threads add rows to beside each other, with no lock of
/// theirs held: what [`LateRows`] is to a column one owner at a time grows. Named by each of them
/// through a [`SharedRef`].
///
/// Two that grow it at once may both commit a chunk: a page committed again keeps what it holds.
#[derive(Debug)]
pub struct SharedRows {
    door: CommitDoor,
    /// As [`LateRows`]'s: the bytes from the first row that are committed, and those to the end of the
    /// column's last whole page.
    till: AtomicU32,
    end: u32,
    /// Whether the system had no page to give when it was asked last.
    refused: AtomicBool,
}

impl SharedRows {
    /// A column committed whole, of a block committed through `door`.
    pub const fn whole(door: CommitDoor) -> Self {
        Self {
            door,
            till: AtomicU32::new(0),
            end: 0,
            refused: AtomicBool::new(false),
        }
    }

    /// The bytes of the column reserved and not committed yet.
    pub fn waiting(&self) -> usize {
        self.end.saturating_sub(self.till.load(Ordering::Acquire)) as usize
    }

    /// The first rows of `stride` bytes that lie whole in what is committed, at most `room`, the rows
    /// of the column.
    pub fn committed_rows(&self, stride: usize, room: usize) -> usize {
        let till = self.till.load(Ordering::Acquire);
        if till >= self.end {
            return room;
        }
        (till as usize)
            .checked_div(stride)
            .map_or(room, |rows| rows.min(room))
    }

    /// Whether the last growth found the system with no page to give: a row past those committed is had
    /// only once it gives one, which the next growth asks.
    pub fn is_refused(&self) -> bool {
        self.refused.load(Ordering::Relaxed)
    }

    /// Whether the first `needed` bytes of the column whose first row is at `rows` are committed, the
    /// next chunk committed here where they are not: `false` when the system has none to give.
    ///
    /// # Safety
    /// `rows` is the first row of the column this was made for by [`OpenCommit::column_of_many`], whose
    /// block stands, and `needed` bytes lie in the column.
    pub unsafe fn reach(&self, rows: NonNull<u8>, needed: usize) -> bool {
        let till = self.till.load(Ordering::Acquire);
        let waiting = self.end.saturating_sub(till) as usize;
        if needed <= till as usize || waiting == 0 {
            return true;
        }
        let bytes = chunk_past(needed.saturating_sub(till as usize), waiting);
        // SAFETY: the caller's contract: the bytes past `till` are the column's, inside its block, from
        // a page to a page.
        let given = unsafe { (self.door)(rows.add(till as usize), bytes) };
        self.refused.store(!given, Ordering::Relaxed);
        if given {
            // At most `end`, a `u32`; a thread that reads it finds the pages under it committed.
            let past = till.saturating_add(bytes as u32);
            #[cfg(target_has_atomic = "32")]
            self.till.fetch_max(past, Ordering::AcqRel);
            // As `LateBlock::commit`: no memory of such a target commits its blocks in parts.
            #[cfg(not(target_has_atomic = "32"))]
            self.till.store(
                self.till.load(Ordering::Acquire).max(past),
                Ordering::Release,
            );
        }
        given
    }
}

/// Where the [`SharedRows`] of a block lie, named by whoever adds rows to that column.
#[derive(Clone, Copy, Debug)]
#[repr(transparent)]
pub struct SharedRef(NonNull<SharedRows>);

// SAFETY: what it names is atomic counts and a function pointer, shared by every thread that holds the
// block (`SharedRef::new`).
unsafe impl Send for SharedRef {}
// SAFETY: as above.
unsafe impl Sync for SharedRef {}

impl SharedRef {
    /// The rows at `at`.
    ///
    /// # Safety
    /// A [`SharedRows`] lies at `at`, written by nothing but through this name, for as long as any copy
    /// of the name is held.
    pub const unsafe fn new(at: NonNull<SharedRows>) -> Self {
        Self(at)
    }

    /// The rows.
    pub fn rows(&self) -> &SharedRows {
        // SAFETY: they stand while the name is held (`Self::new`).
        unsafe { self.0.as_ref() }
    }
}

/// The bytes a growth commits that needs `needed` of the `waiting` past what is committed: whole
/// pages, a chunk at the least where so many wait.
fn chunk_past(needed: usize, waiting: usize) -> usize {
    needed
        .max(CHUNK)
        .checked_next_multiple_of(PAGE)
        .map_or(waiting, |bytes| bytes.min(waiting))
}

/// The walk that commits a block as it is laid: what lies between the columns and each column's
/// guaranteed rows in as few calls as the pages that wait leave, and nothing of those.
pub struct OpenCommit {
    base: NonNull<u8>,
    /// The first byte not walked yet, from `base`.
    from: usize,
    block: LateRef,
}

impl OpenCommit {
    /// A walk from `from` bytes into the block at `base`, whose account is `block`.
    ///
    /// # Safety
    /// `base` is a block reserved by the memory whose door the account holds, on a page, standing for
    /// as long as any [`LateRows`] of the walk.
    pub const unsafe fn new(base: NonNull<u8>, from: usize, block: LateRef) -> Self {
        Self { base, from, block }
    }

    /// Commit from the walk's place to `to`, and go on from there.
    fn commit_to(&mut self, to: usize) -> bool {
        // A column under the walk's place has pages the walk committed and its account counts as waiting.
        debug_assert!(self.from <= to, "a walk goes over its columns by address");
        // Rounded out to the pages it shares with its neighbours, so the door is asked from a page
        // and the count of the bytes waiting is untouched by them.
        // SAFETY: the bytes lie in the block (`Self::new`, and the caller's offsets).
        let whole = unsafe { commit_span(self.block.block().door, self.base, self.from, to) };
        if whole {
            self.from = to;
        }
        whole
    }

    /// Walk past the column of `room` rows of `stride` bytes each that starts `at` bytes into the
    /// block: everything before it and its first `kept` rows are committed, and the whole pages of
    /// the rest wait, as what is handed back says. `None` when the system refused the pages.
    ///
    /// # Safety
    /// The column lies in the block, after every column walked before it, and starts at least
    /// aligned to its rows.
    pub unsafe fn column(
        &mut self,
        at: usize,
        stride: usize,
        room: usize,
        kept: usize,
    ) -> Option<LateRows> {
        let Some((till, end)) = self.pass(at, stride, room, kept)? else {
            return Some(LateRows::WHOLE);
        };
        let account = self.block.block();
        let waiting = account
            .waiting()
            .saturating_add(end.wrapping_sub(till) as usize);
        account.waiting.store(waiting, Ordering::Relaxed);
        Some(LateRows {
            block: Some(self.block),
            till,
            end,
        })
    }

    /// [`Self::column`] of a column threads add rows to beside each other, which keeps its own count of
    /// what waits, and none of it in the walk's account.
    ///
    /// # Safety
    /// As [`Self::column`]'s.
    pub unsafe fn column_of_many(
        &mut self,
        at: usize,
        stride: usize,
        room: usize,
        kept: usize,
    ) -> Option<SharedRows> {
        let (till, end) = self.pass(at, stride, room, kept)?.unwrap_or_default();
        Some(SharedRows {
            till: AtomicU32::new(till),
            end,
            ..SharedRows::whole(self.block.block().door)
        })
    }

    /// Commit up to the column at `at` and its first `kept` rows, and go on past its whole pages: how far
    /// it is committed and where those end, counted from its first row; `Some(None)` for one that waits
    /// for nothing, and `None` when the system refused the pages.
    // Out of line, as [`Self::column_down`] is: an open walks several columns, once each.
    #[cold]
    #[inline(never)]
    fn pass(
        &mut self,
        at: usize,
        stride: usize,
        room: usize,
        kept: usize,
    ) -> Option<Option<(u32, u32)>> {
        let end = at.saturating_add(stride.saturating_mul(room));
        let guaranteed = at.saturating_add(stride.saturating_mul(kept.min(room)));
        let last = page_of(end);
        // A column of guaranteed rows to its last page, or whose offsets no row counts, waits for
        // nothing, and is committed with what follows it.
        let late = guaranteed
            .checked_next_multiple_of(PAGE)
            .filter(|first| *first < last)
            .and_then(|first| {
                Some((
                    first,
                    u32::try_from(first.checked_sub(at)?).ok()?,
                    u32::try_from(last.checked_sub(at)?).ok()?,
                ))
            });
        let Some((first, till, end)) = late else {
            return Some(None);
        };
        if !self.commit_to(first) {
            return None;
        }
        self.from = last;
        Some(Some((till, end)))
    }

    /// [`Self::column_down`] of the one column of its block that several tables share, each of which
    /// keeps a copy of what is handed back: how far it is committed is counted in the block's account
    /// ([`LateRows::reach_down`]).
    ///
    /// # Safety
    /// As [`Self::column_down`]'s, and no table has asked for a row of it.
    pub unsafe fn column_shared(
        &mut self,
        end: usize,
        stride: usize,
        room: usize,
        kept: usize,
    ) -> Option<LateRows> {
        // SAFETY: the caller's contract.
        let late = unsafe { self.column_down(end, stride, room, kept) }?;
        if late.block.is_some() {
            let account = self.block.block();
            // SAFETY: the column's end lies in the block, at most one past it.
            let top = unsafe { self.base.add(end) };
            account.down.store(top.as_ptr(), Ordering::Relaxed);
            account.down_till.store(late.till, Ordering::Relaxed);
        }
        Some(late)
    }

    /// [`Self::column`] of a column whose rows lie down from its end, `end` bytes into the block:
    /// its guaranteed rows are those next to the end, and the whole pages below them wait.
    ///
    /// # Safety
    /// The column lies in the block, after every column walked before it.
    #[cold]
    #[inline(never)]
    pub unsafe fn column_down(
        &mut self,
        end: usize,
        stride: usize,
        room: usize,
        kept: usize,
    ) -> Option<LateRows> {
        let start = end.saturating_sub(stride.saturating_mul(room));
        let guaranteed = end.saturating_sub(stride.saturating_mul(kept.min(room)));
        let last = page_of(guaranteed);
        let late = start
            .checked_next_multiple_of(PAGE)
            .filter(|first| *first < last)
            .and_then(|first| {
                Some((
                    first,
                    u32::try_from(end.checked_sub(last)?).ok()?,
                    u32::try_from(end.checked_sub(first)?).ok()?,
                ))
            });
        let Some((first, till, whole)) = late else {
            return Some(LateRows::WHOLE);
        };
        if !self.commit_to(first) {
            return None;
        }
        self.from = last;
        let account = self.block.block();
        let waiting = account.waiting().saturating_add(last.wrapping_sub(first));
        account.waiting.store(waiting, Ordering::Relaxed);
        Some(LateRows {
            block: Some(self.block),
            till,
            end: whole,
        })
    }

    /// Commit the rest of the block, up to `bytes`: `false` when the system refused the pages.
    pub fn finish(mut self, bytes: usize) -> bool {
        self.commit_to(bytes)
    }
}

/// A memory of a test's that commits as a door does, and says in what order: each commit it was
/// asked, as the first page and the pages from the block's start, and the one it refuses.
#[cfg(any(test, feature = "test-doors"))]
pub mod recorded {
    use super::*;
    use std::cell::RefCell;
    use std::vec::Vec;

    /// What the door was asked on this thread, and the call it refuses, counted from zero.
    #[derive(Default)]
    pub struct Asked {
        /// The first byte of the block the door commits.
        pub base: usize,
        /// Each commit asked, as its first byte from the block's start and its bytes.
        pub commits: Vec<(usize, usize)>,
        /// The call the door refuses, counted from zero.
        pub refuse: Option<usize>,
        calls: usize,
    }

    std::thread_local! {
        pub static ASKED: RefCell<Asked> = RefCell::default();
    }

    /// Start over for a block at `base`.
    pub fn start(base: NonNull<u8>) {
        ASKED.with_borrow_mut(|asked| {
            *asked = Asked {
                base: base.as_ptr() as usize,
                ..Asked::default()
            }
        });
    }

    /// Refuse the call after `more` more, or none.
    pub fn refuse_after(more: Option<usize>) {
        ASKED.with_borrow_mut(|asked| asked.refuse = more.map(|more| asked.calls + more));
    }

    /// What was committed since the last reading, in order: each call's first byte and its bytes.
    pub fn taken() -> Vec<(usize, usize)> {
        ASKED.with_borrow_mut(|asked| core::mem::take(&mut asked.commits))
    }

    /// The door.
    ///
    /// # Safety
    /// As [`CommitDoor`]'s: `at` lies in the block [`start`] was handed last.
    pub unsafe fn door(at: NonNull<u8>, bytes: usize) -> bool {
        ASKED.with_borrow_mut(|asked| {
            let call = asked.calls;
            asked.calls += 1;
            if asked.refuse == Some(call) {
                return false;
            }
            asked
                .commits
                .push((at.as_ptr() as usize - asked.base, bytes));
            true
        })
    }

    /// A zeroed block of whole pages on a page, given back when dropped.
    pub struct Block(pub NonNull<u8>, std::alloc::Layout);

    impl Block {
        /// A block of `pages` pages, which the door commits from here on.
        pub fn of(pages: usize) -> Self {
            let layout = std::alloc::Layout::from_size_align(pages * PAGE, PAGE).expect("a layout");
            // SAFETY: a layout of some bytes.
            let base = unsafe { std::alloc::alloc_zeroed(layout) };
            let base = NonNull::new(base).expect("the test allocator answers");
            start(base);
            Self(base, layout)
        }
    }

    impl Drop for Block {
        fn drop(&mut self) {
            // SAFETY: allocated with this layout, given back once.
            unsafe { std::alloc::dealloc(self.0.as_ptr(), self.1) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::recorded::{door, refuse_after, taken, Block};
    use super::*;

    /// The walk of a block of 100 pages whose one late column starts at page 2 and a half and ends
    /// at page 80 and a half, its first `kept` rows of 1,000 bytes guaranteed.
    fn walked(block: &Block, account: &LateBlock, kept: usize) -> Option<LateRows> {
        let at = 2 * PAGE + PAGE / 2;
        // SAFETY: the account and the block outlive what the walk hands back.
        unsafe {
            let account = LateRef::new(NonNull::from(account));
            let mut walk = OpenCommit::new(block.0, 100, account);
            let rows = walk.column(at, 1000, 78 * PAGE / 1000, kept)?;
            walk.finish(100 * PAGE).then_some(rows)
        }
    }

    /// Everything before the guaranteed rows' last page and after the column's last whole page is
    /// committed, in two calls and in order, and what is left between is what waits. Turned red by a
    /// walk that commits the rest, that leaves a page shared with the next column out, or that
    /// counts the waiting bytes otherwise.
    #[test]
    fn the_walk_commits_all_but_the_whole_pages_past_the_guaranteed_rows() {
        let block = Block::of(100);
        let account = LateBlock::new(door);
        let rows = walked(&block, &account, 10).expect("the door answers");
        // 2.5 pages and 10,000 bytes end in page 4, so page 5 is the first to wait; the column of
        // 319 rows ends in page 80.
        assert_eq!(taken(), [(0, 5 * PAGE), (80 * PAGE, 20 * PAGE)]);
        assert_eq!(account.waiting(), 75 * PAGE);
        assert_eq!(rows.waiting(), 75 * PAGE);
        assert_eq!(
            rows.committed_rows(1000, 319),
            (5 * PAGE - 5 * PAGE / 2) / 1000
        );
    }

    /// A walk is refused a column under where it stands, whose pages it committed already, rather than
    /// count them as waiting. Turned red by a walk that takes its columns in any order.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "a walk goes over its columns by address")]
    fn a_walk_is_refused_a_column_under_where_it_stands() {
        let block = Block::of(20);
        let account = LateBlock::new(door);
        // SAFETY: the account and the block outlive the walk.
        unsafe {
            let account = LateRef::new(NonNull::from(&account));
            let mut walk = OpenCommit::new(block.0, 10 * PAGE, account);
            let _ = walk.column_down(9 * PAGE, 64, 5 * PAGE / 64, 0);
        }
    }

    /// A column guaranteed whole waits for nothing: the block is committed by one call, and a growth
    /// of it asks nothing. Turned red by a walk that splits where nothing waits.
    #[test]
    fn a_column_guaranteed_whole_is_committed_with_its_block() {
        let block = Block::of(100);
        let account = LateBlock::new(door);
        let mut rows = walked(&block, &account, usize::MAX).expect("the door answers");
        assert_eq!(taken(), [(0, 100 * PAGE)]);
        assert_eq!((account.waiting(), rows.waiting()), (0, 0));
        assert_eq!(rows.committed_rows(1000, 319), 319);
        // SAFETY: the rows lie in the block, which stands.
        assert!(unsafe { rows.reach(block.0, 319_000) });
        assert_eq!(taken(), []);
    }

    /// A row past what is committed commits one chunk, once, and every row in it asks nothing; the
    /// last chunk ends at the column's last whole page. Turned red by a growth that commits a page
    /// for each row, that commits twice, or that passes the column's end.
    #[test]
    fn a_column_grows_a_chunk_at_a_time_up_to_its_last_page() {
        let block = Block::of(100);
        let account = LateBlock::new(door);
        let mut rows = walked(&block, &account, 10).expect("the door answers");
        taken();
        let at = 2 * PAGE + PAGE / 2;
        // SAFETY: a byte of the block.
        let first = unsafe { block.0.add(at) };
        for row in 0..319 {
            // SAFETY: the column's first row, in the block, which stands; nothing else grows.
            assert!(unsafe { rows.reach(first, (row + 1) * 1000) });
        }
        let mut chunks = std::vec![];
        let mut from = 5 * PAGE;
        while from < 80 * PAGE {
            let bytes = CHUNK.min(80 * PAGE - from);
            chunks.push((from, bytes));
            from += bytes;
        }
        assert_eq!(taken(), chunks);
        assert_eq!((account.waiting(), rows.waiting()), (0, 0));
    }

    /// Places of one run, each committed as it is asked for: its first bytes at once, no page of it
    /// twice and none of another's, the rest a chunk at a time by the column of its own; a refusal
    /// changes nothing, and a run committed whole hands back columns that are. Turned red by a page
    /// two places share committed by both, by a place that commits its own rest, or by a refused one
    /// counted.
    #[test]
    fn each_place_of_a_run_is_a_column_of_its_own() {
        const PLACE: usize = 20 * PAGE + 64;
        const AT: usize = PAGE + 512;
        let block = Block::of(100);
        let account = LateBlock::new(door);
        // SAFETY: the account and the block outlive the walk and its rows.
        let run = unsafe {
            let account = LateRef::new(NonNull::from(&account));
            let mut walk = OpenCommit::new(block.0, 0, account);
            let run = walk.column(AT, PLACE, 3, 0).expect("the door answers");
            assert!(walk.finish(100 * PAGE));
            run
        };
        assert_eq!(taken(), [(0, 2 * PAGE), (61 * PAGE, 39 * PAGE)]);
        assert_eq!(account.waiting(), 59 * PAGE);
        // SAFETY: a byte of the block.
        let rows = unsafe { block.0.add(AT) };
        // SAFETY: the places lie in the run, each asked for until it is had.
        let place = |index: usize| unsafe { run.place(rows, index * PLACE, PLACE, PAGE, 128) };
        refuse_after(Some(0));
        assert!(place(0).is_none());
        assert_eq!((account.waiting(), taken()), (59 * PAGE, std::vec![]));
        refuse_after(None);
        let mut had: std::vec::Vec<_> = (0..3).map(|index| place(index).expect("a page")).collect();
        assert_eq!(
            taken(),
            [
                (2 * PAGE, PAGE),
                (21 * PAGE, 2 * PAGE),
                (41 * PAGE, 2 * PAGE)
            ]
        );
        assert_eq!(account.waiting(), 54 * PAGE);
        assert_eq!(had[1].waiting(), 18 * PAGE);
        for (index, place) in had.iter_mut().enumerate() {
            // SAFETY: as above; the column's first row lies 128 bytes into its place.
            let first = unsafe { rows.add(index * PLACE + 128) };
            // SAFETY: as above: the last byte before the place's last page.
            assert!(unsafe { place.reach(first, PLACE - PAGE - 128) });
            assert_eq!(place.waiting(), 0);
        }
        assert_eq!(account.waiting(), 0);
        assert!(taken().iter().all(|&(at, bytes)| at + bytes <= 61 * PAGE));
        // SAFETY: a run committed whole asks nothing.
        let whole = unsafe { LateRows::WHOLE.place(rows, 0, PLACE, PAGE, 128) };
        assert_eq!(whole.map(|place| place.waiting()), Some(0));
    }

    /// A row wider than a chunk commits every page it lies in at once. Turned red by a growth that
    /// commits one chunk whatever is asked.
    #[test]
    fn a_row_wider_than_a_chunk_is_committed_whole() {
        let block = Block::of(100);
        let account = LateBlock::new(door);
        let wide = 2 * CHUNK + 1;
        // SAFETY: the account and the block outlive the walk and its rows.
        let mut rows = unsafe {
            let account = LateRef::new(NonNull::from(&account));
            let mut walk = OpenCommit::new(block.0, 0, account);
            walk.column(PAGE, wide, 3, 0).expect("the door answers")
        };
        assert_eq!(taken(), [(0, PAGE)], "the page before the column alone");
        assert_eq!(rows.committed_rows(wide, 3), 0);
        // SAFETY: the column's first row, in the block, which stands; nothing else grows.
        assert!(unsafe { rows.reach(block.0.add(PAGE), wide) });
        assert_eq!(taken(), [(PAGE, 2 * CHUNK + PAGE)]);
        assert_eq!(rows.committed_rows(wide, 3), 1);
    }

    /// A commit the system refuses changes nothing: the row is refused, what waits is as it was, and
    /// the same row asked again is committed. The walk's own refusal hands no column back. Turned
    /// red by a growth that counts the chunk before the door answers.
    #[test]
    fn a_refused_commit_changes_nothing() {
        let block = Block::of(100);
        let account = LateBlock::new(door);
        let mut rows = walked(&block, &account, 10).expect("the door answers");
        let waiting = account.waiting();
        taken();
        refuse_after(Some(0));
        // SAFETY: the column's first row, in the block, which stands; nothing else grows.
        let first = unsafe { block.0.add(2 * PAGE + PAGE / 2) };
        // SAFETY: as above.
        assert!(!unsafe { rows.reach(first, 20_000) });
        assert_eq!(taken(), []);
        assert_eq!((account.waiting(), rows.waiting()), (waiting, waiting));
        // SAFETY: as above.
        assert!(unsafe { rows.reach(first, 20_000) }, "asked again");
        assert_eq!(taken(), [(5 * PAGE, CHUNK)]);
        assert_eq!(account.waiting(), waiting - CHUNK);
        for refused in 0..2 {
            super::recorded::start(block.0);
            refuse_after(Some(refused));
            assert!(walked(&block, &LateBlock::new(door), 10).is_none());
            assert_eq!(taken().len(), refused, "the walk stops at the refusal");
        }
    }

    /// A column whose rows lie down from its end keeps the rows next to the end, and leaves the whole
    /// pages below them; two tables whose rows it holds then commit each chunk once between them, down
    /// to its first whole page, and a chunk refused changes nothing. Turned red by a walk that keeps
    /// the rows of the other end, by a count each table keeps of its own, or by a chunk taken above
    /// the committed ones.
    #[test]
    fn a_column_that_lies_down_from_its_end_grows_down_for_all_its_tables() {
        let block = Block::of(100);
        let account = LateBlock::new(door);
        let end = 90 * PAGE + 400;
        // SAFETY: the account and the block outlive the walk and its rows.
        let rows = unsafe {
            let account = LateRef::new(NonNull::from(&account));
            let mut walk = OpenCommit::new(block.0, 100, account);
            let rows = walk.column_shared(end, 1000, 300, 10);
            assert!(walk.finish(100 * PAGE));
            rows.expect("the door answers")
        };
        // 300 rows start in page 16, whose rest is theirs with what lies before; ten end in page 87.
        let (first, last) = (17 * PAGE, 87 * PAGE);
        assert_eq!(taken(), [(0, first), (last, 13 * PAGE)]);
        assert_eq!(account.waiting(), last - first);
        let (mut one, mut other) = (rows, rows);
        // The two tables' first rows lie in the column's last stride, one past the other.
        // SAFETY: the column's rows, in the block, which stands; nothing else grows.
        let asks = |rows: &mut LateRows, into: usize, needed| unsafe {
            rows.reach_down(block.0.add(end - 1000 + into), 1000, needed)
        };
        assert!(asks(&mut one, 0, 10_000) && asks(&mut other, 400, end - last));
        assert_eq!(taken(), [], "the guaranteed rows");
        refuse_after(Some(0));
        assert!(!asks(&mut one, 0, end - last + 1));
        assert_eq!((account.waiting(), taken()), (last - first, std::vec![]));
        assert!(asks(&mut one, 0, end - last + 1) && asks(&mut other, 400, end - last + CHUNK));
        assert_eq!(taken(), [(last - CHUNK, CHUNK)], "one chunk for the two");
        for needed in (1..=300).map(|rows| rows * 1000) {
            assert!(asks(&mut other, 400, needed) && asks(&mut one, 0, needed));
        }
        let asked: usize = taken().iter().map(|(_, bytes)| bytes).sum();
        assert_eq!((account.waiting(), asked), (0, last - first - CHUNK));
    }

    /// A column of one table's own whose rows lie down from its end grows down from there beside a
    /// shared one, each by its own count: the pages one asks for are none of the other's. Turned red
    /// by a table that asks by the shared column's count or from its end.
    #[test]
    fn a_column_of_its_own_grows_down_beside_a_shared_one() {
        let block = Block::of(100);
        let account = LateBlock::new(door);
        let (own, shared) = (40 * PAGE, 90 * PAGE);
        // SAFETY: the account and the block outlive the walk and its rows.
        let (mut alone, mut among) = unsafe {
            let account = LateRef::new(NonNull::from(&account));
            let mut walk = OpenCommit::new(block.0, 0, account);
            let alone = walk.column_down(own, 1024, 120, 4);
            let among = walk.column_shared(shared, 1024, 120, 4);
            assert!(walk.finish(100 * PAGE));
            alone.zip(among).expect("the door answers")
        };
        taken();
        let waits = account.waiting();
        assert_eq!(waits, 2 * 29 * PAGE, "all but a page of each");
        // SAFETY: each column's rows, in the block, which stands; one grows at a time.
        let asks = |rows: &mut LateRows, end: usize, needed| unsafe {
            rows.reach_down(block.0.add(end - 1024), 1024, needed)
        };
        assert!(asks(&mut alone, own, 4096) && asks(&mut among, shared, 4096));
        assert_eq!(taken(), [], "the guaranteed rows");
        assert!(asks(&mut alone, own, 4097));
        assert_eq!(taken(), [(own - PAGE - CHUNK, CHUNK)]);
        assert!(asks(&mut among, shared, 4097));
        assert_eq!(taken(), [(shared - PAGE - CHUNK, CHUNK)]);
        assert!(asks(&mut alone, own, 120 * 1024) && asks(&mut among, shared, 120 * 1024));
        assert_eq!(account.waiting(), 0);
    }

    /// The zero bytes of a column's place are a column committed whole, which asks no door. Turned
    /// red by a none that is not zero.
    #[test]
    fn zero_bytes_are_a_column_committed_whole() {
        // SAFETY: `LateRows` is `ZeroEmpty`.
        let mut rows: LateRows = unsafe { core::mem::zeroed() };
        assert_eq!(rows.waiting(), 0);
        // SAFETY: no block is named, so nothing is reached.
        assert!(unsafe { rows.reach(NonNull::dangling(), usize::MAX) });
    }

    /// A column of many keeps its count beside the walk's account, commits a chunk for the first row past
    /// what is committed, and says a refusal until the system gives a page again. Turned red by one that
    /// counts in the account, that commits a page for each row, or whose refusal stands for good.
    #[test]
    fn a_column_of_many_grows_a_chunk_at_a_time_and_asks_again_after_a_refusal() {
        let block = Block::of(100);
        let account = LateBlock::new(door);
        let at = 2 * PAGE;
        // SAFETY: the account and the block outlive what the walk hands back.
        let rows = unsafe {
            let mut walk = OpenCommit::new(block.0, 0, LateRef::new(NonNull::from(&account)));
            let rows = walk
                .column_of_many(at, 1024, 40 * PAGE / 1024, 5)
                .expect("the door answers");
            assert!(walk.finish(100 * PAGE));
            rows
        };
        assert_eq!(taken(), [(0, 4 * PAGE), (42 * PAGE, 58 * PAGE)]);
        assert_eq!((account.waiting(), rows.waiting()), (0, 38 * PAGE));
        assert_eq!(rows.committed_rows(1024, 160), 8);
        // SAFETY: the block stands, and the first row of its column lies in it.
        let reach = |needed| unsafe { rows.reach(block.0.add(at), needed) };
        assert!(reach(8 * 1024));
        assert_eq!(taken(), []);
        refuse_after(Some(0));
        assert!(!reach(9 * 1024));
        assert!(rows.is_refused());
        assert_eq!(rows.committed_rows(1024, 160), 8);
        assert!(reach(9 * 1024));
        assert!(!rows.is_refused());
        assert_eq!(taken(), [(4 * PAGE, CHUNK)]);
        assert_eq!(rows.committed_rows(1024, 160), 72);
        assert!(reach(160 * 1024));
        assert_eq!(rows.waiting(), 0);
        assert_eq!(rows.committed_rows(1024, 160), 160);
        // SAFETY: as above.
        let named = unsafe { SharedRef::new(NonNull::from(&rows)) };
        assert_eq!(named.rows().waiting(), 0);
    }
}
