// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `z_owned_string_array_t`, the array of strings a hello lends its locators in and the
//! connectivity plane lends a transport's.
//!
//! Its own module, not part of
#![cfg_attr(
    any(feature = "scout", feature = "scout-mcu"),
    doc = "[`crate::scout`],"
)]
#![cfg_attr(
    not(any(feature = "scout", feature = "scout-mcu")),
    doc = "`crate::scout` (a module of the builds with `scout` or `scout-mcu`),"
)]
//! because the array is not scouting's alone: a build without `z_scout` keeps the type the
//! connectivity plane returns.
//!
//! A C program stack-allocates the owned form (32 B, measured against the pinned headers); the
//! contents are wz's — pico's header never dereferences the fields, every read goes through an
//! exported accessor, so a handle in slot 0 with zero padding to the pico size is faithful.

use core::ffi::c_void;
use core::mem::{size_of, ManuallyDrop};
use core::ptr::NonNull;

use crate::abi::z_loaned_string_t;
use crate::bytes::{Block, ByteBuf, NoRoom};
use crate::result::ZResult;

/// One string-array entry of `bytes` as the program gave them, UTF-8 or not, in one block of the
/// payload pools of its own, or `NoRoom` when they have none for it. A copy's block holds its view
/// followed by the bytes the view reads and a terminator, as pico copies a string's, so an entry of
/// no bytes is a C string too. An alias's view reads the caller's bytes where they lie, so a change
/// the caller makes there is read through the array. An entry is the block itself, so the view's address survives a push that
/// widens the row of entries (the row moves the entry's pointer, never the block). The pools hold
/// every part of an owned array, as they hold a string's bytes, so an array made while sessions run
/// takes nothing from the heap.
fn entry_of(bytes: &[u8], kept: Kept) -> Result<Block, NoRoom> {
    let view = size_of::<z_loaned_string_t>();
    let copied = match kept {
        Kept::Copy => bytes.len(),
        Kept::Alias => 0,
    };
    let room = copied.checked_add(view.wrapping_add(1)).ok_or(NoRoom)?;
    let block = Block::with_room(room, 0).ok_or(NoRoom)?;
    let at = block.contents();
    // SAFETY: a new block of `room` bytes, of one holder and apart from `bytes`, its contents
    // aligned to 16: the bytes copied and their terminator are written past the view, and the view
    // at the start.
    unsafe {
        let past = at.add(view);
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), past, copied);
        past.add(copied).write(0);
        at.cast::<z_loaned_string_t>().write(z_loaned_string_t {
            _start: match kept {
                Kept::Copy => past,
                Kept::Alias => bytes.as_ptr(),
            },
            _len: bytes.len(),
        });
    }
    Ok(block)
}

/// What an entry keeps of the string it is pushed: a copy of its bytes, or the place they lie in,
/// which the program keeps standing while the array reads them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kept {
    Copy,
    Alias,
}

/// The view of `entry`, which reads the bytes after it, or its caller's.
///
/// # Safety
/// `entry` is a block [`entry_of`] made.
unsafe fn entry_view(entry: &Block) -> &z_loaned_string_t {
    // SAFETY: the caller's: the block holds its view, written when it was made, while it lives.
    unsafe { &*entry.contents().cast::<z_loaned_string_t>() }
}

/// What every array a handle names is read through: where its strings' views lie and how many
/// there are. It owns none of them, so a value of it is plain data with nothing to let go of, and
/// an object that lends its own strings holds one ([`Self::lent`]) with no owning form inside it.
/// An array that owns its strings is a [`HeldArray`], whose block holds this head first.
#[derive(Clone, Copy)]
pub(crate) struct StringArrayState {
    reads: Reads,
}

#[derive(Clone, Copy)]
enum Reads {
    /// The entries of the [`HeldArray`] this head leads, which lie after it.
    Owned { entries: *const Block, len: usize },
    /// Views of strings another object owns, read in place for as long as the lender keeps them
    /// (`StringArrayState::lent`): a scouted Hello's locators, handed to a scout's callback with
    /// no copy. Only scouting lends them, so a build without it reads no array of this kind.
    #[cfg(any(feature = "scout", feature = "scout-mcu", test))]
    Lent {
        views: *const z_loaned_string_t,
        len: usize,
    },
}

/// An array that owns its strings: one block of the payload pools, the head its readers read and
/// the entries after it. The address of its head is the handle a program holds it by
/// ([`Self::handle`]), so a reader that knows only the head reads it. A push past the block's room
/// moves the head and the entries to a block of its own of twice the room, and the array's handle
/// with them; an entry's view never moves, as its own block holds it. An array of no strings has no
/// block and is the null one, as zenoh-pico's is, so a program's check answers the same of both.
pub(crate) struct HeldArray(Option<Block>);

impl HeldArray {
    /// Where the entries lie in the block.
    const ENTRIES_AT: usize = size_of::<StringArrayState>();

    /// The entries a push that finds no room asks room for at the least.
    const FIRST: usize = 4;

    /// An array of no strings with room for the `entries` its maker pushes next, no block for none,
    /// or `NoRoom` when the pools have no block for it.
    fn with_room(entries: usize) -> Result<Self, NoRoom> {
        Ok(Self(match entries {
            0 => None,
            entries => Some(Self::block_for(entries)?),
        }))
    }

    /// A block of an array of no strings with room for at least `entries`, or `NoRoom` when the
    /// pools have none.
    fn block_for(entries: usize) -> Result<Block, NoRoom> {
        let room = entries
            .checked_mul(size_of::<Block>())
            .and_then(|row| row.checked_add(Self::ENTRIES_AT))
            .ok_or(NoRoom)?;
        let block = Block::with_room(room, 0).ok_or(NoRoom)?;
        Self::lay(&block, 0);
        Ok(block)
    }

