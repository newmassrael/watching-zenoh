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

use wz_session_core::sample::{BoundedEncoding, EncodingRef};

use crate::abi::{impl_owned_family, z_owned_string_t};
use crate::bytes::{ByteBuf, NoRoom};
use crate::ffi::guarded;
use crate::object_slot::{Kind, Placed, Slot};
use crate::result::{ZResult, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK};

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

// A state is as many bytes as its fields, so none of them is padding; a loaned encoding is words,
// as many as the constants' table lays after each mark ([`MARKS`]); and no state lies at an
// address a mark's bit is set in.
const _: () = {
    use core::mem::{align_of, size_of};
    assert!(
        size_of::<EncodingState>()
            == size_of::<u32>()
                + STATE_FILL
                + size_of::<*const u8>()
                + size_of::<usize>()
                + size_of::<usize>()
    );
    assert!(size_of::<z_loaned_encoding_t>() == LOANED_WORDS * size_of::<usize>());
    assert!(align_of::<z_loaned_encoding_t>() == align_of::<usize>());
    assert!(align_of::<EncodingState>() > MARK);
    // The schema's words are a lent payload's, read as one where they lie (`EncodingState::schema`).
    use core::mem::offset_of;
    let wide = size_of::<usize>() == 8;
    assert!(offset_of!(EncodingState, schema_start) == if wide { 8 } else { 4 });
    assert!(offset_of!(EncodingState, schema_len) == if wide { 16 } else { 8 });
    assert!(offset_of!(EncodingState, _spare) == if wide { 24 } else { 12 });
};

/// Behind a loaned encoding: the packed wire word and where the schema lies. The handle of an owned
/// encoding points at the state of its [`HeldEncoding`], or is the mark of its well-known constant
/// for an encoding of no schema ([`constant_mark`]); a sample's, a reply's or a query's points at
/// the state its marshal holds.
///
/// The schema is the words of a payload lent over its bytes whoever holds them, so the state holds
/// none of them: their lender's, or the block a value kept past its callback copied them into and
/// holds beside it. A held sample's and a cached reply's marshal lends it as the chain of the
/// pieces it lies in ([`Self::lent_over`]), which its readers walk or copy in their own call.
///
/// The fields fill whole words, with no padding between them: a state is written into the four
/// words of a marshal's loaned view the C side never reads, and a view is read as five pointers,
/// which a byte of padding would make a read of an uninitialised one.
#[repr(C)]
pub(crate) struct EncodingState {
    packed_id: u32,
    /// The rest of the word `packed_id` begins, zero; none on a target of 32-bit words.
    _fill: [u8; STATE_FILL],
    /// Where the schema starts, null for an encoding that carries none, and with the next word the
    /// words of a payload lent over it ([`crate::bytes::ByteBuf::words`]). The bytes are another's:
    /// a received message's, read for as long as the marshal that holds this state does
    /// ([`Self::lent`]), or the room of the held encoding this state is part of, which never moves
    /// while it lives; or the block of the value kept past its callback that holds this state.
    schema_start: *const u8,
    schema_len: usize,
    /// Zero: a lent payload's block, which it has none of, and the word that makes a state four
    /// whole words.
    _spare: usize,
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
    pub(crate) unsafe fn lent(packed_id: u32, schema: Option<&[u8]>) -> Self {
        Self {
            packed_id,
            _fill: [0; STATE_FILL],
            schema_start: schema.map_or(core::ptr::null(), <[u8]>::as_ptr),
            schema_len: schema.map_or(0, <[u8]>::len),
            _spare: 0,
        }
    }

    /// The encoding a held sample's or a cached reply's marshal lends, its schema the payload
    /// `schema` its lender lends, the chain of the pieces it lies in among them: nothing is copied
    /// for it ([`Self::lent`]).
    ///
    /// # Safety
    /// `schema` holds no block, and it and the bytes it lends outlive the state.
    #[cfg(any(feature = "query", feature = "advanced"))]
    pub(crate) unsafe fn lent_over(packed_id: u32, schema: Option<&ByteBuf>) -> Self {
        // SAFETY: the caller's: a lent payload.
        let (schema_start, schema_len) =
            schema.map_or((core::ptr::null(), 0), |schema| unsafe { schema.words() });
        Self {
            packed_id,
            _fill: [0; STATE_FILL],
            schema_start,
            schema_len,
            _spare: 0,
        }
    }

    /// The schema as the payload lent over it, read where its words lie: one piece, or the chain
    /// of the pieces a marshal lends it in; none for an encoding that carries none.
    pub(crate) fn schema(&self) -> Option<&ByteBuf> {
        // SAFETY: a non-null start is a lent payload's words, its block word zero (`Self::lent`,
        // `Self::lent_over`, and the held encoding's own room), whose bytes outlive the state.
        (!self.schema_start.is_null()).then(|| unsafe { ByteBuf::at_words(self.schema_words()) })
    }

    /// The words of the payload lent over the schema, from the start on, by a pointer of the whole
    /// state: the payload read there spans the next two words too, which a pointer of the start's
    /// field alone may not read.
    fn schema_words(&self) -> *const *const u8 {
        core::ptr::from_ref(self)
            .wrapping_byte_add(core::mem::offset_of!(Self, schema_start))
            .cast()
    }

    /// Whether its schema is lent in pieces, which a reader of one slice copies into its frame
    /// ([`read_encoding`]) or refuses.
    pub(crate) fn schema_in_pieces(&self) -> bool {
        crate::bytes::LENDS_PIECES
            && self
                .schema()
                .is_some_and(|schema| schema.lent_flat().is_none())
    }

