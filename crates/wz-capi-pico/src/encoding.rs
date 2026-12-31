// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The ENCODING plane — pico's `z_owned_encoding_t`, the `id;schema` string
//! form, and the wire projection wz already carries as
//! [`wz_session_core::sample::EncodingHint`].
//!
//! ## Why the id table is transcribed, and why that is safe here
//!
//! `Z_FEATURE_ENCODING_VALUES` is **1** in the CMake-generated `config.h` these
//! programs compile against, so pico's `z_encoding_from_str` is not a
//! store-the-whole-string operation: it splits on the FIRST `;`, looks the
//! prefix up in a 53-entry table, and stores `(id, schema)`; `z_encoding_to_string`
//! renders that back as `prefix[;schema]`. An implementation that stored the
//! whole string as a schema would round-trip through ITSELF perfectly and put a
//! different id on the wire — invisible to any wz-authored test, and visible to
//! every peer.
//!
//! So the table below is transcribed from `src/api/encoding.c:89`, and it is
//! transcribed **under an oracle**: `tests/pico_pure_function_oracle.rs` walks
//! every id and every table string through BOTH this library and the real
//! `libzenohpico.so`, comparing `z_encoding_to_string` and the
//! `from_str -> to_string` round trip. A transcription checked against upstream's
//! compiled code is a measurement; one checked against itself is not.
//!
//! ## The id lives PACKED, because that is what wz already had
//!
//! [`EncodingHint::packed_id`](wz_session_core::sample::EncodingHint::packed_id) is the WIRE
//! word — `(id << 1) | has_schema` — and this module keeps encodings in exactly that shape rather than unpacking to a
//! `(u16, Option<String>)` pair. Two reasons, and the second is the load-bearing
//! one: the sample accessors hand a decoded `EncodingHint` straight through, so
//! an unpacked intermediate would be a second representation to keep in step;
//! and a schema-present flag that disagreed with the schema actually stored is
//! unrepresentable when the flag is derived at pack time.
//!
//! A received message's encoding is not copied into a hint: its state keeps the packed word and
//! reads the schema where the message holds it (`EncodingState::lent`), and a copy is made only
//! where a program keeps the sample, the reply or the query.

use core::ffi::{c_char, c_void};
use core::sync::atomic::AtomicUsize;

use wz_session_core::sample::{BoundedEncoding, EncodingAt, EncodingRef};

use crate::abi::{impl_owned_family, z_owned_string_t};
use crate::bytes::NoRoom;
use crate::ffi::guarded;
use crate::object_slot::{Kind, Slot};
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK};

/// pico's `ENCODING_VALUES_ID_TO_STR` (`src/api/encoding.c:89`), 53 entries,
/// index = encoding id.
///
/// R311y545 — the table itself moved out of this crate, and it lives in
/// [`wz_codecs::encoding_ids`] since R311y617, which is where
/// an ABI-neutral wire fact belongs: `wz-capi-c`'s `z_encoding_*` constants
/// need the SAME ids, and two transcriptions of one wire table drift in a way
/// neither crate's own tests can see. This stays as a re-export so the
/// cross-impl oracle keeps naming the constant it always named — and so it
/// keeps gating the SSOT rather than a copy of it.
///
/// `pub` deliberately, and NOT part of the C ABI: it is a Rust constant so the
/// cross-impl test can feed entry `i` to the REAL pico and assert pico assigns
/// it id `i`. That is the only non-circular way to check the order — a
/// `from_str -> to_string` round trip reads the same table in both directions,
/// so it is invariant under ANY permutation, which a damage probe demonstrated
/// by swapping two entries and staying green. See
/// `wz-integration-tests/tests/pico_pure_function_oracle.rs::encoding_ids_agree_with_the_real_pico_library`
/// — R311y618 corrected the crate this path names: it said `tests/` of THIS
/// crate, where the oracle has never lived, and a reader following it found
/// nothing. The oracle needs the real `libzenohpico.so`, so it can only live
/// where the interop harness does.
pub use wz_codecs::encoding_ids::ENCODING_ID_TO_STR;

/// pico's `_Z_ENCODING_ID_DEFAULT` — `zenoh/bytes`, id 0. Re-exported from the
/// same SSOT as the table it indexes.
use wz_codecs::encoding_ids::ENCODING_ID_DEFAULT;

/// The bytes that complete the word `EncodingState::packed_id` begins.
const STATE_FILL: usize = core::mem::size_of::<usize>() - core::mem::size_of::<u32>();

// A state is as many bytes as its fields, so none of them is padding; a loaned encoding is words;
// and no state lies at an address a mark's bit is set in.
const _: () = {
    use core::mem::{align_of, size_of};
    assert!(
        size_of::<EncodingState>()
            == size_of::<u32>()
                + STATE_FILL
                + size_of::<*const u8>()
                + size_of::<usize>()
                + size_of::<AtomicUsize>()
    );
    // A state fills the words after the handle ([`z_loaned_encoding_t::holding`]).
    assert!(size_of::<EncodingState>() == 4 * size_of::<usize>());
    assert!(align_of::<z_loaned_encoding_t>() == align_of::<usize>());
    assert!(align_of::<EncodingState>() > MARK);
    // The schema's words are a lent payload's, read as one where they lie (`EncodingState::schema`).
    use core::mem::offset_of;
    let wide = size_of::<usize>() == 8;
    assert!(offset_of!(EncodingState, schema_start) == if wide { 8 } else { 4 });
    assert!(offset_of!(EncodingState, schema_len) == if wide { 16 } else { 8 });
    assert!(offset_of!(EncodingState, split) == if wide { 24 } else { 12 });
};

/// Behind a loaned encoding: the packed wire word and where the schema lies. The handle of an owned
/// encoding points at the state of its [`HeldEncoding`], or is a word that says the encoding is held in
/// the encoding's own words ([`mark_of`]) and has no state; a sample's, a reply's or a query's points at
/// the state its marshal holds.
///
/// The schema's bytes are another's whoever holds them, so the state holds none of them: their
/// lender's, or the block a value kept past its callback copied them into and holds beside it.
///
/// The fields fill whole words, with no padding between them: a state is written into the four
/// words of a marshal's loaned view the C side never reads, and a view is read as five pointers,
/// which a byte of padding would make a read of an uninitialised one.
#[repr(C)]
pub(crate) struct EncodingState {
    packed_id: u32,
    /// The rest of the word `packed_id` begins, zero; none on a target of 32-bit words.
    _fill: [u8; STATE_FILL],
    /// Where the schema starts, null for an encoding that carries none. The bytes are another's:
    /// a received message's, read for as long as the marshal that holds this state does
    /// ([`Self::lent`]), or the room of the held encoding this state is part of, which never moves
    /// while it lives; or the block of the value kept past its callback that holds this state.
    schema_start: *const u8,
    schema_len: usize,
    /// Where the schema splits, for the encoding a text is read back from (`split_of`), and the
    /// word that makes a state four whole words. Written once more, at the first ask, in a state
    /// whose maker looked at no byte of the schema: two threads that read one encoding may both look
    /// for it, and write the same.
    split: AtomicUsize,
}

/// Where the schema of an encoding first has a `;`, as the encoding keeps it for the door that reads a
/// text the id table does not name as its MIME and its schema (`encoding-parts`); nothing in a build
/// without that door.
#[cfg(feature = "encoding-parts")]
pub(crate) use wz_session_core::encoding_hint::SchemaSplit as Split;

#[cfg(not(feature = "encoding-parts"))]
#[derive(Clone, Copy)]
pub(crate) struct Split;

#[cfg(not(feature = "encoding-parts"))]
impl Split {
    const UNKNOWN: Self = Self;

    const fn of_word(_word: usize) -> Self {
        Self
    }

    const fn word(self) -> usize {
        0
    }
}

// SAFETY: a lent schema is its holder's, valid and unchanged for as long as the state lives
// (`EncodingState::lent`), and nothing writes through the pointer, so it is shared between threads
// as the holder's own borrow would be.
unsafe impl Send for EncodingState {}
unsafe impl Sync for EncodingState {}

impl EncodingState {
    /// The encoding a received message carried, its schema read where the message holds it, as
    /// zenoh-pico hands its callback the encoding its receive decoded: nothing is copied for it.
    ///
    /// # Safety
    /// The state is dropped before the borrow of `schema` ends.
    pub(crate) const unsafe fn lent(packed_id: u32, schema: Option<&[u8]>) -> Self {
        // SAFETY: the caller's.
        unsafe { Self::lent_split(packed_id, schema, Split::UNKNOWN) }
    }

    /// [`Self::lent`] of a schema that splits at `split`.
    ///
    /// # Safety
    /// As [`Self::lent`]'s.
    const unsafe fn lent_split(packed_id: u32, schema: Option<&[u8]>, split: Split) -> Self {
        let (schema_start, schema_len) = match schema {
            Some(schema) => (schema.as_ptr(), schema.len()),
            None => (core::ptr::null(), 0),
        };
        Self {
            packed_id,
            _fill: [0; STATE_FILL],
            schema_start,
            schema_len,
            split: AtomicUsize::new(split.word()),
        }
    }

    /// The encoding as its readers see it.
    pub(crate) fn view(&self) -> EncodingRef<'_> {
        EncodingRef {
            packed_id: self.packed_id,
            // SAFETY: a non-null start reads `schema_len` bytes that outlive the state: its
            // lender's (`Self::lent`).
            schema: (!self.schema_start.is_null()).then(|| unsafe {
                core::slice::from_raw_parts(self.schema_start, self.schema_len)
            }),
        }
    }
}

/// An encoding a program holds (`z_owned_encoding_t`) whose schema is past its own words, in a slot
/// of the pool of encodings (`HELD_ENCODINGS`): its state first, which the handle points at, and the
/// room of its schema,
/// [`MAX_ENCODING_SCHEMA_BYTES`](wz_session_core::caps::MAX_ENCODING_SCHEMA_BYTES) bytes, which
/// the state reads. The slot never moves while the encoding lives, so the state's read of its own
/// room stays valid, as zenoh-pico's encoding holds its schema in a string of its own.
#[repr(C)]
pub(crate) struct HeldEncoding {
    state: EncodingState,
    kept: BoundedEncoding,
}

impl HeldEncoding {
    /// `encoding` kept in a slot of the pool of encodings; `None` when its schema is longer than
    /// the room a slot has or the pool has no slot free, which every door that makes one answers
    /// with `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, as zenoh-pico answers a schema its heap cannot copy.
    ///
    /// # Safety
    /// The schema's bytes are readable.
    unsafe fn place(encoding: EncodingAt, split: Split) -> Option<*mut HeldEncoding> {
        let slot = Slot::<HeldEncoding>::take(Kind::Encoding)?;
        // SAFETY: `write_at` writes both fields of the slot it is handed when it keeps the
        // encoding, and nothing when it refuses it, which gives the slot back. The schema is the
        // caller's, apart from a slot just taken.
        unsafe { slot.try_fill_in_place(|at| Self::write_at(at, encoding, split)) }.ok()
    }

    /// Keep `encoding`, whose schema splits at `split`, in the room at `at`, written there rather than
    /// made on the stack and moved in, and write the state that reads it there. Refused with nothing
    /// written when the schema is longer than the room, so a held encoding keeps the one it had.
    /// The wire word's flag says whether there is a schema, which is no empty one.
    ///
    /// One body out of line for the encoding placed and the schema set, so that neither holds a
    /// copy of the write of the room.
    ///
    /// # Safety
    /// `at` is the place of a `HeldEncoding`, holding one or none, that does not move while it is
    /// held and that nothing else reads while this runs. The schema's bytes are readable, apart from
    /// that place or within the schema held in it.
    #[inline(never)]
    unsafe fn write_at(
        at: *mut HeldEncoding,
        encoding: EncodingAt,
        split: Split,
    ) -> Result<(), NoRoom> {
        // The room is named and not borrowed: a borrow of it to change it ends the state's read of the
        // schema it holds, which a refused set leaves as it was, and the read of a schema that lies in
        // it.
        // SAFETY: the caller's; a kept encoding has no drop, so its room is written over whatever
        // it held, and is left holding a whole one.
        BoundedEncoding::write_at(core::ptr::addr_of_mut!((*at).kept), encoding)
            .map_err(|_| NoRoom)?;
        Self::read_own_room(at, split);
        Ok(())
    }

    /// Point the state at `at` at the room beside it, as it now holds, its schema split at `split`.
    ///
    /// # Safety
    /// `at` is a `HeldEncoding` whose room is written, at a place that does not move while it is
    /// held.
    unsafe fn read_own_room(at: *mut HeldEncoding, split: Split) {
        let view = (*at).kept.view();
        // SAFETY: the caller's: the room lies in the same slot as the state and outlives it.
        core::ptr::addr_of_mut!((*at).state).write(EncodingState::lent_split(
            view.packed_id,
            view.schema,
            split,
        ));
    }
}

/// `packed_id` with bit 0, the wire word's schema flag, set when the encoding carries a schema and
/// clear when it carries none, whatever the bit held before: a schema that replaces another keeps
/// the flag, and one taken away clears it.
fn with_schema_flag(packed_id: u32, has_schema: bool) -> u32 {
    if has_schema {
        packed_id | 1
    } else {
        packed_id & !1
    }
}

