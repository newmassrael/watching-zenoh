// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one block a dictionary of key ids lies in: the count of its holders, its rows, its text, and
//! what the document the text is states beside its list ([`Making::keep_beside`]).
//! The caller that reads the dictionary says where the block is taken and given back
//! ([`BlockDoor`]), so one that holds memory for its objects already lends it there.

use core::alloc::Layout;
#[cfg(feature = "process-runtime")]
use core::any::TypeId;
use core::fmt;
#[cfg(feature = "process-runtime")]
use core::mem::MaybeUninit;
use core::mem::{align_of, size_of};
use core::ops::Range;
use core::ptr::NonNull;
#[cfg(feature = "process-runtime")]
use core::sync::atomic::{fence, Ordering};

use wz_own::{CountLayout, DynCount, Owed};

use super::Entry;
use crate::caps;

/// The alignment of the block a [`BlockDoor`] answers.
pub const BLOCK_ALIGN: usize = align_of::<Head>();

/// Where the block of a dictionary is taken and given back.
pub struct BlockDoor {
    take: fn(usize) -> Option<(NonNull<u8>, usize)>,
    give: unsafe fn(NonNull<u8>, usize),
}

impl BlockDoor {
    /// The door that takes a block of at least as many bytes as it is asked for by `take`, which
    /// answers how many it has, and gives it back by `give`, handed those bytes again.
    ///
    /// # Safety
    /// A block `take` answers is aligned to [`BLOCK_ALIGN`], and its bytes are valid for reads and
    /// writes from any thread and nothing else's until `give` is handed it. Handing `give` such a
    /// block, once, from any thread, is sound.
    pub const unsafe fn new(
        take: fn(usize) -> Option<(NonNull<u8>, usize)>,
        give: unsafe fn(NonNull<u8>, usize),
    ) -> Self {
        Self { take, give }
    }

    /// The global heap's.
    // SAFETY: `heap_block` answers a block of the heap of the alignment, and `give_heap_block`
    // gives back one it answered.
    pub const HEAP: &'static Self = &unsafe { Self::new(heap_block, give_heap_block) };
}

fn heap_layout(bytes: usize) -> Option<Layout> {
    Layout::from_size_align(bytes, BLOCK_ALIGN).ok()
}

/// A block of `bytes` bytes of the global heap: [`BlockDoor::HEAP`]'s, for a door that falls back
/// to it.
pub fn heap_block(bytes: usize) -> Option<(NonNull<u8>, usize)> {
    Some((wz_heap::take_block(heap_layout(bytes)?, false)?, bytes))
}

/// Give back a block [`heap_block`] answered.
///
/// # Safety
/// `heap_block` answered `at` for `bytes`, and it is given back once and read by nothing after.
pub unsafe fn give_heap_block(at: NonNull<u8>, bytes: usize) {
    if let Some(layout) = heap_layout(bytes) {
        // SAFETY: the caller's contract; the layout is the one the block was taken with.
        unsafe { wz_heap::give_block(at, layout) };
    }
}

/// The bytes of a place that holds the block of a dictionary of as many entries as the build lets a
/// session hold, where they take no more text each than a list may beside its keys: what a program
/// that lays its places out before it reads a dictionary sizes one by.
pub const PLACE_BYTES: usize =
    size_of::<Head>() + caps::MAX_SHARED_KEY_IDS * (size_of::<Entry>() + super::BESIDE_A_KEY);

/// What a block begins with; the rows follow it, and the text follows the room of the rows.
#[repr(C)]
struct Head {
    holders: DynCount,
    door: &'static BlockDoor,
    /// The bytes the door answered.
    bytes: usize,
    /// How many rows the block has room for, and how many it holds.
    row_room: u32,
    rows: u32,
    /// How many bytes the block has room for past the rows, and how many of them are its text.
    text_room: u32,
    text: u32,
    /// Where a document's list lies in the text, and how many bytes it is; 0 where the text holds
    /// the keys alone.
    list_at: u32,
    list: u32,
    /// How many bytes past the text are what a document states beside its list; 0 for a text no
    /// document is known by.
    #[cfg(feature = "process-runtime")]
    stated: u32,
    /// Whether the door answered more bytes than were asked for: a place of its own size, which a
    /// smaller block would not spare it.
    placed: bool,
    /// Whether the process has named the block ([`live`]): what it holds is then written no more.
    #[cfg(feature = "process-runtime")]
    named: bool,
}