    /// An array of copies of `items`, about `count` of them, or [`NoRoom`] with nothing kept when
    /// the pools have no block for an entry or the array: a link's NICs (`link-accessors`).
    #[cfg(any(test, feature = "link-accessors"))]
    pub(crate) fn of_copies<'a>(
        count: usize,
        items: impl Iterator<Item = &'a [u8]>,
    ) -> Result<Self, NoRoom> {
        let mut array = Self::with_room(count)?;
        for bytes in items {
            array.push(bytes, Kept::Copy)?;
        }
        Ok(array)
    }

    /// Where the entries lie in an array's `block`, after the head.
    fn entries(block: &Block) -> *mut Block {
        block
            .contents()
            .wrapping_add(Self::ENTRIES_AT)
            .cast::<Block>()
    }

    /// Lay the head of `block` over its first `len` entries.
    fn lay(block: &Block, len: usize) {
        let head = StringArrayState {
            reads: Reads::Owned {
                entries: Self::entries(block),
                len,
            },
        };
        // SAFETY: the block starts with room for the head, aligned to 16, and only its one holder
        // writes it.
        unsafe { block.contents().cast::<StringArrayState>().write(head) };
    }

    /// Whether `block` has room for an entry past its first `len`.
    fn has_room_past(block: &Block, len: usize) -> bool {
        // The entries of a block's bytes, which no count of them can pass the address space in.
        let end = len
            .saturating_add(1)
            .saturating_mul(size_of::<Block>())
            .saturating_add(Self::ENTRIES_AT);
        end <= block.room()
    }

    /// Put `bytes` after the last string, `kept` as it says, or `NoRoom` with the array as it was
    /// when the pools have no block for the entry or for a wider array. Never inlined: the push
    /// doors and a deep copy add their entries through this one body.
    #[inline(never)]
    fn push(&mut self, bytes: &[u8], kept: Kept) -> Result<(), NoRoom> {
        let entry = entry_of(bytes, kept)?;
        let len = self.len();
        let block = match &self.0 {
            Some(block) if Self::has_room_past(block, len) => block,
            narrow => {
                let wider = Self::block_for(len.saturating_mul(2).max(Self::FIRST))?;
                if let Some(narrow) = narrow {
                    // SAFETY: a block of more entries than the array holds, apart from its own; the
                    // entries are the wider block's from here, and the old one goes with none.
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            Self::entries(narrow),
                            Self::entries(&wider),
                            len,
                        );
                    }
                }
                self.0.insert(wider)
            }
        };
        // SAFETY: the block has room for an entry past its last, just seen or just made.
        unsafe { Self::entries(block).add(len).write(entry) };
        Self::lay(block, len.saturating_add(1));
        Ok(())
    }

    /// The handle a program holds the array by, which names its one share of the block; null for an
    /// array of no strings.
    fn handle(&self) -> *mut c_void {
        self.0
            .as_ref()
            .map_or(core::ptr::null_mut(), |block| block.contents().cast())
    }

    /// The array `handle` names, its share of the block the answer's from here.
    ///
    /// # Safety
    /// `handle` is one [`Self::handle`] answered of an array not let go of since.
    unsafe fn of_handle(handle: *mut c_void) -> Self {
        // SAFETY: the caller's: the contents of the block the handle holds the share of.
        Self(NonNull::new(handle.cast::<u8>()).map(|start| unsafe { Block::of_start(start) }))
    }
}

impl Drop for HeldArray {
    fn drop(&mut self) {
        let Some(block) = &self.0 else {
            return;
        };
        // SAFETY: the array's own entries, written by its pushes, let go of once and before the
        // block they lie in.
        unsafe {
            core::ptr::drop_in_place(core::ptr::slice_from_raw_parts_mut(
                Self::entries(block),
                self.len(),
            ));
        }
    }
}

impl core::ops::Deref for HeldArray {
    type Target = StringArrayState;

    fn deref(&self) -> &StringArrayState {
        match &self.0 {
            // SAFETY: the block holds an array, its head first, while this lives.
            Some(block) => unsafe { &*block.contents().cast::<StringArrayState>() },
            None => StringArrayState::NONE,
        }
    }
}

impl StringArrayState {
    /// What an array of no strings, which has no block, is read through.
    const NONE: &'static Self = &Self {
        reads: Reads::Owned {
            entries: core::ptr::null(),
            len: 0,
        },
    };

    /// A deep copy: every entry's bytes copied as they are, an alias's and a lent entry's included.
    ///
    /// The callers are the deep-copy paths (`z_string_array_clone`, the hello clone), and a copy
    /// that kept borrowing would silently extend the caller's lifetime obligation to an array it
    /// never pushed to.
    pub(crate) fn copied(&self) -> Result<HeldArray, NoRoom> {
        // Sized once and filled by a plain loop: a collect of the filtered views reads the first
        // apart from the rest, and carries the copy of an entry twice.
        let mut copy = HeldArray::with_room(self.len())?;
        for k in 0..self.len() {
            let Some(view) = self.view(k) else {
                continue;
            };
            // SAFETY: an entry's view reads its own bytes, or the ones its pusher keeps standing,
            // and a lent view a live string (`Self::lent`).
            let bytes = unsafe { crate::abi::view_bytes(view._start, view._len) };
            copy.push(bytes.unwrap_or(&[]), Kept::Copy)?;
        }
        Ok(copy)
    }

    /// An array over `views`, strings another object owns, which it reads in place and never
    /// pushes to.
    ///
    /// # Safety
    /// The array is not read after `views`, or a string one of them views, is gone.
    #[cfg(any(feature = "scout", feature = "scout-mcu", test))]
    pub(crate) unsafe fn lent(views: &[z_loaned_string_t]) -> Self {
        Self {
            reads: Reads::Lent {
                views: views.as_ptr(),
                len: views.len(),
            },
        }
    }

    /// Whether the strings are another object's (`Self::lent`).
    fn is_lent(&self) -> bool {
        match self.reads {
            Reads::Owned { .. } => false,
            #[cfg(any(feature = "scout", feature = "scout-mcu", test))]
            Reads::Lent { .. } => true,
        }
    }

    pub(crate) fn len(&self) -> usize {
        match self.reads {
            Reads::Owned { len, .. } => len,
            #[cfg(any(feature = "scout", feature = "scout-mcu", test))]
            Reads::Lent { len, .. } => len,
        }
    }

    pub(crate) fn view(&self, k: usize) -> Option<&z_loaned_string_t> {
        match self.reads {
            // SAFETY: `k` is within the entries the owning array laid this head over, each made by
            // its push, which live as long as it does.
            Reads::Owned { entries, len } => {
                (k < len).then(|| unsafe { entry_view(&*entries.add(k)) })
            }
            // SAFETY: `k` is within the views, which outlive the array (`Self::lent`).
            #[cfg(any(feature = "scout", feature = "scout-mcu", test))]
            Reads::Lent { views, len } => (k < len).then(|| unsafe { &*views.add(k) }),
        }
    }
}