    /// The encoding as its readers see it, its schema where it lies in one slice. A schema lent in
    /// pieces reads as none here: its readers take it by [`Self::schema`] or copied
    /// ([`read_encoding`]).
    pub(crate) fn view(&self) -> EncodingRef<'_> {
        let schema = if crate::bytes::LENDS_PIECES {
            self.schema().and_then(ByteBuf::lent_flat)
        } else if self.schema_start.is_null() {
            None
        } else {
            // SAFETY: a non-null start reads `schema_len` bytes that outlive the state: its
            // lender's (`Self::lent`).
            Some(unsafe { core::slice::from_raw_parts(self.schema_start, self.schema_len) })
        };
        EncodingRef {
            packed_id: self.packed_id,
            schema,
        }
    }
}

/// An encoding a program holds (`z_owned_encoding_t`), in a slot of the pool of encodings
/// (`HELD_ENCODINGS`): its state first, which the handle points at, and the room of its schema,
/// [`MAX_ENCODING_SCHEMA_BYTES`](wz_session_core::caps::MAX_ENCODING_SCHEMA_BYTES) bytes, which
/// the state reads. The slot never moves while the encoding lives, so the state's read of its own
/// room stays valid, as zenoh-pico's encoding holds its schema in a string of its own.
#[repr(C)]
pub(crate) struct HeldEncoding {
    state: EncodingState,
    kept: BoundedEncoding,
}

impl HeldEncoding {
    /// The encoding, read where it lies in its slot.
    pub(crate) fn view(&self) -> EncodingRef<'_> {
        self.kept.view()
    }

    /// `encoding` kept in a slot of the pool of encodings; `None` when its schema is longer than
    /// the room a slot has or the pool has no slot free, which every door that makes one answers
    /// with `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, as zenoh-pico answers a schema its heap cannot copy.
    fn place(encoding: EncodingRef<'_>) -> Option<*mut HeldEncoding> {
        let slot = Slot::<HeldEncoding>::take(Kind::Encoding)?;
        // SAFETY: `write_at` writes both fields of the slot it is handed when it keeps the
        // encoding, and nothing when it refuses it, which gives the slot back.
        unsafe { slot.try_fill_in_place(|at| Self::write_at(at, encoding)) }.ok()
    }

    /// Keep `encoding` in the room at `at`, written there rather than made on the stack and moved
    /// in, and write the state that reads it there. Refused with nothing written when the schema is
    /// longer than the room, so a held encoding keeps the one it had.
    ///
    /// One body out of line for the encoding placed and the schema set, so that neither holds a
    /// copy of the write of the room.
    ///
    /// # Safety
    /// `at` is the place of a `HeldEncoding`, holding one or none, that does not move while it is
    /// held and that nothing else reads while this runs.
    #[inline(never)]
    unsafe fn write_at(at: *mut HeldEncoding, encoding: EncodingRef<'_>) -> Result<(), NoRoom> {
        // A schema past the room is refused before the room is borrowed: a unique borrow of it ends
        // the state's read of the schema it holds, which a refused set leaves as it was.
        let bound = wz_session_core::bounded::room::<
            { wz_session_core::caps::MAX_ENCODING_SCHEMA_BYTES },
        >();
        if encoding.schema.is_some_and(|schema| schema.len() > bound) {
            return Err(NoRoom);
        }
        // SAFETY: the caller's; a kept encoding has no drop, so its room is written over whatever
        // it held, and is left holding a whole one.
        let room = &mut *core::ptr::addr_of_mut!((*at).kept)
            .cast::<core::mem::MaybeUninit<BoundedEncoding>>();
        BoundedEncoding::write_into(room, encoding).map_err(|_| NoRoom)?;
        Self::read_own_room(at);
        Ok(())
    }

    /// Point the state at `at` at the room beside it, as it now holds.
    ///
    /// # Safety
    /// `at` is a `HeldEncoding` whose room is written, at a place that does not move while it is
    /// held.
    unsafe fn read_own_room(at: *mut HeldEncoding) {
        let view = (*at).kept.view();
        // SAFETY: the caller's: the room lies in the same slot as the state and outlives it.
        core::ptr::addr_of_mut!((*at).state)
            .write(EncodingState::lent(view.packed_id, view.schema));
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

impl core::fmt::Debug for HeldEncoding {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(&self.view(), f)
    }
}

/// The bit of a handle word that makes it a well-known constant's mark rather than the address of
/// a state: no state lies at an odd address. The rest of a mark is the constant's wire word, whose
/// schema bit is clear, so a constant is read from its handle word alone and nothing it holds is an
/// address, as zenoh-pico's constants are values in its read-only data.
const MARK: usize = 1;

/// The mark of the well-known encoding of no schema whose wire word is `packed_id`.
const fn mark_of(packed_id: u32) -> usize {
    packed_id as usize | MARK
}

/// Whether the handle word `handle` is a well-known constant's mark, which no slot holds and
/// nothing lets go.
fn is_mark(handle: *mut c_void) -> bool {
    handle.addr() & MARK != 0
}

/// The mark of the well-known constant `encoding` is, for an encoding of no schema whose id the
/// table names: such an encoding is its constant and takes no slot, as zenoh-pico's encoding of no
/// schema allocates nothing.
fn constant_mark(encoding: EncodingRef<'_>) -> Option<*mut c_void> {
    if encoding.schema.is_some() || encoding.packed_id & 1 != 0 {
        return None;
    }
    let id = usize::try_from(encoding.packed_id >> 1).ok()?;
    (id < ENCODING_ID_TO_STR.len())
        .then(|| core::ptr::without_provenance_mut(mark_of(encoding.packed_id)))
}