/// The bit of a handle word that says the encoding is held here, in the encoding's own words, and not
/// at the address of a state: no state lies at an odd address. The rest of such a word is the id, where
/// the schema splits (`split_of`) and the length of the schema, which lies in the four words after it
/// ([`HERE_BYTES`]), so the encoding goes where a program puts its struct and nothing it holds is an
/// address, as zenoh-pico's constants are values in its read-only data. A well-known constant is such
/// a word of no schema.
const MARK: usize = 1;

/// The bits of a held-here word that are the encoding's wire word with its schema flag clear.
const ID_BITS: usize = (u16::MAX as usize) << 1;

/// Where the split of the schema starts in a held-here word, past the id.
const SPLIT_AT: u32 = usize::BITS - ID_BITS.leading_zeros();

/// The most a split's word is in a held-here word: one past the longest schema held here.
const SPLIT_MOST: usize = HERE_BYTES + 1;

/// The bits of a split, read from where it starts in a held-here word.
const SPLIT_BITS: usize = usize::MAX >> SPLIT_MOST.leading_zeros();

/// Where the length of the schema starts in a held-here word: past the bits of a split. The length is the
/// word's last, so its reader masks nothing off.
const LEN_AT: u32 = SPLIT_AT + SPLIT_BITS.count_ones();

/// The most bytes of a schema an encoding holds in its own words: the four after its handle.
const HERE_BYTES: usize =
    core::mem::size_of::<z_loaned_encoding_t>() - core::mem::size_of::<*mut c_void>();

// Each bit of a held-here word is one part's, and the most of each part is read back whole beside the
// most of the others, on a target of either width.
const _: () = {
    assert!((ID_BITS | MARK) ^ (SPLIT_BITS << SPLIT_AT) ^ (usize::MAX << LEN_AT) == usize::MAX);
    assert!(SPLIT_MOST > HERE_BYTES);
    let word = mark_of(ID_BITS as u32 | 1, HERE_BYTES, SPLIT_MOST);
    assert!(word & MARK == MARK);
    assert!(word & ID_BITS == ID_BITS);
    assert!((word >> SPLIT_AT) & SPLIT_BITS == SPLIT_MOST);
    assert!(word >> LEN_AT == HERE_BYTES);
    assert!(mark_of(0, 0, 0) == MARK);
};

/// The handle word of an encoding held here: its wire word `packed_id`, whose id is a `u16`, and the
/// `len` bytes of its schema, at most [`HERE_BYTES`], whose split is the word `split`
/// (`Split::word`).
// The parts lie apart, so their sum is their word.
const fn mark_of(packed_id: u32, len: usize, split: usize) -> usize {
    (packed_id as usize | MARK)
        .wrapping_add(split << SPLIT_AT)
        .wrapping_add(len << LEN_AT)
}

/// Whether the handle word `handle` is of an encoding held here, which no slot holds and nothing lets
/// go.
fn is_mark(handle: *mut c_void) -> bool {
    handle.addr() & MARK != 0
}

/// The handle word `encoding`, whose schema splits at `split`, is held here by; `None` for a schema
/// longer than the words hold, or an id past those the wire has.
fn mark_for(encoding: EncodingAt, split: Split) -> Option<*mut c_void> {
    let (_, len) = encoding.schema_bytes();
    let fits = len <= HERE_BYTES && encoding.packed_id >> 1 <= u32::from(u16::MAX);
    fits.then(|| core::ptr::without_provenance_mut(mark_of(encoding.packed_id, len, split.word())))
}

/// Whether the handle word `handle` is the whole of its encoding: one of no schema.
fn is_whole(handle: *mut c_void) -> bool {
    is_mark(handle) && handle.addr() >> LEN_AT == 0
}

/// An encoding a program moved into a call, let go of when this is dropped, in one word. One of no
/// schema is its own handle word, read as it is moved: a message that states a well-known encoding
/// reads nothing in the program's memory after that, and writes nothing there at all. Any other is the address of the
/// program's struct, which is no mark's, and is read there, as zenoh-pico's put reads the one it is
/// handed in place and drops it at its end
/// (`vendor/zenoh-pico/src/api/api.c` @ `_z_encoding_t *encoding = _z_encoding_from_moved(opt.encoding);`).
#[derive(Debug)]
pub(crate) struct OwnedEncoding(core::ptr::NonNull<c_void>);

const _: () = assert!(core::mem::align_of::<z_owned_encoding_t>() > MARK);

/// A state shown by what it reads.
impl core::fmt::Debug for EncodingState {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(&self.view(), f)
    }
}

// SAFETY: a moved encoding is the call's alone until this lets it go (`take_moved_encoding`), so it is
// read and let go of from whichever thread holds this.
unsafe impl Send for OwnedEncoding {}
unsafe impl Sync for OwnedEncoding {}

impl OwnedEncoding {
    /// The encoding. One body out of line for the doors that read one.
    #[inline(never)]
    pub(crate) fn view(&self) -> EncodingRef<'_> {
        let word = self.0.as_ptr();
        if is_mark(word) {
            return EncodingRef {
                packed_id: (word.addr() & ID_BITS) as u32,
                schema: None,
            };
        }
        // SAFETY: a live moved encoding, which stays where it is for as long as this holds it.
        unsafe { encoding_view(word.cast_const().cast()) }.unwrap_or(NULL_READS_AS)
    }
}

impl Drop for OwnedEncoding {
    #[inline(never)]
    fn drop(&mut self) {
        let word = self.0.as_ptr();
        if !is_mark(word) {
            // SAFETY: the moved encoding this alone holds, let go of once.
            unsafe { z_encoding_drop(word.cast()) }
        }
    }
}

/// What the null encoding reads as.
const NULL_READS_AS: EncodingRef<'static> = EncodingRef::DEFAULT;
const _: () = assert!(ENCODING_ID_DEFAULT == 0);

/// The handle word of the encoding the null one reads as ([`NULL_READS_AS`]).
const NULL_WORD: *mut c_void = z_owned_encoding_t::well_known(ENCODING_ID_DEFAULT as u32).handle;

/// Owned encoding (pico `z_owned_encoding_t`, 40 B measured).
#[repr(C)]
pub struct z_owned_encoding_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 4],
}

/// Loaned encoding (pico `z_loaned_encoding_t`), same footprint.
#[repr(C)]
pub struct z_loaned_encoding_t {
    pub(crate) handle: *mut c_void,
    pub(crate) _pad: [*mut c_void; 4],
}

/// Moved encoding (pico `z_moved_encoding_t`).
#[repr(C)]
pub struct z_moved_encoding_t {
    pub(crate) _this: z_owned_encoding_t,
}

// SAFETY: an encoding is written through a unique pointer to it alone. Behind a shared one it is
// read, and the one word a reader writes there, the split of a state, is an atomic
// (`EncodingState::split`).
unsafe impl Sync for z_owned_encoding_t {}

impl z_owned_encoding_t {
    /// The well-known encoding of wire id `id`, with no schema: its mark, which is no address, so a
    /// constant is read-only data that nothing relocates, as zenoh-pico's is.
    const fn well_known(id: u32) -> Self {
        Self {
            // The wire word is `(id << 1) | has_schema`.
            handle: core::ptr::without_provenance_mut(mark_of(id << 1, 0, Split::UNKNOWN.word())),
            _pad: [core::ptr::null_mut(); 4],
        }
    }

    #[inline]
    pub(crate) fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
            _pad: [core::ptr::null_mut(); 4],
        }
    }
}

impl z_loaned_encoding_t {
    /// A loaned view not yet pointed at anything: what a marshal holds until it binds the view to
    /// the encoding it keeps in itself, at its final address.
    pub(crate) const fn unbound() -> Self {
        Self {
            handle: core::ptr::null_mut(),
            _pad: [core::ptr::null_mut(); 4],
        }
    }

    /// A loaned view holding `state` in the four words the C side never reads, the null view for
    /// none. Its handle says whether it holds one and names it once [`Self::bind_held`] ran where
    /// the view stays.
    #[cfg(feature = "queryable")]
    pub(crate) fn holding(state: Option<EncodingState>) -> Self {
        let mut view = Self::unbound();
        if let Some(state) = state {
            // SAFETY: a state is four whole words of no padding (asserted above), as the words are.
            unsafe {
                core::ptr::from_mut(&mut view._pad)
                    .cast::<EncodingState>()
                    .write(state)
            };
            view.handle = core::ptr::NonNull::<EncodingState>::dangling()
                .as_ptr()
                .cast();
        }
        view
    }

    /// Point the view at the state it holds, where it lies now; nothing for the null view.
    #[cfg(feature = "queryable")]
    pub(crate) fn bind_held(&mut self) {
        if !self.handle.is_null() {
            self.handle = core::ptr::from_mut(&mut self._pad).cast();
        }
    }

    /// The state [`Self::holding`] wrote in this view, bound or not; none for the null view.
    #[cfg(feature = "queryable")]
    pub(crate) fn held(&self) -> Option<&EncodingState> {
        // SAFETY: a view of this constructor whose handle is not null holds a state in its words.
        (!self.handle.is_null())
            .then(|| unsafe { &*core::ptr::from_ref(&self._pad).cast::<EncodingState>() })
    }
}

/// # Safety
/// `h` must be a live handle [`store_encoding`] made.
unsafe fn free_encoding(h: *mut c_void) {
    if !is_mark(h) {
        crate::object_slot::release(h.cast::<HeldEncoding>());
    }
}

/// Let go of what the owned encoding at `owned` holds and leave it null, by the rule's one body in
/// line.
///
/// # Safety
/// `owned` is an owned encoding, null or live.
unsafe fn let_go(owned: *mut z_owned_encoding_t) {
    crate::abi::obj_drop_in_line(owned.cast(), <z_owned_encoding_t>::facts());
}

/// Whether the owned encoding at `obj` holds one, as zenoh-pico's check reads it
/// (`vendor/zenoh-pico/include/zenoh-pico/net/encoding.h` @ `static inline bool _z_encoding_check(`):
/// neither the null one nor the default id with no schema, whose word is the mark's bit alone.
///
/// # Safety
/// `obj` is null or points at an owned encoding.
unsafe fn holds(obj: *const u8) -> bool {
    !obj.is_null() && obj.cast::<usize>().read() & !MARK != 0
}

const _: () = assert!(
    !<z_owned_encoding_t as crate::abi::HandleOwnership>::BORROWABLE,
    "an owned encoding's drop lets go of every live handle"
);

impl_owned_family!(
    z_owned_encoding_t,
    z_loaned_encoding_t,
    z_moved_encoding_t,
    Some(free_encoding as unsafe fn(*mut c_void)),
    checked by holds,
    z_internal_encoding_null,
    z_internal_encoding_check,
    z_encoding_loan,
    z_encoding_loan_mut,
    z_encoding_move,
    z_encoding_take
);

/// Drop an owned encoding (pico `z_encoding_drop`): its schema is let go and its id is kept, as
/// zenoh-pico's drop clears the schema string alone
/// (`vendor/zenoh-pico/include/zenoh-pico/net/encoding.h` @ `static inline void _z_encoding_clear(`).
/// A program that reads an encoding after it dropped it reads what it would read on zenoh-pico:
/// the well-known encoding of its id, which `z_internal_encoding_check` reports as set, or the
/// null encoding when the id is the default one, which zenoh-pico's check reports as unset
/// (`_z_encoding_check`).
///
/// One of no schema holds nothing to let go of and is not written, so a drop of it again changes
/// nothing, and a well-known constant (`ZP_ENCODING_TEXT_PLAIN`), which lies in read-only data, may be
/// moved into a call as zenoh-pico's may.
///
/// # Safety
/// `this_` must be null or a moved owned encoding.
#[no_mangle]
pub unsafe extern "C" fn z_encoding_drop(this_: *mut z_moved_encoding_t) {
    crate::abi::owned_row!(drop z_owned_encoding_t, z_encoding_drop, live live_for_rows);
    let owned = this_.cast::<z_owned_encoding_t>();
    if owned.is_null() {
        return;
    }
    // SAFETY: the caller's: an owned encoding, null or live, and nothing else reads it here.
    unsafe {
        let handle = (*owned).handle;
        if is_mark(handle) {
            // Nothing is held past the words, whose schema is no more the encoding's once its handle
            // word counts none of it.
            if !is_whole(handle) {
                (*owned).handle = handle_after_drop((handle.addr() & ID_BITS) as u32);
            }
        } else if !handle.is_null() {
            // The id is read before the slot that holds it is given back.
            let packed_id = (*handle.cast::<EncodingState>()).packed_id;
            let_go(owned);
            (*owned).handle = handle_after_drop(packed_id);
        }
    }
}

/// Write a live encoding into the zeroed block at `block`, for the test of the one rule after a
/// move (`crate::owned_rows`): one held at the address of a state, whose id the drop reads before it
/// lets the encoding go. An encoding held in its own words has nothing to let go of. The state is the
/// program's: that test counts a release in place of running it, so none gives it back to a pool.
///
/// # Safety
/// `block` is a zeroed owned encoding, dropped only where a release is counted.
#[cfg(test)]
unsafe fn live_for_rows(block: *mut u8) {
    static HELD: EncodingState = EncodingState {
        packed_id: (ENCODING_ID_TO_STR.len() as u32 - 1) << 1,
        _fill: [0; STATE_FILL],
        schema_start: core::ptr::null(),
        schema_len: 0,
        split: AtomicUsize::new(Split::UNKNOWN.word()),
    };
    (*block.cast::<z_owned_encoding_t>()).handle = core::ptr::from_ref(&HELD).cast_mut().cast();
}