/// Owned string array (pico `z_owned_string_array_t`, 32 B measured): our handle
/// in slot 0, zero padding to the pico size.
#[repr(C)]
pub struct z_owned_string_array_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 3],
}

/// Loaned string array — identical layout, slot 0 is the same handle.
#[repr(C)]
pub struct z_loaned_string_array_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 3],
}

/// Moved string array (pico `z_moved_string_array_t`).
#[repr(C)]
pub struct z_moved_string_array_t {
    pub(crate) _this: z_owned_string_array_t,
}

impl z_owned_string_array_t {
    pub(crate) fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
            _pad: [core::ptr::null_mut(); 3],
        }
    }

    /// The owned array `array`, or the null one where it was refused: the one answer a call with
    /// no result has.
    pub(crate) fn or_null(array: Result<HeldArray, NoRoom>) -> Self {
        Self {
            handle: array.map_or(core::ptr::null_mut(), |array| {
                ManuallyDrop::new(array).handle()
            }),
            _pad: [core::ptr::null_mut(); 3],
        }
    }
}

unsafe fn string_array_state<'a>(
    array: *const z_loaned_string_array_t,
) -> Option<&'a StringArrayState> {
    let array = array.as_ref()?;
    (array.handle as *const StringArrayState).as_ref()
}

/// What the array at `array` is read through, the null one as an array of no strings.
///
/// # Safety
/// `array` is a live loaned string array, not null.
unsafe fn string_array_read<'a>(array: *const z_loaned_string_array_t) -> &'a StringArrayState {
    string_array_state(array).unwrap_or(StringArrayState::NONE)
}

/// Number of strings in the array (pico `z_string_array_len`).
///
/// # Safety
/// `array` must be a live loaned string array (or null, which reads 0).
#[no_mangle]
pub unsafe extern "C" fn z_string_array_len(array: *const z_loaned_string_array_t) -> usize {
    string_array_state(array).map_or(0, |s| s.len())
}

/// Whether the array is empty (pico `z_string_array_is_empty`).
///
/// # Safety
/// See [`z_string_array_len`].
#[no_mangle]
pub unsafe extern "C" fn z_string_array_is_empty(array: *const z_loaned_string_array_t) -> bool {
    z_string_array_len(array) == 0
}

/// Borrow element `k` (pico `z_string_array_get`), or NULL when out of range.
///
/// Upstream returns a pointer INTO the array's storage, so the borrow lives as
/// long as the array does; that is reproduced by handing back a pointer to the
/// cached per-item view rather than synthesising one on the stack.
///
/// # Safety
/// `array` must be a live loaned string array; the returned pointer must not
/// outlive it.
#[no_mangle]
pub unsafe extern "C" fn z_string_array_get(
    array: *const z_loaned_string_array_t,
    k: usize,
) -> *const z_loaned_string_t {
    match string_array_state(array).and_then(|s| s.view(k)) {
        Some(view) => view as *const z_loaned_string_t,
        None => core::ptr::null(),
    }
}

/// Null an owned string array (pico `z_internal_string_array_null`).
///
/// # Safety
/// `array` must point to writable storage.
#[no_mangle]
pub unsafe extern "C" fn z_internal_string_array_null(array: *mut z_owned_string_array_t) {
    crate::abi::owned_row!(null z_owned_string_array_t, z_internal_string_array_null);
    crate::abi::obj_null(array.cast(), <z_owned_string_array_t>::facts());
}

/// Whether an owned string array holds a value (pico
/// `z_internal_string_array_check`).
///
/// # Safety
/// `array` must be a live owned string array.
#[no_mangle]
pub unsafe extern "C" fn z_internal_string_array_check(
    array: *const z_owned_string_array_t,
) -> bool {
    crate::abi::owned_row!(check z_owned_string_array_t, z_internal_string_array_check);
    crate::abi::obj_check(array.cast())
}

/// Borrow an owned string array (pico `z_string_array_loan`) — offset-0
/// identity, the same shape every handle type in this crate loans by.
///
/// # Safety
/// `array` must be a live owned string array.
#[no_mangle]
pub unsafe extern "C" fn z_string_array_loan(
    array: *const z_owned_string_array_t,
) -> *const z_loaned_string_array_t {
    array as *const z_loaned_string_array_t
}

/// Mutably borrow an owned string array (pico `z_string_array_loan_mut`).
///
/// # Safety
/// See [`z_string_array_loan`].
#[no_mangle]
pub unsafe extern "C" fn z_string_array_loan_mut(
    array: *mut z_owned_string_array_t,
) -> *mut z_loaned_string_array_t {
    array as *mut z_loaned_string_array_t
}

/// # Safety
/// `handle` must be a live handle of an owned array ([`HeldArray::handle`]), or null.
unsafe fn free_string_array(handle: *mut c_void) {
    // SAFETY: the caller's.
    drop(unsafe { HeldArray::of_handle(handle) });
}

crate::abi::impl_type_facts!(
    z_owned_string_array_t,
    Some(free_string_array as unsafe fn(*mut c_void))
);

/// Release an owned string array (pico `z_string_array_drop`).
///
/// # Safety
/// `array` must be a live moved string array; double-drop is prevented by
/// nulling the slot.
#[no_mangle]
pub unsafe extern "C" fn z_string_array_drop(array: *mut z_moved_string_array_t) {
    crate::abi::owned_row!(drop z_owned_string_array_t, z_string_array_drop);
    crate::abi::obj_drop(array.cast(), <z_owned_string_array_t>::facts());
}

/// Move an owned string array (pico `z_string_array_move`) — offset-0 identity.
///
/// # Safety
/// `array` must be a live owned string array.
#[no_mangle]
pub unsafe extern "C" fn z_string_array_move(
    array: *mut z_owned_string_array_t,
) -> *mut z_moved_string_array_t {
    array as *mut z_moved_string_array_t
}