/// What a handle word that is not null holds.
#[derive(Clone, Copy)]
pub(crate) enum HandleWord<'a> {
    /// A well-known constant, by its wire word.
    Constant(u32),
    /// The state an encoding is read from: one of the pool's, or the one a marshal holds.
    State(&'a EncodingState),
}

impl<'a> HandleWord<'a> {
    /// The encoding the word reads as.
    pub(crate) fn view(self) -> EncodingRef<'a> {
        match self {
            Self::Constant(packed_id) => EncodingRef {
                packed_id,
                schema: None,
            },
            Self::State(state) => state.view(),
        }
    }

    /// The schema as the payload lent over it ([`EncodingState::schema`]); none for a constant.
    pub(crate) fn schema(self) -> Option<&'a ByteBuf> {
        match self {
            Self::Constant(_) => None,
            Self::State(state) => state.schema(),
        }
    }

    /// Whether its schema is lent in pieces ([`EncodingState::schema_in_pieces`]); a constant
    /// carries none.
    pub(crate) fn schema_in_pieces(self) -> bool {
        match self {
            Self::Constant(_) => false,
            Self::State(state) => state.schema_in_pieces(),
        }
    }
}

/// What the handle word `handle` holds; `None` for the null encoding.
///
/// # Safety
/// `handle` is null, a constant's mark, or the address of a state that lives for `'a`.
unsafe fn held_by<'a>(handle: *mut c_void) -> Option<HandleWord<'a>> {
    if is_mark(handle) {
        // A mark is a wire word with the mark's bit set, made of a `u32` (`mark_of`).
        return Some(HandleWord::Constant((handle.addr() & !MARK) as u32));
    }
    // SAFETY: the caller's: not a mark, so null or the address of a live state.
    unsafe { handle.cast::<EncodingState>().as_ref() }.map(HandleWord::State)
}

/// An encoding a program moved into a call, held for as long as its holder holds it: its
/// constant's wire word, or an encoding of the pool, which is let go with it.
#[derive(Debug)]
pub(crate) enum OwnedEncoding {
    /// A well-known encoding of no schema, which takes no slot, by its wire word.
    Constant(u32),
    /// An encoding of the pool of encodings.
    Held(Placed<HeldEncoding>),
}

/// A state shown by what it reads.
impl core::fmt::Debug for EncodingState {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(&self.view(), f)
    }
}

// SAFETY: an owned encoding is a constant's state, which nothing writes, or an encoding of the pool
// this value alone holds and reads, whose slot is given back under the port's lock from whichever
// thread lets it go, as every object of the pools is; it is shared and sent as the bytes it reads.
unsafe impl Send for OwnedEncoding {}
unsafe impl Sync for OwnedEncoding {}

impl OwnedEncoding {
    /// The encoding, read where it lies.
    pub(crate) fn view(&self) -> EncodingRef<'_> {
        match self {
            Self::Constant(packed_id) => EncodingRef {
                packed_id: *packed_id,
                schema: None,
            },
            Self::Held(held) => held.view(),
        }
    }
}

/// `encoding` held by value: its constant when it has one, else kept in a slot of the pool of
/// encodings, as a publisher keeps the encoding it was declared with. `None` when the schema is
/// longer than the room a slot has or the pool has no slot free. A get's test holds its encoding
/// through it; a program's publisher takes the one its options move in, and nothing keeps a
/// second copy of it.
#[cfg(all(test, feature = "query"))]
pub(crate) fn hold(encoding: EncodingRef<'_>) -> Option<OwnedEncoding> {
    if constant_mark(encoding).is_some() {
        return Some(OwnedEncoding::Constant(encoding.packed_id));
    }
    let held = HeldEncoding::place(encoding)?;
    // SAFETY: an encoding just placed, which nothing else holds.
    unsafe { Placed::from_raw(held) }.map(OwnedEncoding::Held)
}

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

impl z_owned_encoding_t {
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
}