/// The handle word a dropped encoding of wire word `packed_id` is left with: its id's, with no schema.
#[inline(always)]
fn handle_after_drop(packed_id: u32) -> *mut c_void {
    let bare = packed_id & !1;
    if bare as usize > ID_BITS {
        return core::ptr::null_mut();
    }
    core::ptr::without_provenance_mut(mark_of(bare, 0, Split::UNKNOWN.word()))
}

/// Copy the `len` bytes at `from` to `to`, which may be some of the same bytes. A schema of four to
/// eight bytes is too short for a call to copy it by: its first and its last four, which meet or
/// overlap, are each read before either is written. `Z_OK`, the answer of the doors this ends.
///
/// # Safety
/// `from` is `len` readable bytes and `to` as many writable ones.
#[inline(always)]
unsafe fn copy_here(from: *const u8, to: *mut u8, len: usize) -> ZResult {
    /// The copy of any other length. Out of line, and answering for the door, so that a door which ends
    /// in it saves no register for it.
    ///
    /// # Safety
    /// As [`copy_here`]'s.
    #[inline(never)]
    unsafe fn copy_by_call(from: *const u8, to: *mut u8, len: usize) -> ZResult {
        // SAFETY: the caller's.
        unsafe { core::ptr::copy(from, to, len) };
        Z_OK
    }
    // SAFETY: the caller's, the two words read and written where the length holds them.
    unsafe {
        match len {
            0 => Z_OK,
            4..=8 => {
                let last = len.wrapping_sub(core::mem::size_of::<u32>());
                let head = from.cast::<u32>().read_unaligned();
                let tail = from.add(last).cast::<u32>().read_unaligned();
                to.cast::<u32>().write_unaligned(head);
                to.add(last).cast::<u32>().write_unaligned(tail);
                Z_OK
            }
            _ => copy_by_call(from, to, len),
        }
    }
}

/// [`store_split`] of an encoding whose maker looked at no byte of its schema.
///
/// # Safety
/// As [`store_split`]'s.
pub(crate) unsafe fn store_encoding(
    dst: *mut z_owned_encoding_t,
    encoding: EncodingRef<'_>,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe { store_split(dst, encoding.into(), Split::UNKNOWN) }
}

/// Keep `encoding` in the owned encoding at `dst`: here, in its own words, where they hold it, else in
/// a slot of the pool of encodings, its schema split at `split`. An empty schema is none, as zenoh-pico
/// holds it; one longer than the words is told by the wire word's flag, as whoever read or made
/// `encoding` gave it. `Z_OK`, or `_Z_ERR_SYSTEM_OUT_OF_MEMORY` with `dst` as it was when the schema is longer
/// than a slot has room for or the pool has none free.
///
/// One body out of line: every door that hands an encoding back stores it this way, but a text read into
/// the encoding's own words, and so does the set of a schema over an encoding that has no slot, whose
/// own words the schema may lie in.
///
/// # Safety
/// `dst` is an owned encoding that holds no slot, and the schema's bytes are readable, apart from it or
/// within its words.
#[inline(never)]
unsafe fn store_split(dst: *mut z_owned_encoding_t, encoding: EncodingAt, split: Split) -> ZResult {
    let (schema, len) = encoding.schema_bytes();
    if let Some(mark) = mark_for(encoding, split) {
        (*dst).handle = mark;
        let words = core::ptr::addr_of_mut!((*dst)._pad).cast();
        // SAFETY: the mark's length is within the words, which the caller's `dst` holds; the schema may
        // lie in them already, and never in the handle word before them.
        return copy_here(schema, words, len);
    }
    // SAFETY: the caller's.
    match unsafe { HeldEncoding::place(encoding, split) } {
        Some(held) => {
            (*dst).handle = held.cast();
            Z_OK
        }
        None => Z_ERR_SYSTEM_OUT_OF_MEMORY,
    }
}

/// Keep the text of `len` bytes at `s` in the owned encoding at `dst` as [`store_split`] does, when its
/// name, its first `end` bytes, is not the whole of one of the table's or its schema is past the words;
/// `id` is that of a name that is. `dst` is written without being read, and left null when it is
/// refused.
///
/// Out of line and handed what [`z_encoding_from_substr`] read, so that door ends in it and a text of
/// a name the table holds saves nothing for it.
///
/// # Safety
/// `dst` is an owned encoding's room, and `s` a text whose name ends at `end`
/// (`wz_session_core::encoding_hint::name_end`).
#[cold]
#[inline(never)]
unsafe fn store_text(
    dst: *mut z_owned_encoding_t,
    s: *const u8,
    len: usize,
    end: usize,
    id: Option<u16>,
) -> ZResult {
    dst.write(z_owned_encoding_t::null_value());
    // SAFETY: the caller's: a name is some of the text.
    let (text, name) = unsafe {
        (
            core::slice::from_raw_parts(s, len),
            core::slice::from_raw_parts(s, end),
        )
    };
    let id = id.or_else(|| wz_codecs::encoding_ids::id_begun_by(name));
    let (read, split) = wz_session_core::encoding_hint::ref_and_split_at(text, end, id);
    // SAFETY: the caller's; a null encoding holds no slot.
    unsafe { store_split(dst, read.into(), Split::of_word(split.word())) }
}

/// Read the encoding behind a loaned encoding, where its own words or its state keep it; `None` for a
/// null loan or the null encoding.
///
/// # Safety
/// `ptr` is null or a loaned encoding whose handle is null, a word [`mark_of`] made, or the address of
/// a state, and which stays where it is for `'a`.
pub(crate) unsafe fn encoding_view<'a>(ptr: *const z_loaned_encoding_t) -> Option<EncodingRef<'a>> {
    // SAFETY: the caller's.
    let loaned = unsafe { ptr.as_ref() }?;
    let handle = loaned.handle;
    if !is_mark(handle) {
        // SAFETY: the caller's: null or the address of a live state.
        return unsafe { handle.cast::<EncodingState>().as_ref() }.map(EncodingState::view);
    }
    let len = handle.addr() >> LEN_AT;
    Some(EncodingRef {
        packed_id: with_schema_flag((handle.addr() & ID_BITS) as u32, len != 0),
        // SAFETY: a mark's length is at most the words after it hold, and its maker wrote them.
        schema: (len != 0).then(|| unsafe {
            core::slice::from_raw_parts(core::ptr::from_ref(&loaned._pad).cast::<u8>(), len)
        }),
    })
}

/// Consume a moved encoding: it is the call's from here, read where the program holds it and dropped
/// there when what is answered is (`z_encoding_drop`), so the caller's value cannot be released twice,
/// a door copies none of it, and it is left as zenoh-pico's calls leave theirs, its id with no schema.
/// `None` for no pointer, which states no encoding. One that holds nothing states the encoding it
/// reads as, as zenoh-pico's calls ask the pointer alone
/// (`vendor/zenoh-pico/src/api/api.c` @ `if (opt.encoding == NULL) {`), so what its entity was
/// declared with does not go in its place.
///
/// The moved pointer is typed `*mut c_void` at the call sites that receive it
/// inside an options struct, so this takes the concrete type and the callers
/// cast — keeping the unsafe cast at ONE place rather than at each option
/// struct that carries an encoding slot.
///
/// # Safety
/// `moved` is null or a valid moved encoding, which the program leaves alone until the call ends.
pub(crate) unsafe fn take_moved_encoding(moved: *mut c_void) -> Option<OwnedEncoding> {
    let owned = core::ptr::NonNull::new(moved.cast::<z_owned_encoding_t>())?;
    // SAFETY: the caller's: a valid owned encoding, this call's alone.
    let handle = unsafe { (*owned.as_ptr()).handle };
    let word = if handle.is_null() {
        NULL_WORD
    } else if is_whole(handle) {
        handle
    } else {
        owned.as_ptr().cast()
    };
    core::ptr::NonNull::new(word).map(OwnedEncoding)
}

// --- exports ---------------------------------------------------------------

/// Build an encoding from a NUL-terminated `id;schema` string (pico
/// `z_encoding_from_str`): the substring form over the string's length, as pico's is.
#[no_mangle]
pub unsafe extern "C" fn z_encoding_from_str(
    encoding: *mut z_owned_encoding_t,
    s: *const c_char,
) -> ZResult {
    z_encoding_from_substr(encoding, s, crate::abi::c_str_len(s))
}

/// Build an encoding from an explicitly-sized `id;schema` substring (pico
/// `z_encoding_from_substr`): the one split of an `id;schema` text and its keeping. pico keeps the bytes it
/// is handed, UTF-8 or not, and so does this. A text of a name the table holds, with a schema the
/// encoding's own words do, is written there from here; any other is `store_text`'s.
///
/// Out of line: the `_from_str` door ends in this one.
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn z_encoding_from_substr(
    encoding: *mut z_owned_encoding_t,
    s: *const c_char,
    len: usize,
) -> ZResult {
    guarded(|| {
        if encoding.is_null() {
            return Z_ERR_NULL;
        }
        // pico nulls the slot first and treats a NULL string as "leave it
        // null", which is a SUCCESS there — an encoding a program never set.
        if s.is_null() {
            encoding.write(z_owned_encoding_t::null_value());
            return Z_OK;
        }
        let s = s.cast::<u8>();
        let end = wz_session_core::encoding_hint::name_end(core::slice::from_raw_parts(s, len));
        // SAFETY: a name is some of its text.
        let name = core::slice::from_raw_parts(s, end);
        let id = wz_codecs::encoding_ids::id_of_name(name);
        // The bytes past the name and its separator, none for a text that is a name alone.
        let schema_len = len.wrapping_sub(end).saturating_sub(1);
        let Some(id) = id.filter(|_| schema_len <= HERE_BYTES) else {
            return store_text(encoding, s, len, end, id);
        };
        let mark = mark_of(u32::from(id) << 1, schema_len, Split::UNKNOWN.word());
        core::ptr::addr_of_mut!((*encoding).handle).write(core::ptr::without_provenance_mut(mark));
        // SAFETY: a schema that is not empty starts past the separator, and the words hold it.
        copy_here(
            s.wrapping_add(end).wrapping_add(1),
            core::ptr::addr_of_mut!((*encoding)._pad).cast(),
            schema_len,
        )
    })
}

/// Render an encoding as `id;schema` (pico `z_encoding_to_string`).
///
/// A spent encoding renders as the DEFAULT id's string rather than as an
/// empty one: reporting `zenoh/bytes` is what a default-constructed encoding means. No encoding at
/// all is refused, the string left null.
#[no_mangle]
pub unsafe extern "C" fn z_encoding_to_string(
    encoding: *const z_loaned_encoding_t,
    string: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        if string.is_null() {
            return Z_ERR_NULL;
        }
        if encoding.is_null() {
            crate::bytes::z_internal_string_null(string);
            return Z_ERR_NULL;
        }
        // The null encoding is rendered as the default it reads as, through the one rendering; the
        // memory having no room for it is pico's out of memory, the string left null.
        let view = encoding_view(encoding).unwrap_or(NULL_READS_AS);
        let parts = wz_session_core::encoding_hint::rendered_parts(view.packed_id, view.schema);
        crate::bytes::store_joined_string(string, &parts)
    })
}

/// Whether two encodings are the same id AND the same schema (pico
/// `z_encoding_equals`): the null encoding is the default it reads as, and an empty schema is none.
#[no_mangle]
pub unsafe extern "C" fn z_encoding_equals(
    left: *const z_loaned_encoding_t,
    right: *const z_loaned_encoding_t,
) -> bool {
    // SAFETY: the caller's: each is null or a live loan.
    let (left, right) = unsafe { (id_and_schema(left), id_and_schema(right)) };
    // A callback that asks each message for one encoding asks two of no schema: no bytes are compared.
    left.id == right.id
        && left.len == right.len
        && (left.len == 0
            // SAFETY: the caller's loans, which outlive this.
            || unsafe { left.schema() == right.schema() })
}

/// A loaned encoding as [`id_and_schema`] reads it: its id, and its schema's place, read only for a
/// length past zero.
pub(crate) struct ReadEncoding {
    pub(crate) id: u32,
    at: *const u8,
    pub(crate) len: usize,
    /// Where the schema splits, as the encoding keeps it.
    #[cfg(feature = "encoding-parts")]
    pub(crate) split: Split,
}

impl ReadEncoding {
    /// The schema's bytes, none for an encoding with no schema.
    ///
    /// # Safety
    /// The loan read lives for `'a`.
    pub(crate) unsafe fn schema<'a>(&self) -> &'a [u8] {
        match self.len {
            0 => &[],
            // SAFETY: a schema that is not empty is `len` bytes at its place, its loan's.
            len => unsafe { core::slice::from_raw_parts(self.at, len) },
        }
    }
}