/// Take an owned string array out of a moved wrapper (pico
/// `z_string_array_take`), leaving the source null.
///
/// # Safety
/// Both pointers must be live and non-overlapping.
#[no_mangle]
pub unsafe extern "C" fn z_string_array_take(
    dst: *mut z_owned_string_array_t,
    src: *mut z_moved_string_array_t,
) {
    crate::abi::owned_row!(take z_owned_string_array_t, z_string_array_take);
    crate::abi::obj_move(dst.cast(), src.cast(), <z_owned_string_array_t>::facts());
}

/// Build an EMPTY owned string array (pico `z_string_array_new`).
///
/// It is the null array, as zenoh-pico's is (`vendor/zenoh-pico/src/api/api.c` @
/// `void z_string_array_new(z_owned_string_array_t *a) { a->_val = _z_string_array_null(); }`):
/// it takes no block, and `z_internal_string_array_check` answers false of it until its first push.
///
/// # Safety
/// `array` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_string_array_new(array: *mut z_owned_string_array_t) {
    if array.is_null() {
        return;
    }
    *array = z_owned_string_array_t::null_value();
}

/// Append a COPY of `value` (pico `z_string_array_push_by_copy`), returning the
/// array's new length.
///
/// # Safety
/// `array` must be a live loaned string array; `value` must be null or a live
/// loaned string.
#[no_mangle]
pub unsafe extern "C" fn z_string_array_push_by_copy(
    array: *mut z_loaned_string_array_t,
    value: *const z_loaned_string_t,
) -> usize {
    string_array_push(array, value, Kept::Copy)
}

/// Append `value` by alias (pico `z_string_array_push_by_alias`), returning the array's new
/// length: the array reads `value`'s bytes where they lie, for as long as it holds the entry, so
/// the program keeps them standing until it drops the array, and a change it makes to them is read
/// through the array.
///
/// zenoh-pico's array reads them so until a push finds it full: widening it moves each string, and
/// its move of an aliased one copies the bytes (`vendor/zenoh-pico/src/collections/slice.c` @
/// `z_result_t _z_slice_move(_z_slice_t *dst, _z_slice_t *src) {`). An entry here stays an alias
/// whatever is pushed after it.
///
/// # Safety
/// As [`z_string_array_push_by_copy`], and `value`'s bytes outlive the array's entry.
#[no_mangle]
pub unsafe extern "C" fn z_string_array_push_by_alias(
    array: *mut z_loaned_string_array_t,
    value: *const z_loaned_string_t,
) -> usize {
    string_array_push(array, value, Kept::Alias)
}

/// The shared body of the two push exports, which differ in what the entry keeps (`kept`).
///
/// The null array holds no string and takes its block with its first.
///
/// Pushes IN PLACE: an entry holds its view in a block of its own, so every pointer
/// `z_string_array_get` has handed out reads its own string after any push. A push that widens the
/// array moves its head, so the array the program holds is written its handle again. A lent array's
/// strings are its lender's and take no push: the answer is their count.
///
/// Sound for the same reason every other handle deref in this crate is: the C
/// side owns the array and pico's contract makes it single-threaded for the
/// duration of a call.
///
/// Kept out of line: its body inlined into each of the two exports is paid for twice.
#[inline(never)]
unsafe fn string_array_push(
    array: *mut z_loaned_string_array_t,
    value: *const z_loaned_string_t,
    kept: Kept,
) -> usize {
    if array.is_null() {
        return 0;
    }
    let state = string_array_read(array);
    // A null string is one of no bytes, as zenoh-pico pushes it; bytes counted at no start are none.
    let bytes = value.as_ref().and_then(|view| {
        let start = NonNull::new(view._start.cast_mut());
        // SAFETY: the bytes of a live string, or none at the library's terminator, which an entry by
        // alias starts at.
        (start.is_some() || view._len == 0).then(|| unsafe {
            core::slice::from_raw_parts(start.unwrap_or(ByteBuf::EMPTY_TEXT).as_ptr(), view._len)
        })
    });
    let (Some(bytes), false) = (bytes, state.is_lent()) else {
        return state.len();
    };
    // SAFETY: an array that lends no strings is a `HeldArray`, whose share its handle keeps.
    let mut held = ManuallyDrop::new(HeldArray::of_handle((*array).handle));
    // Pools with no block for the entry add nothing, and the count is answered as it was.
    let _ = held.push(bytes, kept);
    (*array).handle = held.handle();
    held.len()
}

/// Deep-copy a string array (pico `z_string_array_clone`).
///
/// # Safety
/// `dst` must be valid and writable; `src` must be null or a live loaned array.
#[no_mangle]
pub unsafe extern "C" fn z_string_array_clone(
    dst: *mut z_owned_string_array_t,
    src: *const z_loaned_string_array_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        if dst.is_null() {
            return crate::result::Z_ERR_NULL;
        }
        *dst = z_owned_string_array_t::null_value();
        if src.is_null() {
            return crate::result::Z_ERR_NULL;
        }
        let copy = match string_array_read(src).copied() {
            Ok(copy) => copy,
            Err(no_room) => return crate::bytes::no_room_code(no_room),
        };
        *dst = z_owned_string_array_t::or_null(Ok(copy));
        crate::result::Z_OK
    })
}