/// # Safety
/// `h` must be a live handle [`store_encoding`] made.
unsafe fn free_encoding(h: *mut c_void) {
    // A constant's mark is no slot's and is never let go.
    if is_mark(h) {
        return;
    }
    crate::object_slot::release(h.cast::<HeldEncoding>());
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
/// (`_z_encoding_check`). An id the table does not name has no constant to be held by, and only a
/// received message carries one, so such an encoding reads as null once dropped.
///
/// Dropping it again changes nothing: a constant is no slot's, and its id is kept again.
///
/// # Safety
/// `this_` must be null or a moved owned encoding.
#[no_mangle]
pub unsafe extern "C" fn z_encoding_drop(this_: *mut z_moved_encoding_t) {
    crate::abi::owned_row!(drop z_owned_encoding_t, z_encoding_drop, live live_for_rows);
    let owned = this_.cast::<z_owned_encoding_t>();
    // The id is read before the drop gives back the slot that holds it.
    let kept = encoding_view(owned.cast::<z_loaned_encoding_t>())
        .and_then(|view| constant_after_drop(view.packed_id));
    crate::abi::obj_drop(this_.cast(), <z_owned_encoding_t>::facts());
    if let Some(mark) = kept {
        (*owned).handle = mark;
    }
}

/// Write a live encoding into the zeroed block at `block`, for the test of the one rule after a
/// move (`crate::owned_rows`): a well-known constant, whose id the drop reads before it lets the
/// encoding go, and which no drop gives back to a pool.
///
/// # Safety
/// `block` is a zeroed owned encoding.
#[cfg(test)]
unsafe fn live_for_rows(block: *mut u8) {
    let last = u32::try_from(ENCODING_ID_TO_STR.len() - 1).expect("the table's ids fit");
    (*block.cast::<z_owned_encoding_t>()).handle = constant_mark(EncodingRef {
        packed_id: last << 1,
        schema: None,
    })
    .expect("the table's last id is a constant");
}

/// The well-known constant a dropped encoding of wire word `packed_id` is left as: its id's, with
/// no schema; none for the default id, which zenoh-pico's dropped encoding reads as unset, and none
/// for an id the table does not name.
fn constant_after_drop(packed_id: u32) -> Option<*mut c_void> {
    let id = packed_id >> 1;
    if id == u32::from(ENCODING_ID_DEFAULT) {
        return None;
    }
    constant_mark(EncodingRef {
        packed_id: id << 1,
        schema: None,
    })
}

/// Hand `encoding` to `dst`, which the caller left null: its constant when it has one, else kept
/// in a slot of the pool of encodings. `Z_OK`, or `_Z_ERR_SYSTEM_OUT_OF_MEMORY` with `dst` still
/// null when the schema is longer than the room or the pool has no slot free.
///
/// One body out of line: every door that hands an encoding back stores it this way, and each copy
/// inlined held its own placing of the schema.
///
/// # Safety
/// `dst` is valid and writable.
#[inline(never)]
pub(crate) unsafe fn store_encoding(
    dst: *mut z_owned_encoding_t,
    encoding: EncodingRef<'_>,
) -> ZResult {
    let handle = match constant_mark(encoding) {
        Some(mark) => mark,
        None => match HeldEncoding::place(encoding) {
            Some(held) => held.cast(),
            None => return Z_ERR_SYSTEM_OUT_OF_MEMORY,
        },
    };
    *dst = z_owned_encoding_t {
        handle,
        _pad: [core::ptr::null_mut(); 4],
    };
    Z_OK
}

/// Read the encoding behind a loaned encoding, where its state keeps it.
pub(crate) unsafe fn encoding_view<'a>(ptr: *const z_loaned_encoding_t) -> Option<EncodingRef<'a>> {
    encoding_held(ptr).map(HandleWord::view)
}

/// What a loaned encoding's handle holds, for a reader of its schema as a payload
/// ([`HandleWord::schema`]); `None` for a null loan or the null encoding.
pub(crate) unsafe fn encoding_held<'a>(ptr: *const z_loaned_encoding_t) -> Option<HandleWord<'a>> {
    if ptr.is_null() {
        return None;
    }
    held_by((*ptr).handle)
}

/// The room a schema lent in pieces is copied into to be read in one slice: the longest schema a
/// message carries, its length the protocol's `u8`. Every schema a session stores in pieces was
/// carried by one: a held sample's was received, and a cached reply's was kept only once its put
/// was sent, which refuses a longer one. So the copy is never cut short and refused nothing.
pub(crate) const SCHEMA_ROOM: usize = u8::MAX as usize;

/// A frame's room for [`read_encoding`]'s copy of a schema.
pub(crate) type SchemaRoom = core::mem::MaybeUninit<[u8; SCHEMA_ROOM]>;

/// The encoding behind a loaned encoding, `None` for a null loan, with its schema in one slice:
/// where it lies in one, and copied into `room` where a held sample's or a cached reply's marshal
/// lends it in pieces, the one copy a reader of its bytes makes, in its own call, in its own frame.
// Out of line where a schema can be lent in pieces: the rendering, the clone and the publisher's
// metadata read through this one body. Where none can, the read is the view's.
#[cfg_attr(feature = "advanced", inline(never))]
pub(crate) unsafe fn read_encoding<'a>(
    ptr: *const z_loaned_encoding_t,
    room: &'a mut SchemaRoom,
) -> Option<EncodingRef<'a>> {
    let held = encoding_held(ptr)?;
    let view = held.view();
    let schema = match held.schema() {
        Some(schema) if held.schema_in_pieces() => {
            debug_assert!(schema.len() <= SCHEMA_ROOM, "a schema a message carries");
            let at = room.as_mut_ptr().cast::<u8>();
            // SAFETY: the room is the caller's frame's, `SCHEMA_ROOM` bytes apart from the
            // schema's, and `copy_to` wrote the bytes it counts at its start.
            Some(unsafe { core::slice::from_raw_parts(at, schema.copy_to(0, at, SCHEMA_ROOM)) })
        }
        _ => view.schema,
    };
    Some(EncodingRef {
        packed_id: view.packed_id,
        schema,
    })
}

/// Consume a moved encoding, handing back the encoding itself and nulling the source so the
/// caller's value cannot be released twice: a put sends it from its own slot, and a publisher keeps
/// it, with nothing copied.
///
/// The moved pointer is typed `*mut c_void` at the call sites that receive it
/// inside an options struct, so this takes the concrete type and the callers
/// cast — keeping the unsafe cast at ONE place rather than at each option
/// struct that carries an encoding slot.
pub(crate) unsafe fn take_moved_encoding(moved: *mut c_void) -> Option<OwnedEncoding> {
    if moved.is_null() {
        return None;
    }
    let slot = moved as *mut *mut c_void;
    let handle = *slot;
    *slot = core::ptr::null_mut();
    // SAFETY: a moved encoding's handle is null or one `store_encoding` made, which the move hands
    // over: a constant's mark, or an encoding of the pool.
    match held_by(handle)? {
        HandleWord::Constant(packed_id) => Some(OwnedEncoding::Constant(packed_id)),
        HandleWord::State(_) => {
            Placed::from_raw(handle.cast::<HeldEncoding>()).map(OwnedEncoding::Held)
        }
    }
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
/// `z_encoding_from_substr`): the one split of an `id;schema` text and its keeping.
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
        *encoding = z_owned_encoding_t::null_value();
        if s.is_null() {
            return Z_OK;
        }
        // pico stores the bytes it is handed, UTF-8 or not, and so does this.
        let bytes = core::slice::from_raw_parts(s.cast::<u8>(), len);
        store_encoding(
            encoding,
            wz_session_core::encoding_hint::ref_from_bytes(bytes),
        )
    })
}