// A row lies where the head ends.
const _: () = assert!(
    size_of::<Head>().is_multiple_of(align_of::<Entry>()) && align_of::<Entry>() <= BLOCK_ALIGN
);

// SAFETY: a head's count is its first field, and the block is given back by the last run of it.
unsafe impl CountLayout for Head {
    type Target = Head;

    fn count(at: NonNull<Head>) -> NonNull<DynCount> {
        at.cast()
    }
}

/// The bytes a block of `bytes` has for its text past room for `rows` rows; `None` where it has no
/// room for them.
fn text_room(bytes: usize, rows: usize) -> Option<u32> {
    let rows = size_of::<Head>().checked_add(rows.checked_mul(size_of::<Entry>())?)?;
    u32::try_from(bytes.checked_sub(rows)?).ok()
}

/// Give back the block whose count this is, its last holder gone.
///
/// # Safety
/// `count` is a block's, with no holder left.
unsafe fn let_go(count: NonNull<DynCount>) {
    let at = count.cast::<Head>();
    #[cfg(feature = "process-runtime")]
    live::forget(at);
    // SAFETY: the caller's contract: the head stands, and nothing reads it after the block is
    // given to the door that answered it, with the bytes it answered.
    unsafe {
        let (door, bytes) = (at.as_ref().door, at.as_ref().bytes);
        (door.give)(at.cast(), bytes);
    }
}

/// A holder of a dictionary's block, which it reads.
#[derive(Clone)]
pub(super) struct IdsBlock(Owed<Head>);

impl IdsBlock {
    fn head(&self) -> &Head {
        // SAFETY: the head of a held block is written, and changed only by its one holder
        // ([`Making`]), which borrows itself for it.
        unsafe { self.0.at().as_ref() }
    }

    /// Where the rows begin.
    fn rows_at(&self) -> NonNull<Entry> {
        // SAFETY: the rows' room follows the head in the block, or its end does.
        unsafe { self.0.at().add(1) }.cast()
    }

    /// Where the text begins.
    fn text_at(&self) -> NonNull<u8> {
        // SAFETY: the text's room follows the rows' in the block, or its end does.
        unsafe { self.rows_at().add(self.head().row_room as usize) }.cast()
    }

    pub(super) fn rows(&self) -> &[Entry] {
        // SAFETY: that many rows are written, and changed only by a block's one holder.
        unsafe { core::slice::from_raw_parts(self.rows_at().as_ptr(), self.head().rows as usize) }
    }

    pub(super) fn text(&self) -> &str {
        // SAFETY: that many bytes are written, each run of them a `str` whole, and changed only by
        // a block's one holder.
        unsafe {
            core::str::from_utf8_unchecked(core::slice::from_raw_parts(
                self.text_at().as_ptr(),
                self.head().text as usize,
            ))
        }
    }

    /// Where a document's list lies in the text, for a text that holds one.
    pub(super) fn list(&self) -> Option<Range<usize>> {
        let (at, len) = (self.head().list_at as usize, self.head().list as usize);
        (len != 0).then(|| at..at.saturating_add(len))
    }

    /// The document the text is, for one its reader kept ([`Making::keep_beside`]).
    #[cfg(feature = "process-runtime")]
    pub(super) fn document(&self) -> Option<&str> {
        (self.head().stated != 0).then(|| self.text())
    }

    /// What the document states beside its list, as its reader had it kept: the value, and the
    /// numbers after it. `None` where nothing is kept, and for another type than the value's.
    #[cfg(feature = "process-runtime")]
    pub(super) fn beside<T: Copy + Send + Sync + 'static>(
        &self,
    ) -> Option<(T, impl Iterator<Item = usize> + '_)> {
        let head = self.head();
        // SAFETY: that many bytes past the text lie in the block, changed only by its one holder,
        // and none is read as more than room.
        let mut beside = ReadBesideList(unsafe {
            core::slice::from_raw_parts(
                self.text_at().add(head.text as usize).cast().as_ptr(),
                head.stated as usize,
            )
        });
        // SAFETY: `Making::keep_beside` alone puts anything there, the type of its value first.
        if unsafe { beside.next::<TypeId>() }? != TypeId::of::<T>() {
            return None;
        }
        // SAFETY: the value of that type follows it.
        let value = unsafe { beside.next::<T>() }?;
        // SAFETY: numbers alone follow the value.
        let numbers = core::iter::from_fn(move || unsafe { beside.next::<usize>() });
        Some((value, numbers))
    }

    /// How many bytes a text beside the rows may be and take no more memory than the block is: what
    /// a place of its own size has past them, and 0 for a block of the bytes asked for.
    pub(super) fn place_for_text(&self) -> usize {
        let head = self.head();
        if !head.placed {
            return 0;
        }
        text_room(head.bytes, head.rows as usize).map_or(0, |room| room as usize)
    }

    /// Whether `other` holds the same block.
    pub(super) fn is(&self, other: &Self) -> bool {
        self.0.at() == other.0.at()
    }
}