/// The id of a loaned encoding and where its schema lies, of no bytes when it has none: what the null
/// encoding reads as for a null loan or a null one.
///
/// # Safety
/// As [`encoding_view`]'s.
#[inline(always)]
pub(crate) unsafe fn id_and_schema(ptr: *const z_loaned_encoding_t) -> ReadEncoding {
    const NULL: ReadEncoding = ReadEncoding {
        id: NULL_READS_AS.packed_id >> 1,
        at: core::ptr::null(),
        len: 0,
        #[cfg(feature = "encoding-parts")]
        split: Split::UNKNOWN,
    };
    // SAFETY: the caller's.
    let Some(loaned) = (unsafe { ptr.as_ref() }) else {
        return NULL;
    };
    let word = loaned.handle.addr();
    if is_mark(loaned.handle) {
        return ReadEncoding {
            id: (word & ID_BITS) as u32 >> 1,
            at: core::ptr::from_ref(&loaned._pad).cast(),
            len: word >> LEN_AT,
            #[cfg(feature = "encoding-parts")]
            split: Split::of_word((word >> SPLIT_AT) & SPLIT_BITS),
        };
    }
    // SAFETY: the caller's: null or the address of a live state, whose length is zero for a schema
    // it has none of (`EncodingState::lent`).
    match unsafe { loaned.handle.cast::<EncodingState>().as_ref() } {
        Some(state) => ReadEncoding {
            id: state.packed_id >> 1,
            at: state.schema_start,
            len: state.schema_len,
            #[cfg(feature = "encoding-parts")]
            split: Split::of_word(state.split.load(core::sync::atomic::Ordering::Relaxed)),
        },
        None => NULL,
    }
}

/// Where `schema`, the bytes of the encoding behind `ptr`, splits, looked for: an encoding that has a
/// state keeps it from then on.
///
/// # Safety
/// `ptr` is a live loan as [`encoding_view`]'s, of an encoding whose schema is `schema`.
#[cfg(feature = "encoding-parts")]
pub(crate) unsafe fn split_of(ptr: *const z_loaned_encoding_t, schema: &[u8]) -> Split {
    let found = Split::of(schema);
    // SAFETY: the caller's: an encoding with a schema is no null one.
    let handle = unsafe { (*ptr).handle };
    if !is_mark(handle) {
        // SAFETY: the caller's: the address of a live state, whose split is a cell.
        let state = unsafe { &*handle.cast::<EncodingState>() };
        // Nothing else is read by it: whoever reads the word reads the whole split.
        state
            .split
            .store(found.word(), core::sync::atomic::Ordering::Relaxed);
    }
    found
}

/// Replace an encoding's schema from a NUL-terminated string (pico
/// `z_encoding_set_schema_from_str`).
#[no_mangle]
pub unsafe extern "C" fn z_encoding_set_schema_from_str(
    encoding: *mut z_loaned_encoding_t,
    schema: *const c_char,
) -> ZResult {
    guarded(|| {
        if schema.is_null() {
            return Z_ERR_NULL;
        }
        let len = crate::abi::c_str_len(schema);
        crate::ffi::step(|| z_encoding_set_schema_from_substr(encoding, schema, len))
    })
}

/// Replace an encoding's schema from an explicitly-sized substring (pico
/// `z_encoding_set_schema_from_substr`).
///
/// Out of line: the `_from_str` door ends in this one, and held a copy of its own.
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn z_encoding_set_schema_from_substr(
    encoding: *mut z_loaned_encoding_t,
    schema: *const c_char,
    len: usize,
) -> ZResult {
    guarded(|| {
        if encoding.is_null() {
            return Z_ERR_NULL;
        }
        // pico copies the bytes it is handed and asks nothing of them
        // (`src/api/encoding.c`, `z_encoding_set_schema_from_substr` ->
        // `_z_string_copy_from_substr`), so a schema that is not UTF-8 is set; one longer than the
        // room is refused as pico refuses a copy its heap cannot hold, the encoding left as it was.
        // No bytes where a length states some are refused, as pico refuses them.
        // They are named and not borrowed, since they may be some of the schema they are set over.
        let bytes = if len == 0 {
            None
        } else if let Some(at) = core::ptr::NonNull::new(schema.cast_mut().cast::<u8>()) {
            Some(core::ptr::NonNull::slice_from_raw_parts(at, len))
        } else {
            return Z_EINVAL;
        };
        // The encoding the set makes, whichever holds it: the id it had, the null encoding read as
        // the default, with the schema flag following the bytes; empty bytes take the schema away.
        let read = encoding_view(encoding).unwrap_or(NULL_READS_AS);
        let set = EncodingAt {
            packed_id: with_schema_flag(read.packed_id, bytes.is_some()),
            schema: bytes,
        };
        // A loan a program may write through is its owned encoding itself (`z_encoding_loan_mut`
        // reinterprets the owned struct), so the handle it holds is the owned encoding's.
        let handle = (*encoding).handle;
        if handle.is_null() || is_mark(handle) {
            return store_split(encoding.cast(), set, Split::UNKNOWN);
        }
        // An encoding of the pool: its state is the first field of its held encoding, which the
        // handle uniquely owns, and the schema is written into its own room. The place is the handle
        // word's, not the state's read: a pointer made of that shared read reaches the state alone,
        // and only to read it.
        match HeldEncoding::write_at(handle.cast::<HeldEncoding>(), set, Split::UNKNOWN) {
            Ok(()) => Z_OK,
            Err(no_room) => crate::bytes::no_room_code(no_room),
        }
    })
}

// --- the well-known constants ----------------------------------------------

/// Emit the well-known encodings of pico's `ENCODING_CONSTANT_MACRO` entries
/// (`vendor/zenoh-pico/src/api/encoding.c` @ `#define ENCODING_CONSTANT_MACRO(_cname, _fname, _id)`):
/// one exported constant per entry, the owned encoding a program names (`ZP_ENCODING_TEXT_PLAIN`), and
/// one accessor that hands back its loan. Each accessor is then an address and a return.
///
/// The (name -> id) pairing is the only transcribed fact, and it is adjudicated against upstream's
/// COMPILED library by
/// `tests/pico_pure_function_oracle.rs::encoding_constants_agree_with_the_real_pico_library`,
/// which walks every accessor in both implementations and compares the rendered string, and by
/// `pico_encoding_values_twice_and_diff.rs`, which walks every constant upstream's header declares. The MIME
/// string is not repeated here: it lives once in
/// [`wz_codecs::encoding_ids::ENCODING_ID_TO_STR`], indexed by the same id, so
/// `z_encoding_to_string` on a constant renders through the table the wire codec uses. An entry out
/// of its id's place, or past the table, is refused when the library is compiled.
macro_rules! encoding_constants {
    ($(($cname:ident, $fname:ident, $id:expr)),* $(,)?) => {
        // The entries are listed in the order of their ids.
        const _: () = {
            let mut rest: &[usize] = &[$($id),*];
            let mut at = 0;
            while let [id, tail @ ..] = rest {
                assert!(*id == at, "each well-known encoding is listed at its id");
                rest = tail;
                at += 1;
            }
            assert!(at == ENCODING_ID_TO_STR.len(), "every well-known encoding is listed");
        };

        /// The loan of each well-known encoding, at its id.
        #[cfg(test)]
        const WELL_KNOWN: &[extern "C" fn() -> *const z_loaned_encoding_t] = &[$($fname),*];

        $(
            /// A well-known encoding, as a program names it (pico `ENCODING_CONSTANT_MACRO`).
            #[no_mangle]
            pub static $cname: z_owned_encoding_t = z_owned_encoding_t::well_known($id);

            /// The loan of a well-known encoding (pico `ENCODING_CONSTANT_MACRO`).
            ///
            /// The returned pointer is valid for the whole program: it points at a
            /// `'static`, so a caller may hold it past any session, and there is
            /// nothing to release.
            #[no_mangle]
            pub extern "C" fn $fname() -> *const z_loaned_encoding_t {
                core::ptr::from_ref(&$cname).cast()
            }
        )*
    };
}

encoding_constants! {
    (ZP_ENCODING_ZENOH_BYTES, z_encoding_zenoh_bytes, 0),
    (ZP_ENCODING_ZENOH_STRING, z_encoding_zenoh_string, 1),
    (ZP_ENCODING_ZENOH_SERIALIZED, z_encoding_zenoh_serialized, 2),
    (ZP_ENCODING_APPLICATION_OCTET_STREAM, z_encoding_application_octet_stream, 3),
    (ZP_ENCODING_TEXT_PLAIN, z_encoding_text_plain, 4),
    (ZP_ENCODING_APPLICATION_JSON, z_encoding_application_json, 5),
    (ZP_ENCODING_TEXT_JSON, z_encoding_text_json, 6),
    (ZP_ENCODING_APPLICATION_CDR, z_encoding_application_cdr, 7),
    (ZP_ENCODING_APPLICATION_CBOR, z_encoding_application_cbor, 8),
    (ZP_ENCODING_APPLICATION_YAML, z_encoding_application_yaml, 9),
    (ZP_ENCODING_TEXT_YAML, z_encoding_text_yaml, 10),
    (ZP_ENCODING_TEXT_JSON5, z_encoding_text_json5, 11),
    (ZP_ENCODING_APPLICATION_PYTHON_SERIALIZED_OBJECT, z_encoding_application_python_serialized_object, 12),
    (ZP_ENCODING_APPLICATION_PROTOBUF, z_encoding_application_protobuf, 13),
    (ZP_ENCODING_APPLICATION_JAVA_SERIALIZED_OBJECT, z_encoding_application_java_serialized_object, 14),
    (ZP_ENCODING_APPLICATION_OPENMETRICS_TEXT, z_encoding_application_openmetrics_text, 15),
    (ZP_ENCODING_IMAGE_PNG, z_encoding_image_png, 16),
    (ZP_ENCODING_IMAGE_JPEG, z_encoding_image_jpeg, 17),
    (ZP_ENCODING_IMAGE_GIF, z_encoding_image_gif, 18),
    (ZP_ENCODING_IMAGE_BMP, z_encoding_image_bmp, 19),
    (ZP_ENCODING_IMAGE_WEBP, z_encoding_image_webp, 20),
    (ZP_ENCODING_APPLICATION_XML, z_encoding_application_xml, 21),
    (ZP_ENCODING_APPLICATION_X_WWW_FORM_URLENCODED, z_encoding_application_x_www_form_urlencoded, 22),
    (ZP_ENCODING_TEXT_HTML, z_encoding_text_html, 23),
    (ZP_ENCODING_TEXT_XML, z_encoding_text_xml, 24),
    (ZP_ENCODING_TEXT_CSS, z_encoding_text_css, 25),
    (ZP_ENCODING_TEXT_JAVASCRIPT, z_encoding_text_javascript, 26),
    (ZP_ENCODING_TEXT_MARKDOWN, z_encoding_text_markdown, 27),
    (ZP_ENCODING_TEXT_CSV, z_encoding_text_csv, 28),
    (ZP_ENCODING_APPLICATION_SQL, z_encoding_application_sql, 29),
    (ZP_ENCODING_APPLICATION_COAP_PAYLOAD, z_encoding_application_coap_payload, 30),
    (ZP_ENCODING_APPLICATION_JSON_PATCH_JSON, z_encoding_application_json_patch_json, 31),
    (ZP_ENCODING_APPLICATION_JSON_SEQ, z_encoding_application_json_seq, 32),
    (ZP_ENCODING_APPLICATION_JSONPATH, z_encoding_application_jsonpath, 33),
    (ZP_ENCODING_APPLICATION_JWT, z_encoding_application_jwt, 34),
    (ZP_ENCODING_APPLICATION_MP4, z_encoding_application_mp4, 35),
    (ZP_ENCODING_APPLICATION_SOAP_XML, z_encoding_application_soap_xml, 36),
    (ZP_ENCODING_APPLICATION_YANG, z_encoding_application_yang, 37),
    (ZP_ENCODING_AUDIO_AAC, z_encoding_audio_aac, 38),
    (ZP_ENCODING_AUDIO_FLAC, z_encoding_audio_flac, 39),
    (ZP_ENCODING_AUDIO_MP4, z_encoding_audio_mp4, 40),
    (ZP_ENCODING_AUDIO_OGG, z_encoding_audio_ogg, 41),
    (ZP_ENCODING_AUDIO_VORBIS, z_encoding_audio_vorbis, 42),
    (ZP_ENCODING_VIDEO_H261, z_encoding_video_h261, 43),
    (ZP_ENCODING_VIDEO_H263, z_encoding_video_h263, 44),
    (ZP_ENCODING_VIDEO_H264, z_encoding_video_h264, 45),
    (ZP_ENCODING_VIDEO_H265, z_encoding_video_h265, 46),
    (ZP_ENCODING_VIDEO_H266, z_encoding_video_h266, 47),
    (ZP_ENCODING_VIDEO_MP4, z_encoding_video_mp4, 48),
    (ZP_ENCODING_VIDEO_OGG, z_encoding_video_ogg, 49),
    (ZP_ENCODING_VIDEO_RAW, z_encoding_video_raw, 50),
    (ZP_ENCODING_VIDEO_VP8, z_encoding_video_vp8, 51),
    (ZP_ENCODING_VIDEO_VP9, z_encoding_video_vp9, 52),
}