/// Render an encoding as `id;schema` (pico `z_encoding_to_string`).
///
/// A NULL / spent encoding renders as the DEFAULT id's string rather than as an
/// empty one: pico's loaned encoding is never null in a program that got here
/// through `z_sample_encoding`, and reporting `zenoh/bytes` is what a
/// default-constructed encoding means.
#[no_mangle]
pub unsafe extern "C" fn z_encoding_to_string(
    encoding: *const z_loaned_encoding_t,
    string: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        if string.is_null() {
            return Z_ERR_NULL;
        }
        // A schema lent in pieces is copied into this frame for the rendering, and the memory
        // having no room for the rendering is pico's out of memory, the string left null.
        let mut room = SchemaRoom::uninit();
        // The null encoding is rendered as the default it reads as, through the one rendering.
        let (packed_id, schema) = match read_encoding(encoding, &mut room) {
            Some(view) => (view.packed_id, view.schema),
            None => (u32::from(ENCODING_ID_DEFAULT) << 1, None),
        };
        let parts = wz_session_core::encoding_hint::rendered_parts(packed_id, schema);
        crate::bytes::store_joined_string(string, &parts)
    })
}

/// Whether two encodings are the same id AND the same schema (pico
/// `z_encoding_equals`).
#[no_mangle]
pub unsafe extern "C" fn z_encoding_equals(
    left: *const z_loaned_encoding_t,
    right: *const z_loaned_encoding_t,
) -> bool {
    // A schema lent in pieces is copied into this frame to be compared, each side's into a room of
    // its own, through the one read of the encoding's readers.
    let (mut mine, mut theirs) = (SchemaRoom::uninit(), SchemaRoom::uninit());
    read_encoding(left, &mut mine) == read_encoding(right, &mut theirs)
}

/// Replace an encoding's schema from a NUL-terminated string (pico
/// `z_encoding_set_schema_from_str`).
#[no_mangle]
pub unsafe extern "C" fn z_encoding_set_schema_from_str(
    encoding: *mut z_loaned_encoding_t,
    schema: *const c_char,
) -> ZResult {
    let len = crate::abi::c_str_len(schema);
    z_encoding_set_schema_from_substr(encoding, schema, len)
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
        let bytes: &[u8] = if schema.is_null() || len == 0 {
            &[]
        } else {
            core::slice::from_raw_parts(schema.cast::<u8>(), len)
        };
        // A loan a program may write through is its owned encoding itself (`z_encoding_loan_mut`
        // reinterprets the owned struct), so the handle it holds is the owned encoding's.
        let current = held_by((*encoding).handle);
        // The encoding the set makes, whichever holds it: the id it had, the null encoding read as
        // the default, with the schema flag following the bytes; empty bytes take the schema away.
        let packed_id = current.map_or(u32::from(ENCODING_ID_DEFAULT) << 1, |held| {
            held.view().packed_id
        });
        let has_schema = !bytes.is_empty();
        let set = EncodingRef {
            packed_id: with_schema_flag(packed_id, has_schema),
            schema: has_schema.then_some(bytes),
        };
        if let Some(HandleWord::State(_)) = current {
            // An encoding of the pool: its state is the first field of its held encoding, which the
            // handle uniquely owns, and the schema is written into its own room. The place is the
            // handle word's, not the state's read: a pointer made of that shared read reaches the
            // state alone, and only to read it.
            let held = (*encoding).handle.cast::<HeldEncoding>();
            return match HeldEncoding::write_at(held, set) {
                Ok(()) => Z_OK,
                Err(no_room) => no_room.code(),
            };
        }
        // A constant, or the null encoding pico reads as the default (its setter writes a schema
        // into one), takes the schema into an encoding of its own, written over the loan's handle;
        // the constant it read is no slot's and nothing lets it go.
        let mut owned = z_owned_encoding_t::null_value();
        let code = store_encoding(&mut owned, set);
        if code == Z_OK {
            (*encoding).handle = owned.handle;
        }
        code
    })
}

// --- the well-known constants ----------------------------------------------

/// The words of a loaned encoding: its handle and the four the C side never reads.
const LOANED_WORDS: usize = 5;

/// Each well-known constant's loaned view, at the index of its wire id: its handle is the
/// constant's mark, and the four words after it, which the C side never reads, are the marks
/// after it, the table running on past the last constant's by four words of zero so that every
/// view lies whole in it. It holds no address, so it is read-only data with no relocation, as
/// zenoh-pico's table of constant encodings is; an owned encoding of a constant holds the mark too.
static MARKS: [usize; ENCODING_ID_TO_STR.len() + LOANED_WORDS - 1] = {
    let mut marks = [0; ENCODING_ID_TO_STR.len() + LOANED_WORDS - 1];
    let mut rest: &mut [usize] = &mut marks;
    let mut id: u32 = 0;
    while let [word, tail @ ..] = rest {
        if (id as usize) < ENCODING_ID_TO_STR.len() {
            // The wire word is `(id << 1) | has_schema`, and a constant never carries a schema.
            *word = mark_of(id << 1);
        }
        rest = tail;
        id += 1;
    }
    marks
};