impl fmt::Debug for IdsBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IdsBlock")
            .field("rows", &self.rows())
            .field("text", &self.text())
            .finish()
    }
}

/// A block being written, by its one holder.
pub(super) struct Making(IdsBlock);

impl Making {
    /// A block with room for `rows` rows and `text` bytes of text at least, of `door`.
    pub(super) fn taken(door: &'static BlockDoor, rows: usize, text: usize) -> Option<Self> {
        let asked = size_of::<Head>()
            .checked_add(rows.checked_mul(size_of::<Entry>())?)?
            .checked_add(text)?;
        let (at, bytes) = (door.take)(asked)?;
        let (Ok(row_room), Some(text_room)) = (u32::try_from(rows), text_room(bytes, rows)) else {
            // SAFETY: the door answered the block just now.
            unsafe { (door.give)(at, bytes) };
            return None;
        };
        let head = at.cast::<Head>();
        // SAFETY: the block has the bytes of a head, aligned for one, and is this call's alone; the
        // head's count is of the one holder made of it here.
        let block = unsafe {
            head.as_ptr().write(Head {
                holders: DynCount::new(let_go),
                door,
                bytes,
                row_room,
                rows: 0,
                text_room,
                text: 0,
                list_at: 0,
                list: 0,
                #[cfg(feature = "process-runtime")]
                stated: 0,
                placed: bytes != asked,
                #[cfg(feature = "process-runtime")]
                named: false,
            });
            IdsBlock(Owed::from_raw(head))
        };
        Some(Self(block))
    }

    /// The block of `block`, to be written further by its one holder before the process names it;
    /// `block` where it has more, or was named.
    #[cfg(feature = "process-runtime")]
    pub(super) fn again(block: IdsBlock) -> Result<Self, IdsBlock> {
        if block.0.holders() != 1 || block.head().named {
            return Err(block);
        }
        // What a holder that let go read of the block is read before it is written again. No other
        // holder is made of it meanwhile: it is named nowhere to be found by.
        fence(Ordering::Acquire);
        Ok(Self(block))
    }

    pub(super) fn rows(&self) -> &[Entry] {
        self.0.rows()
    }

    pub(super) fn text(&self) -> &str {
        self.0.text()
    }

    pub(super) fn place_for_text(&self) -> usize {
        self.0.place_for_text()
    }

    fn head_mut(&mut self) -> &mut Head {
        // SAFETY: this is the block's one holder, borrowed for as long as the head is.
        unsafe { self.0 .0.at().as_mut() }
    }

    pub(super) fn rows_mut(&mut self) -> &mut [Entry] {
        let rows = self.0.head().rows as usize;
        // SAFETY: that many rows are written, and this is the block's one holder, borrowed for as
        // long as they are.
        unsafe { core::slice::from_raw_parts_mut(self.0.rows_at().as_ptr(), rows) }
    }

    /// Put `row` at the place `at`, those from there on one place further.
    pub(super) fn insert(&mut self, at: usize, row: Entry) -> Option<()> {
        let head = self.0.head();
        let (rows, room) = (head.rows as usize, head.row_room as usize);
        let after = rows.checked_sub(at)?;
        if rows == room {
            let (held, text_room) = (head.text as usize, head.text_room as usize);
            let more = room.saturating_mul(2).max(1);
            if !self.redivided(more, held) && !self.redivided(rows.checked_add(1)?, held) {
                *self = self.moved(more, text_room)?;
            }
        }
        // SAFETY: `at` is at most the count of the rows, and the room has one more than they are.
        unsafe {
            let place = self.0.rows_at().as_ptr().add(at);
            core::ptr::copy(place, place.add(1), after);
            place.write(row);
        }
        self.head_mut().rows = u32::try_from(rows.checked_add(1)?).ok()?;
        Some(())
    }