/// The encoding a default-constructed value means (pico
/// `z_encoding_loan_default`, `src/api/encoding.c:266`) — literally upstream's
/// own body, `zenoh/bytes`.
#[no_mangle]
pub extern "C" fn z_encoding_loan_default() -> *const z_loaned_encoding_t {
    z_encoding_zenoh_bytes()
}

/// [`z_encoding_clone`] of an encoding that lies apart from its words, and of none.
///
/// # Safety
/// As the export's, `dst` null or valid.
// Out of line, so the copy of an encoding its words are the whole of asks for no stack.
#[inline(never)]
unsafe fn clone_apart(dst: *mut z_owned_encoding_t, this_: *const z_loaned_encoding_t) -> ZResult {
    if dst.is_null() {
        return Z_ERR_NULL;
    }
    *dst = z_owned_encoding_t::null_value();
    match encoding_view(this_) {
        Some(view) => store_encoding(dst, view),
        // A spent source clones to a null destination, which is the shape
        // `z_internal_encoding_check` reports as absent, as zenoh-pico copies an empty encoding; no
        // source at all is refused.
        None => crate::abi::vacant_code(this_, Z_OK),
    }
}

/// Duplicate an encoding into a fresh owned one (pico `z_encoding_clone`).
///
/// A DEEP copy, unlike the sibling zenoh-c ABI's handle copy. It has to be: the
/// source may be one of the `'static` constants above OR an encoding of the
/// pool a program built with [`z_encoding_from_str`], and
/// [`z_encoding_drop`] gives its slot back. Copying the hint makes those two
/// sources indistinguishable to the caller, which is what upstream's
/// `_z_encoding_copy` does.
///
/// # Safety
/// `dst` must be valid and writable; `this_` must be null or a valid loaned
/// encoding.
#[no_mangle]
pub unsafe extern "C" fn z_encoding_clone(
    dst: *mut z_owned_encoding_t,
    this_: *const z_loaned_encoding_t,
) -> ZResult {
    guarded(|| {
        if dst.is_null() || !this_.as_ref().is_some_and(|this_| is_mark(this_.handle)) {
            return clone_apart(dst, this_);
        }
        // Its words are the whole of it, wherever they lie.
        this_.cast::<z_owned_encoding_t>().copy_to(dst, 1);
        Z_OK
    })
}

/// Adopt a loaned encoding into an owned one, emptying the source (pico
/// `z_encoding_take_from_loaned`).
///
/// Hand-written rather than emitted by
/// `impl_value_ownership` because that
/// macro clears a THREE-slot pad and `z_owned_encoding_t` carries four; a
/// wrong-width clear would leave a stale pointer word in the source the caller
/// is entitled to reuse.
///
/// # Safety
/// `dst` must be valid and writable; `src` must be null or a valid loaned
/// encoding this crate produced.
#[no_mangle]
pub unsafe extern "C" fn z_encoding_take_from_loaned(
    dst: *mut z_owned_encoding_t,
    src: *mut z_loaned_encoding_t,
) -> ZResult {
    crate::abi::take_loaned(
        dst.cast(),
        src.cast(),
        core::mem::size_of::<z_owned_encoding_t>(),
    )
}