/// Adopt a loaned string array into an owned one, emptying the source (pico
/// `z_string_array_take_from_loaned`). An array that lends another object's strings (a scouted
/// Hello's locators) is not the caller's to empty: the owned one is a copy of it, and it is left
/// as it was.
///
/// # Safety
/// `dst` must be valid and writable; `src` must be null or a live loaned array.
#[no_mangle]
pub unsafe extern "C" fn z_string_array_take_from_loaned(
    dst: *mut z_owned_string_array_t,
    src: *mut z_loaned_string_array_t,
) -> ZResult {
    if string_array_state(src).is_some_and(StringArrayState::is_lent) {
        return z_string_array_clone(dst, src);
    }
    crate::abi::take_loaned(dst.cast(), src.cast(), size_of::<z_owned_string_array_t>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytes::block_tests::blocks_refused;
    use crate::prelude::*;

    /// An entry made from bytes holds a copy of its own, and its view reads that copy whole.
    #[test]
    fn an_entry_copied_from_bytes_views_its_own_copy() {
        let bytes = *b"udp/10.0.0.1:7447";
        let entry = entry_of(&bytes, Kept::Copy).expect("room");
        // SAFETY: a block `entry_of` made.
        let view = unsafe { entry_view(&entry) };
        assert_ne!(view._start, bytes.as_ptr());
        assert_eq!(view._len, bytes.len());
        // SAFETY: the view reads the entry's own bytes, live while `entry` is.
        let read = unsafe { core::slice::from_raw_parts(view._start, view._len) };
        assert_eq!(read, &bytes);
        let empty = entry_of(&[], Kept::Copy).expect("no bytes to take");
        // SAFETY: as above.
        assert_eq!(unsafe { entry_view(&empty) }._len, 0);
    }

    /// An entry's bytes lie in its own block, right after its view: one place for both, so a push
    /// takes one block of the pools and not two; each is a C string, one of no bytes too. Turned red
    /// by bytes copied into a block apart from the view's, or by an entry with no terminator.
    #[test]
    fn an_entrys_bytes_lie_right_after_its_view() {
        for bytes in [&b"tcp/10.0.0.1:7447"[..], b"", b"x"] {
            let entry = entry_of(bytes, Kept::Copy).expect("room");
            // SAFETY: a block `entry_of` made.
            let view = unsafe { entry_view(&entry) };
            let after = core::ptr::from_ref(view)
                .cast::<u8>()
                .wrapping_add(core::mem::size_of::<z_loaned_string_t>());
            assert_eq!(view._start, after, "{bytes:?}");
            // SAFETY: the terminator `entry_of` wrote after the bytes, in the entry's block.
            assert_eq!(unsafe { *view._start.add(view._len) }, 0, "{bytes:?}");
        }
    }

    /// The owned string array is stack-allocated by a C program, so its size is
    /// pinned against the 32 B measured off the pinned zenoh-pico headers on a 64-bit host,
    /// four words (pico's vector: capacity, length, values, the aliased flag padded to a word),
    /// and the loaned form must keep the owned form's layout for the offset-0 loan casts.
    #[test]
    fn string_array_abi() {
        assert_eq!(
            core::mem::size_of::<z_owned_string_array_t>(),
            4 * core::mem::size_of::<*mut c_void>()
        );
        assert_eq!(
            core::mem::size_of::<z_loaned_string_array_t>(),
            core::mem::size_of::<z_owned_string_array_t>()
        );
    }

    /// The locator array lends STABLE per-item views. Building them before the
    /// items were final would leave `z_string_array_get` pointing at freed
    /// buffers, and the failure would look like a garbled locator rather than
    /// a use-after-free.
    #[test]
    fn string_array_lends_each_locator_by_pointer() {
        let locators = ["tcp/127.0.0.1:7447", "udp/127.0.0.1:7448"];
        let state = HeldArray::of_copies(2, locators.iter().map(|l| l.as_bytes())).expect("room");
        let handle = (&*state) as *const StringArrayState as *mut c_void;
        let loaned = z_loaned_string_array_t {
            handle,
            _pad: [core::ptr::null_mut(); 3],
        };
        unsafe {
            assert_eq!(z_string_array_len(&loaned), 2);
            assert!(!z_string_array_is_empty(&loaned));
            let first = z_string_array_get(&loaned, 0);
            assert!(!first.is_null());
            let bytes = core::slice::from_raw_parts((*first)._start, (*first)._len);
            assert_eq!(core::str::from_utf8(bytes).unwrap(), "tcp/127.0.0.1:7447");
            // Out of range is NULL, not a panic and not slot 0.
            assert!(z_string_array_get(&loaned, 2).is_null());
        }
    }

    /// R311y570 — an element pointer SURVIVES a reallocating push, on this ABI
    /// too.
    ///
    /// ## What this fixed, and why it is a wz-side test
    ///
    /// Until this round a push REPLACED the whole `StringArrayState` with a
    /// freshly built one and freed the old box, so every pointer
    /// `z_string_array_get` had handed out was dangling from the next push
    /// onward — a use-after-free reachable from ordinary C. Boxed entries make
    /// the push in-place and the pointers stable.
    ///
    /// It is asserted HERE rather than in a twice-and-diff leg because it is a
    /// wz SUPERSET: upstream's `_z_string_svec_t` stores entries inline, so the
    /// same program reads freed memory against the real library. A claim one
    /// side cannot make has no reference answer to agree with — the sibling
    /// zenoh-c ABI keeps its copy of this same claim in the same place, for the
    /// same reason.
    ///
    /// Meaningful only if the push actually REALLOCATES, which is why it grows
    /// well past any plausible initial capacity rather than pushing once.
    #[test]
    fn an_element_pointer_survives_a_reallocating_push() {
        // SAFETY: every pointer below is a live stack slot this test owns, and
        // the array is dropped exactly once at the end.
        unsafe {
            let mut arr = z_owned_string_array_t::null_value();
            z_string_array_new(&mut arr);
            let first = z_loaned_string_t {
                _start: b"first".as_ptr(),
                _len: 5,
            };
            let loaned = &mut arr as *mut z_owned_string_array_t as *mut z_loaned_string_array_t;
            assert_eq!(z_string_array_push_by_copy(loaned, &first), 1);

            // The pointer taken BEFORE the growth — the one the pre-y570 shape
            // freed out from under the caller.
            let e0 = z_string_array_get(loaned as *const z_loaned_string_array_t, 0);
            assert!(!e0.is_null());
            let before = core::slice::from_raw_parts((*e0)._start, (*e0)._len).to_vec();
            assert_eq!(before, b"first");

            let filler = z_loaned_string_t {
                _start: b"filler".as_ptr(),
                _len: 6,
            };
            for _ in 0..64 {
                z_string_array_push_by_copy(loaned, &filler);
            }
            assert_eq!(
                z_string_array_len(loaned as *const z_loaned_string_array_t),
                65
            );

            // Read through the PRE-GROWTH pointer, not a fresh `get`. A fresh
            // one would pass on either layout and would be testing nothing.
            let after = core::slice::from_raw_parts((*e0)._start, (*e0)._len).to_vec();
            assert_eq!(
                after, before,
                "the pointer handed out before the growth no longer reads its own \
                 string, so a reallocating push moved or freed the entry"
            );

            let mut moved = z_moved_string_array_t { _this: arr };
            z_string_array_drop(&mut moved);
        }
    }
    /// An array reads a string pushed by alias where the program holds it, so the program's change of
    /// it is read through the array, whatever is pushed after; a string pushed by copy is read as it
    /// was pushed; a clone holds a copy of either; and a drop of the array leaves the program's
    /// bytes to it. Turned red by an alias's entry that keeps a copy of the bytes (`Kept::Alias`
    /// read as `Kept::Copy` in `entry_of`), or by a clone that keeps reading the program's.
    #[test]
    fn a_string_pushed_by_alias_is_read_where_the_program_holds_it() {
        let mut held = *b"hello";
        let at = held.as_mut_ptr();
        let value = z_loaned_string_t {
            _start: at,
            _len: held.len(),
        };
        // SAFETY: every pointer is a live value of its type this test owns, the bytes aliased
        // outlive the arrays and are changed through the pointer the arrays read them by, and each
        // array is dropped once.
        unsafe {
            let mut arr = z_owned_string_array_t::null_value();
            z_string_array_new(&mut arr);
            let loaned = z_string_array_loan_mut(&mut arr);
            assert_eq!(z_string_array_push_by_alias(loaned, &value), 1);
            for pushed in 2..=9 {
                assert_eq!(z_string_array_push_by_copy(loaned, &value), pushed);
            }
            let first = &*z_string_array_get(loaned, 0);
            assert_eq!(first._start, at.cast_const(), "a widened row keeps it");
            let mut clone = z_owned_string_array_t::null_value();
            assert_eq!(
                z_string_array_clone(&mut clone, loaned),
                crate::result::Z_OK
            );
            at.write(b'j');
            let read = entries(string_array_state(loaned).expect("an array"));
            assert_eq!(read[0], b"jello");
            assert_eq!(
                read[1..],
                [const { *b"hello" }; 8].map(|text| text.to_vec())
            );
            let cloned =
                entries(string_array_state(z_string_array_loan(&clone)).expect("an array"));
            assert_eq!(cloned[0], b"hello", "a clone is of the bytes as they were");
            z_string_array_drop(z_string_array_move(&mut arr));
            z_string_array_drop(z_string_array_move(&mut clone));
            assert_eq!(at.read(), b'j');
        }
    }

    /// The views of a lent array, in the order lent, read the lender's strings in place.
    fn lent_views(strings: &[&str]) -> Vec<z_loaned_string_t> {
        strings
            .iter()
            .map(|text| z_loaned_string_t {
                _start: text.as_ptr(),
                _len: text.len(),
            })
            .collect()
    }

    /// A lent array reads the lender's bytes where they lie, and refuses a push: its strings are
    /// the lender's. Turned red by a lent array that copies its strings or takes a push.
    #[test]
    fn a_lent_array_reads_the_lenders_strings_and_takes_no_push() {
        let strings = ["tcp/10.0.0.1:7447", "udp/10.0.0.1:7447"];
        let views = lent_views(&strings);
        // SAFETY: `views` and `strings` outlive the array.
        let mut state = unsafe { StringArrayState::lent(&views) };
        let mut loaned = z_loaned_string_array_t {
            handle: (&mut state as *mut StringArrayState).cast::<c_void>(),
            _pad: [core::ptr::null_mut(); 3],
        };
        let pushed = z_loaned_string_t {
            _start: "x".as_ptr(),
            _len: 1,
        };
        // SAFETY: a live array over live strings, and a live view.
        unsafe {
            assert_eq!(z_string_array_len(&loaned), 2);
            for (k, text) in strings.iter().enumerate() {
                let view = &*z_string_array_get(&loaned, k);
                assert_eq!(view._start, text.as_ptr(), "entry {k} is read in place");
                assert_eq!(view._len, text.len());
            }
            assert!(z_string_array_get(&loaned, 2).is_null());
            assert_eq!(z_string_array_push_by_copy(&mut loaned, &pushed), 2);
            assert_eq!(z_string_array_len(&loaned), 2);
        }
        assert_eq!(entries(&state), strings.map(|s| s.as_bytes().to_vec()));
    }

    /// A copy of a lent array holds every lent string, in order, in storage of its own, and owns
    /// them. Turned red by a copy that drops or reorders an entry, or keeps reading the lender's.
    #[test]
    fn a_copy_of_a_lent_array_owns_each_string_in_order() {
        let strings = ["tcp/10.0.0.1:7447", "", "udp/10.0.0.2:7447"];
        let views = lent_views(&strings);
        // SAFETY: `views` and `strings` outlive the array.
        let state = unsafe { StringArrayState::lent(&views) };
        let copy = state.copied().expect("room");
        assert!(!copy.is_lent());
        assert_eq!(copy.len(), strings.len());
        assert_eq!(entries(&copy), strings.map(|s| s.as_bytes().to_vec()));
        for (k, text) in strings
            .iter()
            .enumerate()
            .filter(|(_, text)| !text.is_empty())
        {
            let view = copy.view(k).expect("an entry per string");
            assert_ne!(view._start, text.as_ptr(), "entry {k} is a copy");
        }
    }

    /// Every entry's bytes, read through its view.
    fn entries(state: &StringArrayState) -> Vec<Vec<u8>> {
        (0..state.len())
            .filter_map(|k| state.view(k))
            // SAFETY: an entry's view reads its own bytes or a live lent string.
            .map(|view| unsafe { crate::abi::view_bytes(view._start, view._len) })
            .map(|bytes| bytes.unwrap_or(&[]).to_vec())
            .collect()
    }

    /// A pushed string keeps its bytes as the program gave them, as pico's copy does, whether
    /// or not they are UTF-8, and a clone copies them as they are into storage of its own.
    /// Turned red by a push or a clone that replaces an invalid sequence.
    #[test]
    fn a_pushed_string_keeps_its_bytes_through_a_clone() {
        let raw: &[u8] = &[b'a', 0xFF, 0xFE, b'z'];
        // SAFETY: every pointer is a live value of its type this test owns, and each array is
        // dropped once.
        unsafe {
            let mut arr = z_owned_string_array_t::null_value();
            z_string_array_new(&mut arr);
            let value = z_loaned_string_t {
                _start: raw.as_ptr(),
                _len: raw.len(),
            };
            assert_eq!(
                z_string_array_push_by_copy(z_string_array_loan_mut(&mut arr), &value),
                1
            );
            let mut copy = z_owned_string_array_t::null_value();
            assert_eq!(
                z_string_array_clone(&mut copy, z_string_array_loan(&arr)),
                crate::result::Z_OK
            );
            for array in [&arr, &copy] {
                let state = string_array_state(z_string_array_loan(array)).expect("an array");
                assert_eq!(entries(state), [raw.to_vec()]);
            }
            let source = &*z_string_array_get(z_string_array_loan(&arr), 0);
            let cloned = &*z_string_array_get(z_string_array_loan(&copy), 0);
            assert_ne!(source._start, raw.as_ptr(), "the push copied");
            assert_ne!(cloned._start, source._start, "the clone copied");
            let mut none = z_owned_string_array_t::null_value();
            assert_eq!(
                z_string_array_clone(&mut none, core::ptr::null()),
                crate::result::Z_ERR_NULL
            );
            assert!(!z_internal_string_array_check(&none));
            z_string_array_drop(z_string_array_move(&mut arr));
            z_string_array_drop(z_string_array_move(&mut copy));
        }
    }

    /// Taking an owned array moves it: the destination holds the source's own state, and the
    /// source is emptied. Turned red by an owned array taken as if it were lent, which copies it
    /// and leaves the source holding its strings.
    #[test]
    fn taking_an_owned_array_moves_it_and_empties_the_source() {
        let first = z_loaned_string_t {
            _start: b"first".as_ptr(),
            _len: 5,
        };
        // SAFETY: every pointer is a live value of its type this test owns, and the taken array is
        // dropped once.
        unsafe {
            let mut source = z_owned_string_array_t::null_value();
            z_string_array_new(&mut source);
            assert_eq!(
                z_string_array_push_by_copy(z_string_array_loan_mut(&mut source), &first),
                1
            );
            let state = source.handle;
            let mut taken = z_owned_string_array_t::null_value();
            assert_eq!(
                z_string_array_take_from_loaned(&mut taken, z_string_array_loan_mut(&mut source)),
                crate::result::Z_OK
            );
            assert_eq!(taken.handle, state, "the state itself is moved, not copied");
            assert!(
                !z_internal_string_array_check(&source),
                "the source is emptied"
            );
            let taken_state = string_array_state(z_string_array_loan(&taken)).expect("an array");
            assert_eq!(entries(taken_state), [b"first".to_vec()]);
            z_string_array_drop(z_string_array_move(&mut taken));
        }
    }

    /// Taking a lent array copies it and leaves it lent: the owned one holds strings of its own,
    /// which outlive the lender's, and the lender's array is not emptied into a handle that would
    /// free what it does not own.
    #[test]
    fn taking_a_lent_array_copies_it_and_leaves_it() {
        let strings = ["tcp/10.0.0.1:7447"];
        let views = lent_views(&strings);
        // SAFETY: `views` and `strings` outlive the array.
        let mut state = unsafe { StringArrayState::lent(&views) };
        let lent = (&mut state as *mut StringArrayState).cast::<c_void>();
        let mut loaned = z_loaned_string_array_t {
            handle: lent,
            _pad: [core::ptr::null_mut(); 3],
        };
        let mut owned = z_owned_string_array_t::null_value();
        // SAFETY: a writable destination and a live lent array.
        unsafe {
            assert_eq!(
                z_string_array_take_from_loaned(&mut owned, &mut loaned),
                crate::result::Z_OK
            );
            assert_eq!(loaned.handle, lent, "the lent array is left as it was");
            assert_ne!(owned.handle, lent);
            let copy = &*z_string_array_get(z_string_array_loan(&owned), 0);
            assert_ne!(
                copy._start,
                strings[0].as_ptr(),
                "the owned array holds a copy"
            );
            assert_eq!(entries(&state), strings.map(|s| s.as_bytes().to_vec()));
            z_string_array_drop(z_string_array_move(&mut owned));
        }
    }

    /// A push moves an array to a wider block when the block it lies in has no room for one more entry,
    /// and at no other time, and an array let go of gives back every block it took: its own, the
    /// narrower ones it left and each entry's. Turned red by a block with room left, or one filled past
    /// its end, and by an array whose drop leaves its entries held.
    #[test]
    fn an_array_fills_each_block_it_takes_and_gives_every_one_back() {
        crate::bytes::block_tests::blocks_of_an_arena(1 << 16, |_| {
            let mut array = HeldArray(None);
            let mut moves = 0;
            for held in 0..40 {
                let room = array.0.as_ref().map_or(0, Block::room);
                let fits = room >= HeldArray::ENTRIES_AT + (held + 1) * size_of::<Block>();
                let at = array.handle();
                assert!(array.push(b"entry", Kept::Copy).is_ok(), "{held}");
                assert_eq!(array.handle() == at, fits, "entry {held}, room {room}");
                moves += usize::from(!fits);
            }
            assert_eq!(array.len(), 40);
            assert!((2..40).contains(&moves), "CONTROL: {moves}");
        });
    }

    /// Pools with no block free leave a new array null; a push then adds nothing and answers the
    /// count the array had, its strings as they were; a copy is refused with its code and left
    /// null. Turned red by a refused push that counts an entry it did not add or loses one the
    /// array held, or by a refused array or copy answered as an array of no strings.
    #[test]
    fn pools_with_no_block_are_answered_by_the_string_array_doors() {
        let value = z_loaned_string_t {
            _start: b"first".as_ptr(),
            _len: 5,
        };
        // SAFETY: every pointer is a live value of its type this test owns, and the array is
        // dropped once.
        unsafe {
            let mut arr = z_owned_string_array_t::null_value();
            blocks_refused(|| z_string_array_new(&mut arr));
            assert!(!z_internal_string_array_check(&arr));
            z_string_array_new(&mut arr);
            assert_eq!(
                z_string_array_push_by_copy(z_string_array_loan_mut(&mut arr), &value),
                1
            );
            let refused = blocks_refused(|| {
                z_string_array_push_by_copy(z_string_array_loan_mut(&mut arr), &value)
            });
            assert_eq!(refused, 1);
            let mut copy = z_owned_string_array_t::null_value();
            let copied =
                blocks_refused(|| z_string_array_clone(&mut copy, z_string_array_loan(&arr)));
            assert_eq!(copied, crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY);
            assert!(!z_internal_string_array_check(&copy));
            let state = string_array_state(z_string_array_loan(&arr)).expect("an array");
            assert_eq!(entries(state), [b"first".to_vec()]);
            z_string_array_drop(z_string_array_move(&mut arr));
        }
    }

    /// An array of no strings is the null one, which the check answers false of, and takes no block:
    /// it is made, copied and read with every block refused. Its first push takes its block, and a
    /// refused one leaves it null. Turned red by a new array that is a handle over no strings, and
    /// by a push or a copy that refuses the null one.
    #[test]
    fn an_array_of_no_strings_is_the_null_one() {
        let value = z_loaned_string_t {
            _start: b"first".as_ptr(),
            _len: 5,
        };
        // SAFETY: every pointer is a live value of its type this test owns, and the array is
        // dropped once.
        unsafe {
            let mut arr = z_owned_string_array_t::null_value();
            let mut copy = z_owned_string_array_t::null_value();
            blocks_refused(|| {
                z_string_array_new(&mut arr);
                assert_eq!(z_string_array_len(z_string_array_loan(&arr)), 0);
                assert!(!z_internal_string_array_check(&arr));
                let copied = z_string_array_clone(&mut copy, z_string_array_loan(&arr));
                assert_eq!(copied, crate::result::Z_OK);
                assert!(!z_internal_string_array_check(&copy));
                let pushed = z_string_array_push_by_copy(z_string_array_loan_mut(&mut arr), &value);
                assert_eq!(pushed, 0);
                assert!(
                    !z_internal_string_array_check(&arr),
                    "a refused push leaves it null"
                );
            });
            let loaned = z_string_array_loan_mut(&mut arr);
            assert_eq!(z_string_array_push_by_copy(loaned, core::ptr::null()), 0);
            assert_eq!(z_string_array_push_by_copy(loaned, &value), 1);
            assert!(z_internal_string_array_check(&arr));
            let state = string_array_state(z_string_array_loan(&arr)).expect("an array");
            assert_eq!(entries(state), [b"first".to_vec()]);
            assert_eq!(
                z_string_array_push_by_copy(core::ptr::null_mut(), &value),
                0
            );
            z_string_array_drop(z_string_array_move(&mut arr));
        }
    }

    /// A null string and one the library made of no bytes are pushed as strings of no bytes, as
    /// zenoh-pico pushes them, each a C string, whichever door pushes; bytes counted at no start are
    /// pushed by neither. Turned red by a null view refused, or by an entry with no terminator.
    #[test]
    fn a_string_of_no_bytes_is_pushed_as_an_empty_c_string() {
        // SAFETY: each value is this frame's own, let go of once.
        unsafe {
            let null = crate::abi::z_owned_string_t::null_value();
            let mut made = crate::abi::z_owned_string_t::null_value();
            crate::bytes::z_string_empty(&mut made);
            let counted = z_loaned_string_t {
                _start: core::ptr::null(),
                _len: 3,
            };
            for push in [z_string_array_push_by_copy, z_string_array_push_by_alias] {
                let mut arr = z_owned_string_array_t::null_value();
                z_string_array_new(&mut arr);
                let loaned = z_string_array_loan_mut(&mut arr);
                assert_eq!(push(loaned, crate::bytes::z_string_loan(&null)), 1);
                assert_eq!(push(loaned, crate::bytes::z_string_loan(&made)), 2);
                assert_eq!(push(loaned, &counted), 2, "no bytes to read");
                for at in 0..2 {
                    let entry = z_string_array_get(loaned.cast_const(), at);
                    assert_eq!(crate::bytes::z_string_len(entry), 0);
                    assert_eq!(*crate::bytes::z_string_data(entry), 0);
                }
                z_string_array_drop(z_string_array_move(&mut arr));
            }
            crate::bytes::z_string_drop(crate::bytes::z_string_move(&mut made));
        }
    }

    /// Every part of an owned array lies in the payload pools: with every allocation of the heap
    /// refused, an array is made, takes pushes past the room it starts with, is copied and is let
    /// go, each string whole, and an entry's view stays where it was as the array widens. Turned
    /// red by an array or an entry taken from the heap, and by an array that loses or moves an
    /// entry where it widens, or whose holder keeps the handle it had before.
    #[test]
    fn an_owned_array_takes_nothing_from_the_heap() {
        const PUSHED: usize = 4 * HeldArray::FIRST + 1;
        let texts: Vec<Vec<u8>> = (0..PUSHED).map(|k| vec![b'a'; k]).collect();
        // SAFETY: every pointer is a live value of its type this test owns, and each array is
        // dropped once.
        unsafe {
            let mut array = z_owned_string_array_t::null_value();
            let mut copy = z_owned_string_array_t::null_value();
            // The first block of a process reserves its pools, which is no part of the array.
            z_string_array_new(&mut array);
            z_string_array_drop(z_string_array_move(&mut array));
            let (first, copied) = crate::test_heap::refused(|| {
                z_string_array_new(&mut array);
                let loaned = z_string_array_loan_mut(&mut array);
                let mut first: *const z_loaned_string_t = core::ptr::null();
                for text in &texts {
                    let value = z_loaned_string_t {
                        _start: text.as_ptr(),
                        _len: text.len(),
                    };
                    z_string_array_push_by_copy(loaned, &value);
                    if first.is_null() {
                        first = z_string_array_get(loaned, 0);
                    }
                }
                (first, z_string_array_clone(&mut copy, loaned))
            });
            assert_eq!(copied, crate::result::Z_OK);
            assert_eq!(z_string_array_get(z_string_array_loan(&array), 0), first);
            for array in [&array, &copy] {
                let state = string_array_state(z_string_array_loan(array)).expect("an array");
                assert_eq!(entries(state), texts);
            }
            z_string_array_drop(z_string_array_move(&mut array));
            z_string_array_drop(z_string_array_move(&mut copy));
        }
    }
}