    /// Put `text` at the end of the text.
    pub(super) fn push_text(&mut self, text: &str) -> Option<()> {
        let head = self.0.head();
        let (held, room) = (head.text as usize, head.text_room as usize);
        let whole = held.checked_add(text.len())?;
        if whole > room {
            let rows = head.row_room as usize;
            if !self.redivided(rows, whole) {
                *self = self.moved(rows, whole.max(room.saturating_mul(2)))?;
            }
        }
        // SAFETY: the room holds the text held and this after it, and this is the block's one
        // holder, so `text` is none of it.
        unsafe {
            let end = self.0.text_at().as_ptr().add(held);
            core::ptr::copy_nonoverlapping(text.as_ptr(), end, text.len());
        }
        self.head_mut().text = u32::try_from(whole).ok()?;
        Some(())
    }

    /// Put `text`, in which a document's list lies at `list`, in the block that holds none.
    pub(super) fn hold(&mut self, text: &str, list: Range<usize>) -> Option<()> {
        let at = u32::try_from(list.start).ok()?;
        let bytes = u32::try_from(list.len()).ok()?;
        self.push_text(text)?;
        let head = self.head_mut();
        head.list_at = at;
        head.list = bytes;
        Some(())
    }

    /// Have the document the text is known again by it, with `value` and `numbers` beside it, past
    /// the text. Nothing is kept where the block has no room for them, and where the text is not a
    /// document's: its list is a member of its, so no list begins one.
    #[cfg(feature = "process-runtime")]
    pub(super) fn keep_beside<T: Copy + Send + Sync + 'static>(
        &mut self,
        value: &T,
        mut numbers: impl Iterator<Item = usize>,
    ) {
        if self.0.head().list_at == 0 {
            return;
        }
        let mut beside = BesideList {
            block: self,
            bytes: 0,
        };
        let kept = beside
            .put(&TypeId::of::<T>())
            .and_then(|()| beside.put(value))
            .and_then(|()| numbers.try_for_each(|number| beside.put(&number)));
        if kept.is_some() {
            let bytes = beside.bytes;
            self.head_mut().stated = bytes;
        }
    }

    /// The block as it was written, named for the process to find ([`live::held`]).
    #[cfg(feature = "process-runtime")]
    pub(super) fn named(mut self) -> IdsBlock {
        self.head_mut().named = true;
        live::name(&self.0);
        self.0
    }

    /// Divide the block's bytes anew, for `rows` rows and at least `text` bytes of text, neither fewer
    /// than are held; whether it has them.
    fn redivided(&mut self, rows: usize, text: usize) -> bool {
        let head = self.0.head();
        let held = head.text as usize;
        let (Some(text_room), Ok(row_room)) = (text_room(head.bytes, rows), u32::try_from(rows))
        else {
            return false;
        };
        if (text_room as usize) < text {
            return false;
        }
        let from = self.0.text_at();
        let head = self.head_mut();
        head.row_room = row_room;
        head.text_room = text_room;
        // SAFETY: the text's bytes lie in the block at both places, and this is its one holder.
        unsafe { core::ptr::copy(from.as_ptr(), self.0.text_at().as_ptr(), held) };
        true
    }

    /// Another block of the door's with room for `rows` rows and `text` bytes of text, neither fewer
    /// than are held, and what this one holds in it.
    fn moved(&self, rows: usize, text: usize) -> Option<Self> {
        let from = self.0.head();
        let mut to = Self::taken(from.door, rows, text)?;
        // Within the room, so neither moves again.
        for (at, row) in self.rows().iter().enumerate() {
            to.insert(at, *row)?;
        }
        to.push_text(self.text())?;
        let head = to.head_mut();
        head.list_at = from.list_at;
        head.list = from.list;
        Some(to)
    }

    /// The block to be shared. One much wider than what it holds is given up for one that fits,
    /// where the door has one.
    pub(super) fn fitted(mut self) -> IdsBlock {
        let (rows, text) = (self.rows().len(), self.text().len());
        let used = size_of::<Head>()
            .saturating_add(rows.saturating_mul(size_of::<Entry>()))
            .saturating_add(text);
        let spare = self.0.head().bytes.saturating_sub(used);
        if !self.0.head().placed && spare > used / 8 {
            // Refused, the wider block stands.
            if let Some(fits) = self.moved(rows, text) {
                self = fits;
            }
        }
        self.0
    }
}