/// Whether a call let go of `owned`, made of `text/plain` with a schema and moved into it: its id is
/// left, with no schema.
#[cfg(test)]
pub(crate) fn spent(owned: &z_owned_encoding_t) -> bool {
    owned.handle == ZP_ENCODING_TEXT_PLAIN.handle
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prelude::*;
    use wz_session_core::sample::EncodingHint;

    /// What `z_encoding_from_str` stores for `s`: its bytes, split as pico's
    /// `_z_encoding_convert_from_substr` splits them.
    fn parsed(s: &str) -> EncodingHint {
        wz_session_core::encoding_hint::hint_from_bytes(s.as_bytes())
    }

    /// What `z_encoding_to_string` hands back for `hint`, read as text.
    fn rendered(hint: &EncodingHint) -> String {
        String::from_utf8(wz_session_core::encoding_hint::hint_to_bytes(hint))
            .expect("a UTF-8 encoding renders as text")
    }

    /// Every constant renders through the SAME table the wire codec uses, so a
    /// constant and a `z_encoding_from_str` of its own string are one value.
    ///
    /// This is the LOCAL half of the claim — it cannot catch a wrong (name ->
    /// id) pairing, because both sides of the comparison read the same table.
    /// The oracle leg in `tests/pico_pure_function_oracle.rs` is what pins the
    /// pairing against upstream's compiled library.
    #[test]
    fn every_constant_round_trips_through_the_id_table() {
        // SAFETY: each accessor returns a `'static` view.
        let cases: [(*const z_loaned_encoding_t, u32); 5] = [
            (z_encoding_zenoh_bytes(), 0),
            (z_encoding_text_plain(), 4),
            (z_encoding_application_json(), 5),
            (z_encoding_application_octet_stream(), 3),
            (z_encoding_video_vp9(), 52),
        ];
        for (view, id) in cases {
            // SAFETY: a `'static` view this module minted.
            let hint = unsafe { encoding_view(view) }.expect("a constant is never absent");
            assert_eq!(hint.packed_id >> 1, id, "wire id");
            assert_eq!(hint.packed_id & 1, 0, "a constant carries no schema");
            let text = rendered(&hint.to_hint());
            assert_eq!(
                text, ENCODING_ID_TO_STR[id as usize],
                "a constant renders as its table entry"
            );
            assert_eq!(
                parsed(&text).packed_id,
                hint.packed_id,
                "and parsing that string back lands on the same id"
            );
        }
    }

    /// `z_encoding_loan_default` is `zenoh/bytes`, and it is the SAME pointer —
    /// upstream's body delegates, so a caller comparing the two by identity (as
    /// `z_encoding_equals` callers do by value) sees agreement either way.
    #[test]
    fn loan_default_is_zenoh_bytes() {
        assert_eq!(z_encoding_loan_default(), z_encoding_zenoh_bytes());
        // SAFETY: two `'static` views.
        assert!(unsafe { z_encoding_equals(z_encoding_loan_default(), z_encoding_zenoh_bytes()) });
    }

    /// A clone of a `'static` constant is an INDEPENDENT owned value: dropping
    /// it must not attempt to free the constant. Pinned by cloning, dropping,
    /// and then reading the constant again — a handle copy would have freed a
    /// `'static` and this would be a use-after-free under any sanitizer.
    #[test]
    fn cloning_a_constant_yields_an_independently_droppable_value() {
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: a live local and a `'static` view.
        unsafe {
            assert_eq!(z_encoding_clone(&mut owned, z_encoding_text_plain()), Z_OK);
            assert!(z_internal_encoding_check(&owned));
            let loaned = z_encoding_loan(&owned);
            assert_eq!(
                encoding_view(loaned).expect("cloned").packed_id,
                encoding_view(z_encoding_text_plain())
                    .expect("constant")
                    .packed_id
            );
            z_encoding_drop(z_encoding_move(&mut owned));
            // A dropped encoding keeps its id, as zenoh-pico's does, and reads as the constant.
            assert!(z_internal_encoding_check(&owned));
            assert_eq!(owned.handle, (*z_encoding_text_plain()).handle);
            // The constant is still readable, which a handle copy would have
            // made false.
            assert_eq!(
                encoding_view(z_encoding_text_plain())
                    .expect("the constant survived its clone's drop")
                    .packed_id
                    >> 1,
                4
            );
        }
    }

    /// What `z_encoding_to_string` renders for `encoding`, read as text.
    ///
    /// # Safety
    /// `encoding` is null or a live loaned encoding.
    unsafe fn text_of(encoding: *const z_loaned_encoding_t) -> String {
        let mut s = z_owned_string_t::null_value();
        assert_eq!(z_encoding_to_string(encoding, &mut s), Z_OK);
        let loaned = crate::bytes::z_string_loan(&s);
        let bytes = core::slice::from_raw_parts(
            crate::bytes::z_string_data(loaned).cast::<u8>(),
            crate::bytes::z_string_len(loaned),
        )
        .to_vec();
        crate::bytes::z_string_drop(crate::bytes::z_string_move(&mut s));
        String::from_utf8(bytes).expect("an encoding renders as text")
    }

    /// A dropped encoding of a well-known id keeps the id and lets go of the schema, as
    /// zenoh-pico's `_z_encoding_clear` does: it reads as set and renders as the id alone.
    /// Turned red by `handle_after_drop` returning null, or by the drop leaving the handle null.
    #[test]
    fn a_dropped_encoding_keeps_its_id_and_lets_go_of_its_schema() {
        let mut owned = z_owned_encoding_t::null_value();
        let text = b"zenoh/string;utf8";
        // SAFETY: a live local and a live byte string of the length given.
        unsafe {
            assert_eq!(
                z_encoding_from_substr(&mut owned, text.as_ptr().cast(), 15),
                Z_OK
            );
            assert_eq!(text_of(z_encoding_loan(&owned)), "zenoh/string;ut");
            z_encoding_drop(z_encoding_move(&mut owned));
            assert!(z_internal_encoding_check(&owned), "the id is kept");
            assert_eq!(text_of(z_encoding_loan(&owned)), "zenoh/string");
            let view = encoding_view(z_encoding_loan(&owned)).expect("kept");
            assert_eq!(view.packed_id, 1 << 1, "id 1, no schema flag");
            assert!(view.schema.is_none());
            assert!(is_whole(owned.handle), "none of its words is a schema's");
        }
    }

    /// A drop of an encoding of no schema writes nothing: the encoding is its handle word, which reads
    /// after the drop as it did before. Turned red by a drop that clears the words after the handle, or
    /// one that writes the handle back.
    #[test]
    fn a_drop_of_an_encoding_of_no_schema_leaves_the_struct_as_it_was() {
        // SAFETY: a `'static` view.
        let handle = unsafe { (*z_encoding_text_plain()).handle };
        let mut owned = z_owned_encoding_t {
            handle,
            _pad: [handle; 4],
        };
        // SAFETY: a live local.
        unsafe { z_encoding_drop(z_encoding_move(&mut owned)) };
        assert_eq!(owned.handle, handle);
        assert_eq!(owned._pad, [handle; 4]);
    }

    /// A text is kept as it reads whichever way its keeping goes: its name the table's, the start of one
    /// or of none, its schema of every length up to past the encoding's own words. The struct is written
    /// without being read. Turned red by a schema of a length copied short, by a name's start read as no
    /// name, or by a schema past the words kept in them.
    #[test]
    fn a_text_is_kept_as_it_reads_whatever_its_name_and_its_length() {
        let schema: Vec<u8> = (0..=HERE_BYTES as u8).map(|at| b'a' + at % 26).collect();
        for name in [&b"text/plain"[..], b"text/pl", b"custom/x", b""] {
            for len in 0..=schema.len() {
                for is_split in [false, true] {
                    let mut text = name.to_vec();
                    if is_split {
                        text.push(b';');
                    }
                    text.extend_from_slice(&schema[..len]);
                    let stale = core::ptr::without_provenance_mut(usize::MAX << 3);
                    let mut owned = z_owned_encoding_t {
                        handle: stale,
                        _pad: [stale; 4],
                    };
                    let read = wz_session_core::encoding_hint::ref_from_bytes(&text);
                    let held = read.schema.map_or(0, <[u8]>::len);
                    // SAFETY: a live local and a live text of the length given, dropped once.
                    unsafe {
                        let made =
                            z_encoding_from_substr(&mut owned, text.as_ptr().cast(), text.len());
                        assert_eq!(made, Z_OK);
                        let kept = encoding_view(z_encoding_loan(&owned));
                        assert_eq!(kept, Some(read), "{text:?}");
                        assert_eq!(is_mark(owned.handle), held <= HERE_BYTES, "{text:?}");
                        z_encoding_drop(z_encoding_move(&mut owned));
                    }
                }
            }
        }
    }

    /// An encoding of `text/plain` reads as spent once its schema is let go of, and not before. Turned
    /// red by a `spent` that reads the id alone.
    #[test]
    fn an_encoding_is_spent_once_its_schema_is_let_go_of() {
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: a live local and a NUL-terminated string.
        unsafe {
            assert_eq!(
                z_encoding_from_str(&mut owned, c"text/plain;s".as_ptr()),
                Z_OK
            );
            assert!(!spent(&owned));
            z_encoding_drop(z_encoding_move(&mut owned));
            assert!(spent(&owned));
        }
    }

    /// A dropped encoding of the default id reads as unset, as zenoh-pico's check of id 0 with no
    /// schema does. Turned red by `handle_after_drop` keeping the default id's word.
    #[test]
    fn a_dropped_encoding_of_the_default_id_reads_as_null() {
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: a live local and a NUL-terminated string.
        unsafe {
            assert_eq!(
                z_encoding_from_str(&mut owned, c"custom_id;custom_schema".as_ptr()),
                Z_OK
            );
            assert!(z_internal_encoding_check(&owned));
            z_encoding_drop(z_encoding_move(&mut owned));
            assert!(!z_internal_encoding_check(&owned));
            assert_eq!(text_of(z_encoding_loan(&owned)), "zenoh/bytes");
        }
    }

    /// An id the table does not name is kept by a drop as a named one is, as zenoh-pico's drop leaves
    /// the id whatever it is. Turned red by a drop that keeps only the ids the table names.
    #[test]
    fn a_dropped_encoding_of_an_id_outside_the_table_keeps_its_id() {
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: a live local.
        unsafe {
            assert_eq!(
                store_encoding(
                    &mut owned,
                    EncodingRef {
                        packed_id: 200 << 1,
                        schema: None,
                    }
                ),
                Z_OK
            );
            z_encoding_drop(z_encoding_move(&mut owned));
            assert_eq!(
                encoding_view(z_encoding_loan(&owned)),
                Some(EncodingRef {
                    packed_id: 200 << 1,
                    schema: None
                })
            );
        }
    }

    /// Dropping a dropped encoding again changes nothing, and a null moved pointer is no fault.
    /// Turned red by a drop that lets go of a constant's state.
    #[test]
    fn dropping_a_dropped_encoding_again_changes_nothing() {
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: a live local and a NUL-terminated string.
        unsafe {
            assert_eq!(
                z_encoding_from_str(&mut owned, c"text/plain;utf8".as_ptr()),
                Z_OK
            );
            z_encoding_drop(z_encoding_move(&mut owned));
            let kept = owned.handle;
            z_encoding_drop(z_encoding_move(&mut owned));
            assert_eq!(owned.handle, kept);
            assert_eq!(kept, (*z_encoding_text_plain()).handle);
            assert_eq!(text_of(z_encoding_text_plain()), "text/plain");
            z_encoding_drop(core::ptr::null_mut());
        }
    }

    /// A schema past the encoding's own words, one byte longer than they hold.
    const PAST_WORDS: [u8; HERE_BYTES + 1] = [b's'; HERE_BYTES + 1];

    /// `text/plain` with the schema `schema`, as a program makes it.
    fn plain_with(schema: &[u8]) -> z_owned_encoding_t {
        let mut owned = z_owned_encoding_t::null_value();
        let mut text = b"text/plain;".to_vec();
        text.extend_from_slice(schema);
        // SAFETY: a live local and a live text of the length given.
        let made = unsafe { z_encoding_from_substr(&mut owned, text.as_ptr().cast(), text.len()) };
        assert_eq!(made, Z_OK);
        owned
    }

    /// A drop lets go of what the encoding holds, by the rule's one body: once for a schema in a slot,
    /// and nothing for a name or a schema in the encoding's own words. Turned red by a drop that gives
    /// the slot back past that body, or one that releases an encoding which holds no slot.
    #[test]
    fn a_drop_lets_go_of_a_slot_alone() {
        for (schema, held) in [(&b""[..], 0), (&b"utf8"[..], 0), (&PAST_WORDS[..], 1)] {
            let mut owned = plain_with(schema);
            // A counted release is not run, so what is dropped here is a copy of the words.
            let mut copy = z_owned_encoding_t {
                handle: owned.handle,
                _pad: owned._pad,
            };
            // SAFETY: a live local, and a copy of it whose drop gives nothing back.
            unsafe {
                let freed =
                    crate::owned_rows::releases(|| z_encoding_drop(z_encoding_move(&mut copy)));
                assert_eq!(freed, held, "a schema of {} bytes", schema.len());
                assert_eq!(copy.handle, (*z_encoding_text_plain()).handle);
                z_encoding_drop(z_encoding_move(&mut owned));
            }
        }
    }

    /// The schema's slot is given back by the drop that keeps the id: one more encoding with a schema
    /// that takes one is made and dropped than the pool has slots. Turned red by a drop that leaves
    /// the slot held.
    #[test]
    fn a_drop_that_keeps_the_id_gives_back_the_slot() {
        for _ in 0..=crate::process_pool::slots_reserved(Kind::Encoding) {
            let mut owned = plain_with(&PAST_WORDS);
            assert!(!is_mark(owned.handle));
            // SAFETY: a live local.
            unsafe { z_encoding_drop(z_encoding_move(&mut owned)) };
            assert!(is_mark(owned.handle));
        }
    }

    /// An encoding let go of keeps every id a handle word holds, to the largest, with no schema, and one
    /// past them leaves the null encoding. Turned red by the largest id read as past the word, or one
    /// past it written into the word's other parts.
    #[test]
    fn a_dropped_encoding_keeps_each_id_its_word_holds() {
        let largest = u32::from(u16::MAX) << 1;
        for packed_id in [0, 1 << 1, largest - 2, largest] {
            let left = handle_after_drop(packed_id | 1);
            assert!(is_whole(left), "{packed_id}");
            assert_eq!((left.addr() & ID_BITS) as u32, packed_id);
        }
        assert!(handle_after_drop(largest + 2).is_null());
    }

    /// `take_from_loaned` moves the handle and EMPTIES the source, including
    /// the fourth pad slot the shared macro would have left behind.
    #[test]
    fn take_from_loaned_empties_all_four_pad_slots() {
        let mut src = plain_with(&PAST_WORDS);
        let mut dst = z_owned_encoding_t::null_value();
        // SAFETY: live locals.
        unsafe {
            // Dirty every pad slot so an under-wide clear is visible.
            src._pad = [core::ptr::dangling_mut::<c_void>(); 4];
            let loaned = z_encoding_loan_mut(&mut src);
            assert_eq!(z_encoding_take_from_loaned(&mut dst, loaned), Z_OK);
            assert!(!z_internal_encoding_check(&src), "source emptied");
            assert!(src._pad.iter().all(|p| p.is_null()), "all four pad slots");
            assert_eq!(
                encoding_view(z_encoding_loan(&dst)).expect("moved").schema,
                Some(&PAST_WORDS[..])
            );
            z_encoding_drop(z_encoding_move(&mut dst));
        }
    }

    /// The ABI size a C program stack-allocates through pico's own header: five words, 40 B on a
    /// 64-bit host (`csrc/pico_layout_pins.c` holds the count against the header on any other).
    #[test]
    fn encoding_abi_size_matches_pico() {
        let words = 5 * core::mem::size_of::<*mut c_void>();
        assert_eq!(core::mem::size_of::<z_owned_encoding_t>(), words);
        assert_eq!(core::mem::size_of::<z_moved_encoding_t>(), words);
    }

    /// The packed id is the WIRE word, and bit 0 is derived from the schema
    /// rather than stored beside it — so the two cannot disagree.
    #[test]
    fn the_schema_flag_is_derived_not_stored() {
        let bare = parsed("text/plain");
        assert_eq!(bare.packed_id & 1, 0, "no schema, flag clear");
        assert_eq!(bare.packed_id >> 1, 4, "text/plain is id 4");
        assert!(bare.schema.is_none());

        let with = parsed("text/plain;utf8");
        assert_eq!(with.packed_id & 1, 1, "schema present, flag set");
        assert_eq!(with.packed_id >> 1, 4);
        assert_eq!(with.schema.as_deref(), Some(&b"utf8"[..]));
    }

    /// The flag is set or cleared whatever bit 0 held before, and the id above it is untouched.
    /// Turned red by a flag that is toggled rather than set.
    #[test]
    fn the_schema_flag_is_set_or_cleared_whatever_it_held() {
        let id: u32 = 4 << 1;
        assert_eq!(with_schema_flag(id | 1, true), id | 1);
        assert_eq!(with_schema_flag(id, true), id | 1);
        assert_eq!(with_schema_flag(id | 1, false), id);
        assert_eq!(with_schema_flag(id, false), id);
    }

    /// An UNRECOGNISED prefix is not an error — the whole string becomes the
    /// schema under the default id, which is pico's fallback and the reason
    /// `z_encoding_from_str` cannot fail on content.
    #[test]
    fn an_unknown_prefix_becomes_a_schema_on_the_default_id() {
        let e = parsed("application/x-made-up-thing-entirely");
        assert_eq!(e.packed_id >> 1, u32::from(ENCODING_ID_DEFAULT));
        assert_eq!(
            e.schema.as_deref(),
            Some(&b"application/x-made-up-thing-entirely"[..])
        );
    }

    /// zenoh-pico's contract for a schema that is not UTF-8: the setter copies
    /// the bytes it is handed (`src/api/encoding.c`,
    /// `z_encoding_set_schema_from_substr`), and `z_encoding_to_string` hands
    /// them back as they are after the id's name and `;`.
    #[test]
    fn a_schema_that_is_not_utf8_is_set_and_rendered_as_its_bytes() {
        let raw: &[u8] = &[0xFF, 0xFE, b'x'];
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: live locals.
        unsafe {
            assert_eq!(
                store_encoding(&mut owned, parsed("text/plain").view()),
                Z_OK
            );
            assert_eq!(
                z_encoding_set_schema_from_substr(
                    z_encoding_loan_mut(&mut owned),
                    raw.as_ptr().cast(),
                    raw.len()
                ),
                Z_OK
            );
            let hint = encoding_view(z_encoding_loan(&owned)).expect("set");
            assert_eq!(hint.schema, Some(raw));
            let mut want = b"text/plain;".to_vec();
            want.extend_from_slice(raw);
            assert_eq!(
                wz_session_core::encoding_hint::parts_to_bytes(hint.packed_id, hint.schema),
                want
            );
            z_encoding_drop(z_encoding_move(&mut owned));
        }
    }

    /// A well-known constant's loan, whose handle is a mark and no state, reads through every reader
    /// of a schema as its id with none: the text of its id, a clone that is its mark again, equal to an encoding made of the same text
    /// and unequal to one with a schema; a null loan reads as none. Turned red by a reader that
    /// takes a mark for the address of a state.
    #[test]
    fn a_constants_mark_reads_as_its_id_with_no_schema_through_every_reader() {
        let constant = z_encoding_text_plain();
        let mut made = z_owned_encoding_t::null_value();
        let mut with_schema = z_owned_encoding_t::null_value();
        let mut cloned = z_owned_encoding_t::null_value();
        // SAFETY: a `'static` view this module minted and live locals, each dropped once below.
        unsafe {
            assert!(is_mark((*constant).handle));
            let read = encoding_view(constant).expect("an encoding");
            assert_eq!(read.packed_id, 4 << 1);
            assert_eq!(read.schema, None);
            assert_eq!(text_of(constant), "text/plain");
            assert_eq!(z_encoding_clone(&mut cloned, constant), Z_OK);
            assert!(is_mark(cloned.handle), "a constant's clone is its mark");
            assert_eq!(z_encoding_from_str(&mut made, c"text/plain".as_ptr()), Z_OK);
            assert!(z_encoding_equals(constant, z_encoding_loan(&made)));
            assert_eq!(
                z_encoding_from_str(&mut with_schema, c"text/plain;utf8".as_ptr()),
                Z_OK
            );
            assert!(!z_encoding_equals(constant, z_encoding_loan(&with_schema)));
            assert!(encoding_view(core::ptr::null()).is_none());
            for owned in [&mut made, &mut with_schema, &mut cloned] {
                z_encoding_drop(z_encoding_move(owned));
            }
        }
    }

    /// A received encoding's schema is read where the message holds it, not copied; one with no
    /// schema reads as none.
    #[test]
    fn a_received_schema_is_read_where_it_lies() {
        let message = b"utf8".to_vec();
        // SAFETY: the state is dropped before `message`.
        let received = unsafe { EncodingState::lent((4 << 1) | 1, Some(message.as_slice())) };
        let view = received.view();
        assert_eq!(view.packed_id, (4 << 1) | 1);
        assert_eq!(
            view.schema.map(<[u8]>::as_ptr),
            Some(message.as_ptr()),
            "the schema is the message's own bytes"
        );
        assert_eq!(
            wz_session_core::encoding_hint::parts_to_bytes(view.packed_id, view.schema),
            b"text/plain;utf8".to_vec()
        );

        // SAFETY: a state of no schema borrows nothing.
        let bare = unsafe { EncodingState::lent(4 << 1, None) };
        assert_eq!(bare.view().schema, None);
    }

    /// A state reads its schema by start and length whoever holds the bytes: none for no schema,
    /// the lender's own for a received one, present and empty for an empty one; and the state is
    /// four words.
    #[test]
    fn a_states_schema_is_one_start_and_length_whoever_holds_it() {
        // SAFETY: a state of no schema borrows nothing.
        let bare = unsafe { EncodingState::lent(4 << 1, None) };
        assert_eq!(bare.view().schema, None);

        let message = b"utf8".to_vec();
        // SAFETY: the states that borrow `message` are dropped before it.
        let received = unsafe { EncodingState::lent((4 << 1) | 1, Some(message.as_slice())) };
        assert_eq!(received.schema_start, message.as_ptr());
        assert_eq!(received.view().schema, Some(&b"utf8"[..]));
        assert_eq!(received.view().packed_id, (4 << 1) | 1);

        // SAFETY: as above.
        let empty = unsafe { EncodingState::lent((4 << 1) | 1, Some(&message[..0])) };
        assert_eq!(empty.view().schema, Some(&b""[..]), "present, and empty");
        drop(message);

        assert_eq!(
            core::mem::size_of::<EncodingState>(),
            4 * core::mem::size_of::<usize>()
        );
    }

    /// An owned encoding past its words reads its schema from the room of its own slot, and a schema set on it is
    /// written into that room; an empty one takes the schema and its flag away.
    #[test]
    fn an_owned_encoding_reads_and_sets_its_schema_in_its_own_room() {
        let mut owned = plain_with(&PAST_WORDS);
        assert!(!is_mark(owned.handle), "CONTROL: it has a slot");
        // SAFETY: live locals.
        unsafe {
            let held = owned.handle.cast::<HeldEncoding>();
            let room = core::ptr::addr_of!((*held).kept) as usize;
            let room = room..room + core::mem::size_of::<BoundedEncoding>();
            let read = encoding_view(z_encoding_loan(&owned)).expect("made");
            let at = read.schema.expect("a schema").as_ptr() as usize;
            assert!(
                room.contains(&at),
                "the schema lies in the encoding's own room"
            );
            assert_eq!(
                z_encoding_set_schema_from_str(z_encoding_loan_mut(&mut owned), c"other".as_ptr()),
                Z_OK
            );
            let set = encoding_view(z_encoding_loan(&owned)).expect("set");
            assert_eq!(set.schema, Some(&b"other"[..]));
            assert_eq!(
                set.packed_id,
                (4 << 1) | 1,
                "a schema that replaces another keeps the flag"
            );
            assert!(room.contains(&(set.schema.expect("set").as_ptr() as usize)));
            assert_eq!(
                z_encoding_set_schema_from_substr(
                    z_encoding_loan_mut(&mut owned),
                    core::ptr::null(),
                    0
                ),
                Z_OK
            );
            assert_eq!(
                encoding_view(z_encoding_loan(&owned)).expect("cleared"),
                EncodingRef {
                    packed_id: 4 << 1,
                    schema: None
                }
            );
            z_encoding_drop(z_encoding_move(&mut owned));
        }
    }

    /// A schema set on an encoding that holds one replaces it, and an id the table names no
    /// constant for keeps its number through every set, the schema flag following the bytes. Turned red by a set that reads the id from the table, keeps the schema it
    /// replaced, or leaves the flag of one taken away.
    #[test]
    fn a_set_schema_replaces_the_one_held_and_an_unlisted_id_keeps_its_number() {
        let unlisted = u32::try_from(ENCODING_ID_TO_STR.len()).expect("the table's ids fit") + 7;
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: live locals; the handle is one `store_encoding` made.
        unsafe {
            assert_eq!(
                store_encoding(
                    &mut owned,
                    EncodingRef {
                        packed_id: unlisted << 1,
                        schema: None
                    }
                ),
                Z_OK
            );
            for (schema, flag) in [(&b"first"[..], 1), (&b"second"[..], 1), (&b""[..], 0)] {
                assert_eq!(
                    z_encoding_set_schema_from_substr(
                        z_encoding_loan_mut(&mut owned),
                        schema.as_ptr().cast(),
                        schema.len()
                    ),
                    Z_OK
                );
                assert_eq!(
                    encoding_view(z_encoding_loan(&owned)).expect("held"),
                    EncodingRef {
                        packed_id: (unlisted << 1) | flag,
                        schema: (flag == 1).then_some(schema)
                    },
                    "{schema:?}"
                );
            }
            z_encoding_drop(z_encoding_move(&mut owned));
        }
    }

    /// A schema one byte past the room an encoding has is refused where it is made, with pico's
    /// code for a copy its heap cannot hold, the output left null; set on an encoding that holds
    /// one, it is refused and the encoding keeps its schema.
    #[test]
    fn a_schema_past_the_room_is_refused_and_leaves_its_target_as_it_was() {
        let mut label = b"text/plain;".to_vec();
        let past_room = label.len() + wz_session_core::caps::MAX_ENCODING_SCHEMA_BYTES + 1;
        label.resize(past_room, b's');
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: live locals.
        unsafe {
            assert_eq!(
                z_encoding_from_substr(&mut owned, label.as_ptr().cast(), label.len()),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
            assert!(!z_internal_encoding_check(&owned), "refused, left null");
            assert_eq!(
                z_encoding_from_str(&mut owned, c"text/plain;utf8".as_ptr()),
                Z_OK
            );
            let past = &label[b"text/plain;".len()..];
            assert_eq!(
                z_encoding_set_schema_from_substr(
                    z_encoding_loan_mut(&mut owned),
                    past.as_ptr().cast(),
                    past.len()
                ),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
            assert_eq!(
                encoding_view(z_encoding_loan(&owned)).expect("kept").schema,
                Some(&b"utf8"[..]),
                "a refused schema leaves the one it had"
            );
            z_encoding_drop(z_encoding_move(&mut owned));
        }
    }

    /// Each well-known accessor is the view at the index of its own id, whose handle is the
    /// constant's mark and reads as the id with no schema, and the table holds no address: each word
    /// is a mark or one of the zero words past the last view. Turned red by a view whose handle is an
    /// address, an accessor off its id's place, or a mark that reads another id.
    #[test]
    fn each_constant_is_its_mark_and_nothing_else() {
        assert_eq!(WELL_KNOWN.len(), ENCODING_ID_TO_STR.len());
        for (id, constant) in WELL_KNOWN.iter().enumerate() {
            let view = constant();
            // SAFETY: a `'static` view this module minted.
            let handle = unsafe { (*view).handle };
            assert!(is_mark(handle), "the view at an id holds a mark");
            assert_eq!(handle.addr(), (id << 1) | MARK);
            // SAFETY: as above.
            let read = unsafe { encoding_view(view) }.expect("a constant is never absent");
            assert_eq!(read.packed_id, (id as u32) << 1);
            assert_eq!(read.schema, None);
            // SAFETY: as above.
            assert!(unsafe { (*view)._pad }.iter().all(|word| word.is_null()));
        }
        assert_eq!(
            z_encoding_text_plain(),
            core::ptr::from_ref(&ZP_ENCODING_TEXT_PLAIN).cast()
        );
    }

    /// A state is read as a state whatever it reads: one that reads as a well-known encoding of no
    /// schema lies at an even address and is not a mark, so a drop would let it go; the mark of its
    /// id is the constant's handle. Turned red by a mark bit a state's address could carry.
    #[test]
    fn a_state_reading_as_a_constant_is_not_a_mark() {
        // SAFETY: no schema is borrowed.
        let lookalike = unsafe { EncodingState::lent(4 << 1, None) };
        let at = (&lookalike as *const EncodingState)
            .cast_mut()
            .cast::<c_void>();
        assert!(!is_mark(at));
        let loaned = z_loaned_encoding_t {
            handle: at,
            _pad: [core::ptr::null_mut(); 4],
        };
        // SAFETY: a live loan of the live state.
        assert_eq!(unsafe { encoding_view(&loaned) }, Some(lookalike.view()));
        // SAFETY: a `'static` view this module minted.
        let constant = unsafe { (*z_encoding_text_plain()).handle };
        assert_eq!(
            mark_for(lookalike.view().into(), Split::UNKNOWN),
            Some(constant)
        );
        // SAFETY: a live null encoding.
        assert!(unsafe { encoding_view(&z_loaned_encoding_t::unbound()) }.is_none());
    }

    /// A moved encoding with a schema is read where the program holds it, and let go of when the call's
    /// hold of it is dropped: its slot is given back then and its struct keeps the id, as zenoh-pico's
    /// drop at the end of a put leaves it. One of no schema is its word, and its struct is left as it
    /// is; a null one is none. Turned red by a take that copies a schema out or that takes one with a
    /// schema for its id alone, or by a hold whose drop leaves the slot out.
    #[test]
    fn a_moved_encoding_is_read_in_place_and_let_go_of_at_the_calls_end() {
        for schema in [&b""[..], &b"utf8"[..], &PAST_WORDS[..]] {
            for _ in 0..100 {
                let mut owned = plain_with(schema);
                // SAFETY: a live local, taken once and left alone until the hold is dropped.
                unsafe {
                    let lent = encoding_view(z_encoding_loan(&owned)).and_then(|view| view.schema);
                    let lent = lent.map(<[u8]>::as_ptr);
                    let taken = take_moved_encoding(z_encoding_move(&mut owned).cast());
                    let taken = taken.expect("an encoding");
                    let by_word = is_mark(taken.0.as_ptr());
                    assert_eq!(by_word, schema.is_empty());
                    assert!(z_internal_encoding_check(&owned));
                    assert_eq!(taken.view().packed_id >> 1, 4);
                    assert_eq!(taken.view().schema.unwrap_or_default(), schema);
                    assert_eq!(taken.view().schema.map(<[u8]>::as_ptr), lent, "not copied");
                    drop(taken);
                    assert_eq!(
                        owned.handle, ZP_ENCODING_TEXT_PLAIN.handle,
                        "its id is left"
                    );
                    let again = take_moved_encoding(z_encoding_move(&mut owned).cast());
                    assert_eq!(again.expect("the id").view().schema, None);
                }
            }
        }
        // SAFETY: null moves nothing.
        assert!(unsafe { take_moved_encoding(core::ptr::null_mut()) }.is_none());
    }

    /// A moved encoding that holds nothing is the default one, stated, and is not written. Turned red
    /// by one read as none stated, which an entity's own encoding then takes the place of.
    #[test]
    fn a_moved_encoding_that_holds_nothing_states_the_default() {
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: a live local, taken once and left alone until the hold is dropped.
        let taken = unsafe { take_moved_encoding(z_encoding_move(&mut owned).cast()) };
        assert_eq!(
            taken.as_ref().map(OwnedEncoding::view),
            Some(EncodingRef::DEFAULT)
        );
        drop(taken);
        assert!(owned.handle.is_null(), "left as it was");
    }

    /// A constant moved straight into a call is read and nothing of it is written, whether the call sends
    /// it or lets it go unsent: it lies in read-only data. Killed by a take or a drop that writes the
    /// struct of an encoding of no schema.
    #[test]
    fn a_constant_moved_into_a_call_is_not_written() {
        for constant in [&ZP_ENCODING_ZENOH_BYTES, &ZP_ENCODING_TEXT_PLAIN] {
            let moved = core::ptr::from_ref(constant)
                .cast_mut()
                .cast::<z_moved_encoding_t>();
            let before = constant.handle;
            // SAFETY: neither the take, the hold's end nor the drop writes an encoding of no schema,
            // which is what is under test.
            unsafe {
                let taken = take_moved_encoding(moved.cast()).expect("an encoding");
                assert_eq!(taken.view().packed_id, (before.addr() & ID_BITS) as u32);
                drop(taken);
                z_encoding_drop(moved);
            }
            assert_eq!(constant.handle, before);
        }
    }

    /// The check reads an encoding as zenoh-pico's does: set for an id other than the default or for a
    /// schema, unset for the default id with none however it was made. Turned red by the check every
    /// other owned value has, which reads any handle word but null as a value.
    #[test]
    fn the_default_encoding_reads_as_unset() {
        // SAFETY: live locals, constants and NUL-terminated strings.
        unsafe {
            assert!(!z_internal_encoding_check(core::ptr::null()));
            assert!(!z_internal_encoding_check(&ZP_ENCODING_ZENOH_BYTES));
            assert!(z_internal_encoding_check(&ZP_ENCODING_ZENOH_STRING));
            for (text, set) in [
                (c"zenoh/bytes", false),
                (c"zenoh/bytes;s", true),
                (c"text/plain", true),
                (c"custom", true),
            ] {
                let mut owned = z_owned_encoding_t::null_value();
                assert_eq!(z_encoding_from_str(&mut owned, text.as_ptr()), Z_OK);
                assert_eq!(z_internal_encoding_check(&owned), set, "{text:?}");
                z_encoding_drop(z_encoding_move(&mut owned));
            }
        }
    }

    /// A clone is a value of its own of the same encoding whichever form holds it, and two encodings
    /// are equal by their id and their schema's bytes alone. Turned red by a clone that copies a slot's
    /// address, one that leaves a schema in the words behind, or an equality that reads the lengths
    /// or the ids alone.
    #[test]
    fn a_clone_equals_its_source_and_outlives_it() {
        let schemas = [&b""[..], b"utf8", b"utf7", b"utf-8", &PAST_WORDS[..]];
        for (nth, schema) in schemas.into_iter().enumerate() {
            let mut source = plain_with(schema);
            let mut clone = z_owned_encoding_t::null_value();
            // SAFETY: live locals, each let go of once.
            unsafe {
                assert_eq!(z_encoding_clone(&mut clone, z_encoding_loan(&source)), Z_OK);
                assert!(z_encoding_equals(
                    z_encoding_loan(&source),
                    z_encoding_loan(&clone)
                ));
                z_encoding_drop(z_encoding_move(&mut source));
                let view = encoding_view(z_encoding_loan(&clone)).expect("a value of its own");
                assert_eq!(view.schema.unwrap_or_default(), schema);
                for (other, schema) in schemas.into_iter().enumerate() {
                    let mut beside = plain_with(schema);
                    let equal =
                        z_encoding_equals(z_encoding_loan(&beside), z_encoding_loan(&clone));
                    assert_eq!(equal, nth == other, "{nth} {other}");
                    z_encoding_drop(z_encoding_move(&mut beside));
                }
                assert!(!z_encoding_equals(
                    z_encoding_application_json(),
                    z_encoding_loan(&clone)
                ));
                z_encoding_drop(z_encoding_move(&mut clone));
            }
        }
        let mut none = plain_with(b"utf8");
        let spent = z_owned_encoding_t::null_value();
        // SAFETY: live locals, the target's schema in its words and so free to be written over.
        unsafe {
            assert_eq!(
                z_encoding_clone(&mut none, z_encoding_loan(&spent)),
                Z_OK,
                "the copy of a null encoding is one"
            );
            assert!(!z_internal_encoding_check(&none));
            none = plain_with(b"utf8");
            assert_eq!(z_encoding_clone(&mut none, core::ptr::null()), Z_ERR_NULL);
            assert!(!z_internal_encoding_check(&none), "a refused copy is null");
        }
    }

    /// A schema of each length the encoding's own words hold lies in them, takes no slot, and is a
    /// whole value of the struct a program copies: the copy reads the same after the first is dropped.
    /// One byte more takes a slot. Turned red by a length that runs into the id's bits, or by a
    /// handle word that holds an address of the struct.
    #[test]
    fn a_schema_the_words_hold_lies_in_them_and_goes_with_the_struct() {
        for len in 0..=HERE_BYTES {
            let mut owned = plain_with(&PAST_WORDS[..len]);
            assert!(is_mark(owned.handle), "{len}");
            let mut copy = z_owned_encoding_t {
                handle: owned.handle,
                _pad: owned._pad,
            };
            // SAFETY: live locals, each dropped once.
            unsafe {
                z_encoding_drop(z_encoding_move(&mut owned));
                let view = encoding_view(z_encoding_loan(&copy)).expect("a value of its own");
                assert_eq!(view.packed_id, (4 << 1) | u32::from(len != 0));
                assert_eq!(view.schema.unwrap_or_default(), &PAST_WORDS[..len]);
                z_encoding_drop(z_encoding_move(&mut copy));
            }
        }
        let mut past = plain_with(&PAST_WORDS);
        assert!(!is_mark(past.handle));
        // SAFETY: a live local.
        unsafe { z_encoding_drop(z_encoding_move(&mut past)) };
    }

    /// The largest id the wire has and the longest schema held here stand side by side in the handle
    /// word, each read back whole.
    #[test]
    fn the_largest_id_and_the_longest_schema_share_the_handle_word() {
        let stated = EncodingRef {
            packed_id: (u32::from(u16::MAX) << 1) | 1,
            schema: Some(&PAST_WORDS[..HERE_BYTES]),
        };
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: a live local.
        unsafe {
            assert_eq!(store_encoding(&mut owned, stated), Z_OK);
            assert!(is_mark(owned.handle));
            assert_eq!(encoding_view(z_encoding_loan(&owned)), Some(stated));
            z_encoding_drop(z_encoding_move(&mut owned));
        }
        let past = EncodingRef {
            packed_id: (u32::from(u16::MAX) + 1) << 1,
            schema: None,
        };
        assert_eq!(
            mark_for(past.into(), Split::UNKNOWN),
            None,
            "an id past the wire's is no word's"
        );
    }

    /// A schema set over one held here is written in the words, a longer one takes a slot, and a part of
    /// the encoding's own schema set as its schema is read before it is written over. Turned red by a
    /// set that copies forward over its own source.
    #[test]
    fn a_schema_is_set_over_one_held_in_the_words() {
        let mut owned = plain_with(b"abcdefgh");
        // SAFETY: live locals.
        unsafe {
            // Every address of the encoding is made of this one, as a program's are of its own
            // variable's: a borrow of the whole of it would end the address of its words.
            let place = core::ptr::addr_of_mut!(owned);
            let set = |at: *const u8, len: usize| {
                z_encoding_set_schema_from_substr(z_encoding_loan_mut(place), at.cast(), len)
            };
            let read = || {
                let view = encoding_view(z_encoding_loan(place)).expect("set");
                assert_eq!(view.packed_id >> 1, 4);
                view.schema.unwrap_or_default().to_vec()
            };
            let own = core::ptr::addr_of!((*place)._pad).cast::<u8>();
            assert_eq!(set(own.add(2), 6), Z_OK);
            assert_eq!(read(), b"cdefgh");
            assert_eq!(set(PAST_WORDS.as_ptr(), PAST_WORDS.len()), Z_OK);
            assert!(!is_mark((*place).handle));
            assert_eq!(read(), PAST_WORDS);
            assert_eq!(set(b"xy".as_ptr(), 2), Z_OK);
            assert_eq!(read(), b"xy");
            z_encoding_drop(z_encoding_move(place));
        }
    }

    /// A part of the schema a slot holds, set as the encoding's schema, is read before it is written
    /// over: the set keeps those bytes, moved to the head of the room, and zeros after them. Turned red
    /// by a copy that takes the bytes to lie apart from the room, which a build that checks its own
    /// calls stops at.
    #[test]
    fn a_schema_is_set_over_the_one_a_slot_holds_it_in() {
        let past: Vec<u8> = (0..=u8::try_from(HERE_BYTES).expect("a few words")).collect();
        let mut owned = plain_with(&past);
        // SAFETY: a live local, every address of it made of the one, and its schema read where the
        // view says it lies.
        unsafe {
            let place = core::ptr::addr_of_mut!(owned);
            assert!(!is_mark((*place).handle), "held in a slot");
            let view = || encoding_view(z_encoding_loan(place)).expect("set");
            let part = view().schema.expect("a schema").as_ptr().add(2);
            let set = z_encoding_set_schema_from_substr(
                z_encoding_loan_mut(place),
                part.cast(),
                past.len() - 2,
            );
            assert_eq!(set, Z_OK);
            assert_eq!(view().packed_id, (4 << 1) | 1);
            assert_eq!(view().schema, Some(&past[2..]));
            z_encoding_drop(z_encoding_move(place));
        }
    }

    /// Two encodings are equal by their ids and schemas, wherever each holds its schema, and the null
    /// one equals the default it reads as.
    #[test]
    fn encodings_are_equal_by_what_they_read_as() {
        let mut held = plain_with(b"utf8");
        // SAFETY: the state is read while `utf8` lives; a null loan reads as the default.
        unsafe {
            let state = EncodingState::lent((4 << 1) | 1, Some(b"utf8"));
            let mut lent = z_loaned_encoding_t::unbound();
            lent.handle = core::ptr::from_ref(&state).cast_mut().cast();
            assert!(z_encoding_equals(z_encoding_loan(&held), &lent));
            assert!(!z_encoding_equals(&lent, z_encoding_text_plain()));
            let null = z_loaned_encoding_t::unbound();
            assert!(z_encoding_equals(&null, z_encoding_zenoh_bytes()));
            z_encoding_drop(z_encoding_move(&mut held));
        }
    }

    /// An encoding of no schema whose id the table names is its constant: it takes no slot, as
    /// zenoh-pico's allocates nothing for one, and dropping it leaves the constant as it was.
    #[test]
    fn an_encoding_of_no_schema_is_its_constant_and_takes_no_slot() {
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: a live local and `'static` views.
        unsafe {
            assert_eq!(
                z_encoding_from_str(&mut owned, c"text/plain".as_ptr()),
                Z_OK
            );
            assert_eq!(
                owned.handle,
                (*z_encoding_text_plain()).handle,
                "the owned encoding is the constant's mark"
            );
            assert!(is_mark(owned.handle));
            z_encoding_drop(z_encoding_move(&mut owned));
            assert_eq!(
                encoding_view(z_encoding_text_plain())
                    .expect("still there")
                    .packed_id,
                4 << 1
            );
        }
    }

    /// zenoh-pico's own schema test: a schema set on the null encoding, which pico reads as the
    /// default, and on an encoding of no schema, gives each a schema of its own
    /// (`vendor/zenoh-pico/tests/z_api_encoding_test.c` @ `void test_with_schema(void) {`).
    #[test]
    fn a_schema_is_set_on_the_null_encoding_and_on_a_constant() {
        let rendered_of = |owned: &z_owned_encoding_t| {
            // SAFETY: a live owned encoding.
            let read = unsafe { encoding_view(z_encoding_loan(owned)) }.expect("an encoding");
            String::from_utf8(wz_session_core::encoding_hint::parts_to_bytes(
                read.packed_id,
                read.schema,
            ))
            .expect("text")
        };
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: live locals.
        unsafe {
            z_internal_encoding_null(&mut owned);
            assert_eq!(
                z_encoding_set_schema_from_str(
                    z_encoding_loan_mut(&mut owned),
                    c"my_schema".as_ptr()
                ),
                Z_OK
            );
            assert_eq!(rendered_of(&owned), "zenoh/bytes;my_schema");
            z_encoding_drop(z_encoding_move(&mut owned));

            assert_eq!(
                z_encoding_from_str(&mut owned, c"zenoh/string;".as_ptr()),
                Z_OK
            );
            assert_eq!(
                owned.handle,
                (*z_encoding_zenoh_string()).handle,
                "an empty schema is none, so the encoding is the constant"
            );
            assert_eq!(
                z_encoding_set_schema_from_substr(
                    z_encoding_loan_mut(&mut owned),
                    c"my_schema".as_ptr(),
                    3
                ),
                Z_OK
            );
            assert_eq!(rendered_of(&owned), "zenoh/string;my_");
            assert_ne!(owned.handle, (*z_encoding_zenoh_string()).handle);
            z_encoding_drop(z_encoding_move(&mut owned));
            assert_eq!(
                encoding_view(z_encoding_zenoh_string())
                    .expect("the constant")
                    .schema,
                None,
                "the constant the schema was set over is as it was"
            );
        }
    }

    /// An owned encoding whose schema is past its words lies in a slot of the pool of encodings, not on the heap, in a library
    /// with the process pools.
    #[test]
    fn an_owned_encoding_lies_in_the_pool_of_encodings() {
        let mut owned = plain_with(&PAST_WORDS);
        // SAFETY: a live local.
        unsafe {
            let place = core::ptr::NonNull::new(owned.handle.cast::<u8>()).expect("made");
            assert!(crate::process_pool::lies_in_pools(place));
            z_encoding_drop(z_encoding_move(&mut owned));
        }
    }

    /// Round trip through the rendering, for the shapes the attachment
    /// programs actually use. The ORACLE test compares against upstream; this
    /// one keeps the intent readable without a built pico.
    #[test]
    fn to_string_round_trips_the_common_shapes() {
        for s in ["zenoh/bytes", "text/plain", "application/json"] {
            assert_eq!(rendered(&parsed(s)), s);
        }
        assert_eq!(rendered(&parsed("text/plain;utf8")), "text/plain;utf8");
    }

    /// The null encoding renders as the default it reads as; no encoding at all, and a null string to
    /// write into, are refused. Turned red by a null encoding rendered as anything but `zenoh/bytes`,
    /// or by a null pointer read as it.
    #[test]
    fn a_null_encoding_renders_as_the_default() {
        let none = z_owned_encoding_t::null_value();
        // SAFETY: a null encoding and a string of this test's own, let go of before it ends.
        unsafe {
            let mut out = z_owned_string_t::null_value();
            assert_eq!(z_encoding_to_string(z_encoding_loan(&none), &mut out), Z_OK);
            let view = crate::bytes::z_string_loan(&out);
            let text = core::slice::from_raw_parts(
                crate::bytes::z_string_data(view).cast::<u8>(),
                crate::bytes::z_string_len(view),
            );
            assert_eq!(text, b"zenoh/bytes");
            assert_eq!(
                text,
                ENCODING_ID_TO_STR[usize::from(ENCODING_ID_DEFAULT)].as_bytes()
            );
            crate::bytes::z_string_drop(crate::bytes::z_string_move(&mut out));
            assert_eq!(
                z_encoding_to_string(core::ptr::null(), &mut out),
                Z_ERR_NULL
            );
            assert!(!crate::bytes::z_internal_string_check(&out));
            assert_eq!(
                z_encoding_to_string(z_encoding_loan(&none), core::ptr::null_mut()),
                Z_ERR_NULL
            );
        }
    }

    /// A schema of no bytes takes the schema away; no bytes where a length states some are
    /// `Z_EINVAL`, and no text at all `Z_ERR_NULL`, the encoding left as it was by either. Turned red
    /// by a null schema read as the empty one (`schema.is_null() || len == 0`).
    #[test]
    fn a_null_schema_of_a_stated_length_is_refused() {
        let mut encoding = plain_with(b"utf8");
        // SAFETY: a live encoding of this test's own, and null texts no byte is read of.
        unsafe {
            let loaned = z_encoding_loan_mut(&mut encoding);
            assert_eq!(
                z_encoding_set_schema_from_substr(loaned, core::ptr::null(), 4),
                Z_EINVAL
            );
            assert_eq!(
                z_encoding_set_schema_from_str(loaned, core::ptr::null()),
                Z_ERR_NULL
            );
            let mut same = plain_with(b"utf8");
            assert!(
                z_encoding_equals(loaned, z_encoding_loan(&same)),
                "as it was"
            );
            assert_eq!(
                z_encoding_set_schema_from_substr(loaned, core::ptr::null(), 0),
                Z_OK
            );
            assert!(!z_encoding_equals(loaned, z_encoding_loan(&same)));
            z_encoding_drop(z_encoding_move(&mut same));
            z_encoding_drop(z_encoding_move(&mut encoding));
        }
    }
}