/// The loaned view of the well-known constant of wire id `id`, which lives for the whole program:
/// a view of an id the id table names lies whole in [`MARKS`], and only those are listed, so the
/// address is taken with no bound to test.
fn loaned_constant(id: usize) -> *const z_loaned_encoding_t {
    MARKS.as_ptr().wrapping_add(id).cast()
}

/// Emit the well-known encodings of pico's `ENCODING_CONSTANT_MACRO` entries
/// (`vendor/zenoh-pico/src/api/encoding.c` @ `#define ENCODING_CONSTANT_MACRO(_cname, _fname, _id)`):
/// one exported accessor per entry that hands back the address of its view in [`MARKS`]. Each
/// accessor is then an address and a return.
///
/// The (name -> id) pairing is the only transcribed fact, and it is adjudicated against upstream's
/// COMPILED library by
/// `tests/pico_pure_function_oracle.rs::encoding_constants_agree_with_the_real_pico_library`,
/// which walks every accessor in both implementations and compares the rendered string. The MIME
/// string is not repeated here: it lives once in
/// [`wz_codecs::encoding_ids::ENCODING_ID_TO_STR`], indexed by the same id, so
/// `z_encoding_to_string` on a constant renders through the table the wire codec uses. An entry out
/// of its id's place, or past the table, is refused when the library is compiled.
macro_rules! encoding_constants {
    ($(($fname:ident, $id:expr)),* $(,)?) => {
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

        $(
            /// A well-known encoding constant (pico `ENCODING_CONSTANT_MACRO`).
            ///
            /// The returned pointer is valid for the whole program: it points at a
            /// `'static`, so a caller may hold it past any session, and there is
            /// nothing to release.
            #[no_mangle]
            pub extern "C" fn $fname() -> *const z_loaned_encoding_t {
                loaned_constant($id)
            }
        )*
    };
}

encoding_constants! {
    (z_encoding_zenoh_bytes, 0),
    (z_encoding_zenoh_string, 1),
    (z_encoding_zenoh_serialized, 2),
    (z_encoding_application_octet_stream, 3),
    (z_encoding_text_plain, 4),
    (z_encoding_application_json, 5),
    (z_encoding_text_json, 6),
    (z_encoding_application_cdr, 7),
    (z_encoding_application_cbor, 8),
    (z_encoding_application_yaml, 9),
    (z_encoding_text_yaml, 10),
    (z_encoding_text_json5, 11),
    (z_encoding_application_python_serialized_object, 12),
    (z_encoding_application_protobuf, 13),
    (z_encoding_application_java_serialized_object, 14),
    (z_encoding_application_openmetrics_text, 15),
    (z_encoding_image_png, 16),
    (z_encoding_image_jpeg, 17),
    (z_encoding_image_gif, 18),
    (z_encoding_image_bmp, 19),
    (z_encoding_image_webp, 20),
    (z_encoding_application_xml, 21),
    (z_encoding_application_x_www_form_urlencoded, 22),
    (z_encoding_text_html, 23),
    (z_encoding_text_xml, 24),
    (z_encoding_text_css, 25),
    (z_encoding_text_javascript, 26),
    (z_encoding_text_markdown, 27),
    (z_encoding_text_csv, 28),
    (z_encoding_application_sql, 29),
    (z_encoding_application_coap_payload, 30),
    (z_encoding_application_json_patch_json, 31),
    (z_encoding_application_json_seq, 32),
    (z_encoding_application_jsonpath, 33),
    (z_encoding_application_jwt, 34),
    (z_encoding_application_mp4, 35),
    (z_encoding_application_soap_xml, 36),
    (z_encoding_application_yang, 37),
    (z_encoding_audio_aac, 38),
    (z_encoding_audio_flac, 39),
    (z_encoding_audio_mp4, 40),
    (z_encoding_audio_ogg, 41),
    (z_encoding_audio_vorbis, 42),
    (z_encoding_video_h261, 43),
    (z_encoding_video_h263, 44),
    (z_encoding_video_h264, 45),
    (z_encoding_video_h265, 46),
    (z_encoding_video_h266, 47),
    (z_encoding_video_mp4, 48),
    (z_encoding_video_ogg, 49),
    (z_encoding_video_raw, 50),
    (z_encoding_video_vp8, 51),
    (z_encoding_video_vp9, 52),
}