/// What a document states beside its list, put where it lies: past the document's text, in the room
/// its block has there.
#[cfg(feature = "process-runtime")]
struct BesideList<'b> {
    block: &'b mut Making,
    bytes: u32,
}

#[cfg(feature = "process-runtime")]
impl BesideList<'_> {
    /// Put `value` after what was put before it; `None` where the block has no room for it.
    fn put<T: Copy + Send + Sync + 'static>(&mut self, value: &T) -> Option<()> {
        let head = self.block.0.head();
        let from = head.text.checked_add(self.bytes)?;
        let bytes = self
            .bytes
            .checked_add(u32::try_from(size_of::<T>()).ok()?)?;
        if head.text.checked_add(bytes)? > head.text_room {
            return None;
        }
        // SAFETY: the room holds the value past the text and what was put before it, and this is the
        // block's one holder, so `value` is none of it.
        unsafe {
            let at = self.block.0.text_at().add(from as usize);
            core::ptr::copy_nonoverlapping(
                core::ptr::from_ref(value).cast::<MaybeUninit<u8>>(),
                at.cast().as_ptr(),
                size_of::<T>(),
            );
        }
        self.bytes = bytes;
        Some(())
    }
}

/// What a document states beside its list, read where it was put, in the order it was
/// ([`BesideList::put`]).
#[cfg(feature = "process-runtime")]
struct ReadBesideList<'b>(&'b [MaybeUninit<u8>]);

#[cfg(feature = "process-runtime")]
impl ReadBesideList<'_> {
    /// The value put after the ones read; `None` past the last.
    ///
    /// # Safety
    /// That value was put as a `T`.
    unsafe fn next<T: Copy + Send + Sync + 'static>(&mut self) -> Option<T> {
        let (value, rest) = self.0.split_at_checked(size_of::<T>())?;
        self.0 = rest;
        // SAFETY: the caller's contract: the bytes of a `T`, at whatever place they lie.
        Some(unsafe { value.as_ptr().cast::<T>().read_unaligned() })
    }
}

/// The bytes of the block of a dictionary of `rows` entries and `text` bytes of text.
#[cfg(all(test, not(feature = "heap-tables-refused")))]
pub(super) fn held_bytes(rows: usize, text: usize) -> usize {
    size_of::<Head>() + rows * size_of::<Entry>() + text
}

impl fmt::Write for Making {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.push_text(text).ok_or(fmt::Error)
    }
}

/// The dictionary a document last stated to this process, while a session or a config holds it: the
/// sessions of a program are opened from one document, and one that states the list the others were
/// opened with shares their dictionary. One is enough for that, and the lock is taken where a
/// document is read and where a dictionary's last holder lets go of it.
#[cfg(feature = "process-runtime")]
pub(super) mod live {
    use super::{Head, IdsBlock, NonNull, Owed};
    use wz_platform::sync::Lock;

    /// The place of a block its holders give back only once it is named here no more.
    struct Named(NonNull<Head>);

    // SAFETY: the block at the place is read by any thread ([`IdsBlock`]).
    unsafe impl Send for Named {}

    static LIVE: Lock<Option<Named>> = Lock::new(None);

    /// Another holder of the live dictionary's block.
    pub(crate) fn held() -> Option<IdsBlock> {
        LIVE.with(|live| {
            let named = live.as_ref()?;
            // SAFETY: a block named here is not given back before its last holder has taken the
            // name out, under this lock, so its count stands.
            unsafe { Owed::retain_live(named.0) }.map(IdsBlock)
        })
    }

    /// Name the block `block` holds.
    pub(crate) fn name(block: &IdsBlock) {
        LIVE.with(|live| *live = Some(Named(block.0.at())));
    }