/// The encoding a default-constructed value means (pico
/// `z_encoding_loan_default`, `src/api/encoding.c:266`) — literally upstream's
/// own body, `zenoh/bytes`.
#[no_mangle]
pub extern "C" fn z_encoding_loan_default() -> *const z_loaned_encoding_t {
    z_encoding_zenoh_bytes()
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
        if dst.is_null() {
            return Z_ERR_NULL;
        }
        *dst = z_owned_encoding_t::null_value();
        // A schema lent in pieces is copied into this frame on its way into the clone's room.
        let mut room = SchemaRoom::uninit();
        match read_encoding(this_, &mut room) {
            Some(view) => store_encoding(dst, view),
            // A null / spent source clones to a null destination, which is the
            // shape `z_internal_encoding_check` reports as absent. Upstream
            // copies an empty encoding here rather than failing.
            None => Z_OK,
        }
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
    guarded(|| {
        if dst.is_null() || src.is_null() {
            return Z_ERR_NULL;
        }
        *dst = z_owned_encoding_t {
            handle: (*src).handle,
            _pad: (*src)._pad,
        };
        (*src).handle = core::ptr::null_mut();
        (*src)._pad = [core::ptr::null_mut(); 4];
        Z_OK
    })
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
    /// Turned red by `constant_after_drop` returning none, or by the drop leaving the handle null.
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
            assert!(is_mark(owned.handle));
            assert!(owned._pad.iter().all(|p| p.is_null()));
        }
    }

    /// A dropped encoding of the default id reads as unset, as zenoh-pico's check of id 0 with no
    /// schema does. Turned red by `constant_after_drop` keeping the default id's constant.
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

    /// An id the table does not name has no constant to be kept by, so the dropped encoding
    /// reads as null. Turned red by `constant_after_drop` indexing past the table.
    #[test]
    fn a_dropped_encoding_of_an_id_outside_the_table_reads_as_null() {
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
            assert!(z_internal_encoding_check(&owned));
            z_encoding_drop(z_encoding_move(&mut owned));
            assert!(!z_internal_encoding_check(&owned));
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

    /// The schema's slot is given back by the drop that keeps the id: more encodings with a
    /// schema are made and dropped than the pool holds at once. Turned red by a drop that leaves
    /// the slot held.
    #[test]
    fn a_drop_that_keeps_the_id_gives_back_the_slot() {
        // SAFETY: a live local and a NUL-terminated string, each round.
        unsafe {
            for _ in 0..1000 {
                let mut owned = z_owned_encoding_t::null_value();
                assert_eq!(
                    z_encoding_from_str(&mut owned, c"text/plain;utf8".as_ptr()),
                    Z_OK
                );
                assert!(!is_mark(owned.handle));
                z_encoding_drop(z_encoding_move(&mut owned));
                assert!(is_mark(owned.handle));
            }
        }
    }

    /// `take_from_loaned` moves the handle and EMPTIES the source, including
    /// the fourth pad slot the shared macro would have left behind.
    #[test]
    fn take_from_loaned_empties_all_four_pad_slots() {
        let mut src = z_owned_encoding_t::null_value();
        let mut dst = z_owned_encoding_t::null_value();
        // SAFETY: live locals.
        unsafe {
            assert_eq!(
                store_encoding(&mut src, parsed("text/plain;utf8").view()),
                Z_OK
            );
            // Dirty every pad slot so an under-wide clear is visible.
            src._pad = [core::ptr::dangling_mut::<c_void>(); 4];
            let loaned = z_encoding_loan_mut(&mut src);
            assert_eq!(z_encoding_take_from_loaned(&mut dst, loaned), Z_OK);
            assert!(!z_internal_encoding_check(&src), "source emptied");
            assert!(src._pad.iter().all(|p| p.is_null()), "all four pad slots");
            assert_eq!(
                encoding_view(z_encoding_loan(&dst)).expect("moved").schema,
                Some(&b"utf8"[..])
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

    /// The longest schema a message carries, lent in pieces as a held sample's or a cached reply's
    /// is, is read whole in the reader's room and compared from it: equal to the same bytes
    /// in one slice, unequal to bytes that differ in the last of them. Turned red by a room shorter
    /// than `SCHEMA_ROOM`'s bound, or a reader that takes a schema in pieces as none.
    #[test]
    fn the_longest_schema_in_pieces_is_read_whole_in_the_readers_room() {
        let bytes: Vec<u8> = b"abcdefghijklmnopqrstuvwxyz"
            .iter()
            .cycle()
            .take(SCHEMA_ROOM)
            .copied()
            .collect();
        let mut span = vec![0u8; 2048];
        let chain =
            wz_session_core::byte_run::laid_in_chunks(&mut span, 16, &bytes).expect("a chain");
        let run = chain.run();
        // SAFETY: the run outlives the payload lent over it, and the states over it.
        let schema = unsafe { ByteBuf::lent_run(&run) };
        assert!(schema.pieces() > 1, "CONTROL: it lies in several chunks");
        // SAFETY: as above.
        let state = unsafe { EncodingState::lent_over((4 << 1) | 1, Some(&schema)) };
        assert!(
            state.schema_in_pieces(),
            "CONTROL: the schema is lent in pieces"
        );
        let loaned = |state: &EncodingState| z_loaned_encoding_t {
            handle: core::ptr::from_ref(state).cast_mut().cast(),
            _pad: [core::ptr::null_mut(); 4],
        };
        let in_pieces = loaned(&state);
        let mut room = SchemaRoom::uninit();
        // SAFETY: the loan names a live state.
        let read = unsafe { read_encoding(&in_pieces, &mut room) }.expect("an encoding");
        assert_eq!(read.packed_id, (4 << 1) | 1);
        assert_eq!(
            read.schema,
            Some(bytes.as_slice()),
            "the whole schema, in the room"
        );

        // SAFETY: the states are dropped before the bytes they borrow.
        let whole = unsafe { EncodingState::lent((4 << 1) | 1, Some(bytes.as_slice())) };
        let mut other = bytes.clone();
        if let Some(last) = other.last_mut() {
            *last = b'#';
        }
        // SAFETY: as above.
        let differs = unsafe { EncodingState::lent((4 << 1) | 1, Some(other.as_slice())) };
        let (whole, differs) = (loaned(&whole), loaned(&differs));
        // SAFETY: each loan names a live state.
        unsafe {
            assert!(z_encoding_equals(&in_pieces, &whole));
            assert!(!z_encoding_equals(&in_pieces, &differs));
        }
    }

    /// A well-known constant's loan, whose handle is a mark and no state, reads through every reader
    /// of a schema as its id with none: no payload, no pieces, nothing copied into the room, the
    /// text of its id, a clone that is its mark again, equal to an encoding made of the same text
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
            let held = encoding_held(constant).expect("a constant is never absent");
            assert!(matches!(held, HandleWord::Constant(packed) if packed == 4 << 1));
            assert!(held.schema().is_none());
            assert!(!held.schema_in_pieces());
            let mut room = SchemaRoom::uninit();
            let read = read_encoding(constant, &mut room).expect("an encoding");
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
            assert!(encoding_held(core::ptr::null()).is_none());
            assert!(read_encoding(core::ptr::null(), &mut room).is_none());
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
    /// four words, its spare word zero.
    #[test]
    fn a_states_schema_is_one_start_and_length_whoever_holds_it() {
        // SAFETY: a state of no schema borrows nothing.
        let bare = unsafe { EncodingState::lent(4 << 1, None) };
        assert_eq!(bare.view().schema, None);
        assert_eq!(bare._spare, 0);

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

    /// An owned encoding reads its schema from the room of its own slot, and a schema set on it is
    /// written into that room; an empty one takes the schema and its flag away.
    #[test]
    fn an_owned_encoding_reads_and_sets_its_schema_in_its_own_room() {
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: live locals.
        unsafe {
            assert_eq!(
                z_encoding_from_str(&mut owned, c"text/plain;utf8".as_ptr()),
                Z_OK
            );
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
    /// constant for keeps its number through every set, the schema flag following the bytes, in a
    /// slot of its own. Turned red by a set that reads the id from the table, keeps the schema it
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
            assert!(!is_mark(owned.handle), "no constant names the id");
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
    fn each_constant_is_its_mark_at_the_index_of_its_id() {
        for id in 0..ENCODING_ID_TO_STR.len() {
            let view = loaned_constant(id);
            // SAFETY: a `'static` view this module minted.
            let handle = unsafe { (*view).handle };
            assert!(is_mark(handle), "the view at an id holds a mark");
            assert_eq!(handle.addr(), (id << 1) | MARK);
            // SAFETY: as above.
            let read = unsafe { encoding_view(view) }.expect("a constant is never absent");
            assert_eq!(read.packed_id, (id as u32) << 1);
            assert_eq!(read.schema, None);
        }
        assert_eq!(MARKS.len(), ENCODING_ID_TO_STR.len() + LOANED_WORDS - 1);
        assert!(MARKS[ENCODING_ID_TO_STR.len()..].iter().all(|w| *w == 0));
        assert_eq!(z_encoding_zenoh_bytes(), MARKS.as_ptr().cast());
        assert_eq!(z_encoding_text_plain(), MARKS[4..].as_ptr().cast());
        assert_eq!(z_encoding_video_vp9(), MARKS[52..].as_ptr().cast());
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
        // SAFETY: the address of a live state.
        assert!(matches!(unsafe { held_by(at) }, Some(HandleWord::State(_))));
        // SAFETY: a `'static` view this module minted.
        let constant = unsafe { (*z_encoding_text_plain()).handle };
        assert_eq!(constant_mark(lookalike.view()), Some(constant));
        // SAFETY: null is the null encoding.
        assert!(unsafe { held_by(core::ptr::null_mut()) }.is_none());
    }

    /// A moved encoding of a constant is taken as its wire word and one of the pool as its slot,
    /// each read as the encoding it held. Turned red by a mark read as an address, or a pooled
    /// encoding read as a constant.
    #[test]
    fn a_moved_constant_is_taken_as_its_id_and_a_pooled_one_as_its_slot() {
        let mut constant = z_owned_encoding_t::null_value();
        let mut pooled = z_owned_encoding_t::null_value();
        // SAFETY: live locals and NUL-terminated strings; each move is taken once.
        unsafe {
            assert_eq!(
                z_encoding_from_str(&mut constant, c"text/plain".as_ptr()),
                Z_OK
            );
            assert_eq!(
                z_encoding_from_str(&mut pooled, c"text/plain;utf8".as_ptr()),
                Z_OK
            );
            let taken =
                take_moved_encoding(z_encoding_move(&mut constant).cast()).expect("a constant");
            assert!(matches!(taken, OwnedEncoding::Constant(id) if id == 4 << 1));
            assert!(constant.handle.is_null(), "the move empties its source");
            let held = take_moved_encoding(z_encoding_move(&mut pooled).cast()).expect("pooled");
            assert!(matches!(held, OwnedEncoding::Held(_)));
            assert_eq!(
                held.view(),
                EncodingRef {
                    packed_id: (4 << 1) | 1,
                    schema: Some(&b"utf8"[..])
                }
            );
            assert!(take_moved_encoding(core::ptr::null_mut()).is_none());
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

    /// An owned encoding lies in a slot of the pool of encodings, not on the heap, in a library
    /// with the process pools.
    #[test]
    fn an_owned_encoding_lies_in_the_pool_of_encodings() {
        let mut owned = z_owned_encoding_t::null_value();
        // SAFETY: a live local.
        unsafe {
            assert_eq!(
                z_encoding_from_str(&mut owned, c"text/plain;utf8".as_ptr()),
                Z_OK
            );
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

    /// The null encoding renders as the default it reads as, and a null string to write into is
    /// refused. Turned red by a null encoding rendered as anything but `zenoh/bytes`.
    #[test]
    fn a_null_encoding_renders_as_the_default() {
        // SAFETY: a null encoding and a string of this test's own, let go of before it ends.
        unsafe {
            let mut out = z_owned_string_t::null_value();
            assert_eq!(z_encoding_to_string(core::ptr::null(), &mut out), Z_OK);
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
                z_encoding_to_string(core::ptr::null(), core::ptr::null_mut()),
                Z_ERR_NULL
            );
        }
    }
}