    /// Take the name of the block at `at` out, where it is the one named.
    pub(super) fn forget(at: NonNull<Head>) {
        LIVE.with(|live| {
            if live.as_ref().is_some_and(|named| named.0 == at) {
                *live = None;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    std::thread_local! {
        /// The bytes of the blocks this thread's door gave out and has not had back, and how many
        /// it gave out.
        static OUT: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    }

    fn counted(bytes: usize) -> Option<(NonNull<u8>, usize)> {
        let taken = heap_block(bytes)?;
        OUT.with(|out| out.set((out.get().0 + bytes, out.get().1 + 1)));
        Some(taken)
    }

    unsafe fn give_counted(at: NonNull<u8>, bytes: usize) {
        OUT.with(|out| out.set((out.get().0 - bytes, out.get().1)));
        // SAFETY: the caller's contract, of a block `counted` took of the heap.
        unsafe { give_heap_block(at, bytes) };
    }

    // SAFETY: the heap's door, counted.
    static COUNTED: BlockDoor = unsafe { BlockDoor::new(counted, give_counted) };

    /// A place of its own size, whatever is asked of it within that.
    const PLACE: usize = 512;

    fn place(bytes: usize) -> Option<(NonNull<u8>, usize)> {
        if bytes > PLACE {
            return None;
        }
        counted(PLACE)
    }

    // SAFETY: as `COUNTED`: a block of the place's bytes, which it says.
    static PLACED: BlockDoor = unsafe { BlockDoor::new(place, give_counted) };

    fn row(id: u16) -> Entry {
        Entry {
            at: u32::from(id),
            len: 1,
            id,
            tail: 0,
            by_key: 0,
        }
    }

    fn ids(rows: &[Entry]) -> std::vec::Vec<u16> {
        rows.iter().map(|row| row.id).collect()
    }

    /// What is written past the room is moved to a wider block with what was written before it, and
    /// the block left is given back. Turned red by a move that leaves a row or the text behind, or
    /// a block kept.
    #[test]
    fn a_block_written_past_its_room_moves_whole() {
        let mut making = Making::taken(&COUNTED, 1, 2).expect("a block");
        for id in [2, 4, 6] {
            making.insert(making.rows().len(), row(id)).expect("room");
            making.push_text("ab").expect("room");
        }
        making.insert(0, row(1)).expect("room");
        making.insert(2, row(3)).expect("room");
        assert_eq!(ids(making.rows()), [1, 2, 3, 4, 6]);
        assert_eq!(making.text(), "ababab");
        assert!(making.insert(9, row(9)).is_none(), "past the rows");
        let block = making.fitted();
        assert_eq!(ids(block.rows()), [1, 2, 3, 4, 6]);
        assert_eq!(block.text(), "ababab");
        let used = size_of::<Head>() + 5 * size_of::<Entry>() + 6;
        assert_eq!(OUT.with(Cell::get).0, used, "one block, of what it holds");
        drop(block);
        assert_eq!(OUT.with(Cell::get).0, 0);
    }

    /// The block goes back when its last holder lets go, and not before. Turned red by a holder
    /// that takes no count.
    #[test]
    fn a_block_is_given_back_by_its_last_holder() {
        let mut making = Making::taken(&COUNTED, 1, 1).expect("a block");
        making.push_text("a").expect("room");
        making.insert(0, row(1)).expect("room");
        let block = making.fitted();
        let other = block.clone();
        assert!(block.is(&other));
        let out = OUT.with(Cell::get);
        assert_eq!(out.1, 1, "one block for the two holders");
        drop(block);
        assert_eq!(OUT.with(Cell::get), out);
        assert_eq!(other.text(), "a");
        drop(other);
        assert_eq!(OUT.with(Cell::get).0, 0);
    }

    /// A place of its own size is written past what was asked of it before another block is taken,
    /// and is not given up for one that fits. Turned red by a door's answer read as what was asked.
    #[test]
    fn a_place_of_its_own_size_is_used_whole() {
        let mut making = Making::taken(&PLACED, 1, 1).expect("the place");
        for id in 1..=4 {
            making.insert(making.rows().len(), row(id)).expect("room");
            making.push_text("text").expect("room");
        }
        let block = making.fitted();
        assert_eq!(ids(block.rows()), [1, 2, 3, 4]);
        assert_eq!(block.text(), "texttexttexttext");
        assert_eq!(OUT.with(Cell::get), (PLACE, 1));
        assert_eq!(
            block.place_for_text(),
            PLACE - size_of::<Head>() - 4 * size_of::<Entry>()
        );
        assert!(Making::taken(&PLACED, 40, 0).is_none(), "past the place");
    }
}
