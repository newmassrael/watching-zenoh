// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a live publisher's settings have it send that its handle's word has no bits for
//! (`crate::write_filter::WriteFilter`): the retry of its writes for links with no room
//! (`publish-retry`), and the metadata of the writes that state none, an encoding, an attachment
//! and a source (`crate::publisher_metadata`, `publisher-metadata`). It lies in bytes the publisher's filter's row keeps
//! (`wz_session_core::session_tables::SessionTables::keep_filter_room`), taken as the publisher is
//! declared with room for a schema or an attachment, and otherwise at the first change that states
//! something for it, so a publisher neither reached takes none.
//!
//! The word says whether the record says anything, and the two are read together and changed
//! together under the one lock of the session's value (`crate::session_value::SessionValue`), so a
//! write is sent wholly with the settings before a change or wholly with those after it.
//!
//! The metadata's bytes are read by a write for as long as it is sent, which no lock is held over,
//! so the record holds two copies of it: a write is lent the one that stands ([`Lent`]), and a
//! change writes the other and then has it stand ([`Changing`]). A change is refused while a write
//! still holds what it would write over, so neither waits for the other.
//!
//! A copy's schema and attachment lie where a put carries them, among the bytes of the body its puts
//! are sent with ([`Lent::laid`]): written as the change is made, and copied by each put that brings
//! nothing of its own.

use core::cell::Cell;
#[cfg(feature = "publisher-metadata")]
use core::cell::UnsafeCell;
use core::mem::{align_of, size_of};
use core::ptr::NonNull;

use wz_platform::sync::Lock;
#[cfg(feature = "publisher-metadata")]
use wz_session_core::lent_push::{lay_put_fields, LaidFields, PUT_FIELDS_MAX, SENDS_LAID_BODIES};
#[cfg(feature = "publisher-metadata")]
use wz_session_core::publish_options::WriteBody;
#[cfg(feature = "publisher-metadata")]
use wz_session_core::sample::{EncodingRef, SampleKind};

#[cfg(feature = "publisher-metadata")]
use crate::encoding::{z_loaned_encoding_t, EncodingState};
use crate::publication::zext_retry_t;
#[cfg(feature = "publisher-metadata")]
use crate::pubsub::z_source_info_t;
#[cfg(feature = "publisher-metadata")]
use crate::result::ZEXT_ERR_BUSY;
use crate::result::{ZResult, Z_ERR_GENERIC, Z_ERR_SYSTEM_OUT_OF_MEMORY};
use crate::session::EngineHold;
use crate::session_value::SessionValue;
use crate::write_filter::WriteFilter;

/// The most bytes a publisher's metadata may hold of an encoding's schema and of an attachment, as
/// its declaration stated them: none of either for a publisher whose declaration stated none.
#[cfg(feature = "publisher-metadata")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MetadataRoom {
    pub(crate) schema: u32,
    pub(crate) attachment: u32,
}

#[cfg(feature = "publisher-metadata")]
impl MetadataRoom {
    /// Room for neither.
    pub(crate) const NONE: Self = Self {
        schema: 0,
        attachment: 0,
    };

    /// The bytes of one copy's body, its schema and its attachment among them; `None` past what the
    /// target can address.
    fn copy_bytes(self) -> Option<usize> {
        usize::try_from(self.schema)
            .ok()?
            .checked_add(usize::try_from(self.attachment).ok()?)?
            .checked_add(PUT_FIELDS_MAX)
    }

    /// The bytes asked for a record of this room: its fields, and each copy's bytes past them.
    fn record_bytes(self) -> Option<usize> {
        self.copy_bytes()?.checked_mul(2)?.checked_add(FIELDS_BYTES)
    }
}

/// The bytes asked for a record's fields: the fields, and what may lie before them in bytes of no
/// alignment.
const FIELDS_BYTES: usize = size_of::<Fields>() + align_of::<Fields>() - 1;

/// The bytes asked for a record of a publisher declared with room for no schema and no attachment.
#[cfg(feature = "publisher-metadata")]
const LEAST_BYTES: usize = FIELDS_BYTES + 2 * PUT_FIELDS_MAX;
#[cfg(not(feature = "publisher-metadata"))]
const LEAST_BYTES: usize = FIELDS_BYTES;

/// One copy of a publisher's metadata, beside its bytes.
#[cfg(feature = "publisher-metadata")]
#[repr(C)]
struct Stored {
    /// The writes being sent with it.
    lent: Cell<u32>,
    /// Which members it holds ([`Holds`]).
    holds: Cell<u32>,
    /// The bytes of the body its puts carry, laid from the start of the copy's; zero where a put
    /// cannot carry them as they are, and is refused as it is made.
    laid: Cell<usize>,
    /// Where among the copy's bytes the attachment starts, and how many it is.
    attachment_at: Cell<usize>,
    attachment_len: Cell<usize>,
    /// The encoding, its schema among the copy's bytes, and the loan of it a program reads
    /// ([`Record::read`]).
    state: UnsafeCell<EncodingState>,
    encoding: UnsafeCell<z_loaned_encoding_t>,
    source_info: UnsafeCell<z_source_info_t>,
}

/// The members a copy holds, as bits.
#[cfg(feature = "publisher-metadata")]
struct Holds;

#[cfg(feature = "publisher-metadata")]
impl Holds {
    const ENCODING: u32 = 1;
    const ATTACHMENT: u32 = 1 << 1;
    const SOURCE_INFO: u32 = 1 << 2;
}

/// One publisher's record beside its copies' bytes; all-zero bytes are one that says nothing.
/// Every member is read and written under the lock of the session's value alone, but for the room,
/// which is fixed before any program has the publisher, and a copy's encoding, attachment and
/// source, which are read while the copy is lent or stands and written while neither is so.
#[repr(C)]
pub(crate) struct Fields {
    /// The retry of each write, as the program stated it.
    retry: Cell<zext_retry_t>,
    #[cfg(feature = "publisher-metadata")]
    schema_room: Cell<u32>,
    #[cfg(feature = "publisher-metadata")]
    attachment_room: Cell<u32>,
    /// Whether the second copy stands, and not the first.
    #[cfg(feature = "publisher-metadata")]
    second_stands: Cell<bool>,
    /// Whether a change is writing the copy that does not stand.
    #[cfg(feature = "publisher-metadata")]
    changing: Cell<bool>,
    #[cfg(feature = "publisher-metadata")]
    first: Stored,
    #[cfg(feature = "publisher-metadata")]
    second: Stored,
}

impl Fields {
    /// The retry of each write.
    pub(crate) fn retry(&self) -> zext_retry_t {
        self.retry.get()
    }

    /// Give each write `retry`.
    pub(crate) fn keep_retry(&self, retry: zext_retry_t) {
        self.retry.set(retry);
    }

    /// Whether the record says something of what each write is sent with.
    pub(crate) fn says(&self) -> bool {
        #[cfg(feature = "publisher-metadata")]
        let holds = self.copy(self.second_stands.get()).holds.get() != 0;
        #[cfg(not(feature = "publisher-metadata"))]
        let holds = false;
        self.retry.get() != zext_retry_t::default() || holds
    }

    /// The second copy, or the first.
    #[cfg(feature = "publisher-metadata")]
    fn copy(&self, second: bool) -> &Stored {
        if second {
            &self.second
        } else {
            &self.first
        }
    }
}

/// A publisher's metadata: what a write that states no such member of its own carries. A member
/// absent is one it carries none of.
#[cfg(feature = "publisher-metadata")]
#[derive(Clone, Copy, Default)]
pub(crate) struct Metadata<'a> {
    pub(crate) encoding: Option<EncodingRef<'a>>,
    pub(crate) attachment: Option<&'a [u8]>,
    pub(crate) source_info: Option<z_source_info_t>,
}

#[cfg(feature = "publisher-metadata")]
impl<'a> Metadata<'a> {
    /// Lay these under `body`: each member it brings none of.
    pub(crate) fn lay_under(self, body: &mut WriteBody<'a>) {
        body.encoding = body.encoding.or(self.encoding);
        body.attachment = body.attachment.or(self.attachment);
        if body.source_info.is_none() {
            body.source_info = self
                .source_info
                .as_ref()
                // SAFETY: a live local.
                .and_then(|info| unsafe { crate::pubsub::source_info_hint_of(info) })
                .map(wz_session_core::sample::SourceRef::to_info);
        }
    }
}

/// A change of a publisher's metadata: each member stated, to be held or, `None`, held no more.
#[cfg(feature = "publisher-metadata")]
#[derive(Clone, Copy, Default)]
pub(crate) struct MetadataChange<'a> {
    pub(crate) encoding: Option<Option<EncodingRef<'a>>>,
    pub(crate) attachment: Option<Option<&'a [u8]>>,
    pub(crate) source_info: Option<Option<z_source_info_t>>,
}

#[cfg(feature = "publisher-metadata")]
impl<'a> MetadataChange<'a> {
    /// Whether `room` holds what the change states: `_Z_ERR_SYSTEM_OUT_OF_MEMORY` where it does
    /// not.
    pub(crate) fn fits(&self, room: MetadataRoom) -> Result<(), ZResult> {
        let holds = |bytes: Option<&[u8]>, most: u32| {
            bytes.is_none_or(|bytes| u32::try_from(bytes.len()).is_ok_and(|len| len <= most))
        };
        let schema = self.encoding.flatten().and_then(|encoding| encoding.schema);
        let attachment = self.attachment.flatten();
        let attaches = attachment.is_none() || room.attachment != 0;
        if attaches && holds(schema, room.schema) && holds(attachment, room.attachment) {
            Ok(())
        } else {
            Err(Z_ERR_SYSTEM_OUT_OF_MEMORY)
        }
    }

    /// What `kept` becomes by the change.
    fn over(self, kept: Metadata<'a>) -> Metadata<'a> {
        Metadata {
            encoding: self.encoding.unwrap_or(kept.encoding),
            attachment: self.attachment.unwrap_or(kept.attachment),
            source_info: self.source_info.unwrap_or(kept.source_info),
        }
    }
}

/// Where a publisher's metadata lies, as a program reads it: each member null where none is held.
#[cfg(feature = "publisher-metadata")]
pub(crate) struct MetadataAt {
    pub(crate) encoding: *const z_loaned_encoding_t,
    pub(crate) attachment: *const u8,
    pub(crate) attachment_len: usize,
    pub(crate) source_info: *const z_source_info_t,
}

/// A publisher's record, and the lock it is read and changed under.
#[derive(Clone, Copy)]
pub(crate) struct Record<'h> {
    fields: &'h Fields,
    /// Where the copies' bytes start: the first's, then the second's.
    #[cfg(feature = "publisher-metadata")]
    bytes: NonNull<u8>,
    held: &'h Lock<()>,
}

impl<'h> Record<'h> {
    /// The record of the publisher `filter` is of, made, saying nothing, with room for no schema
    /// and no attachment, where it had none. The refusal's code where the session has no room for
    /// it or is closed.
    #[cfg(feature = "publisher-metadata")]
    pub(crate) fn kept(filter: &'h WriteFilter, engine: &'h EngineHold) -> Result<Self, ZResult> {
        Self::with_room(filter, engine, MetadataRoom::NONE)
    }

    /// Make the record of the publisher `filter` is of, which has none yet, with `room` for its
    /// metadata; none is made for room for nothing. Refused as [`Self::kept`].
    #[cfg(feature = "publisher-metadata")]
    pub(crate) fn reserve(
        filter: &'h WriteFilter,
        engine: &'h EngineHold,
        room: MetadataRoom,
    ) -> Result<(), ZResult> {
        if room == MetadataRoom::NONE {
            return Ok(());
        }
        Self::with_room(filter, engine, room)?.with(|fields| {
            fields.schema_room.set(room.schema);
            fields.attachment_room.set(room.attachment);
        });
        Ok(())
    }

    /// The record of the publisher `filter` is of; `None` where none was made, and on a closed
    /// session.
    pub(crate) fn of(filter: &'h WriteFilter, engine: &'h EngineHold) -> Option<Self> {
        let room = filter.room(engine)?;
        let held = SessionValue::of(engine)?.settings();
        // SAFETY: the room is the filter's, which stands while its owner lends `filter`, was zero
        // as it was made, and is asked for by [`Self::with_room`] alone.
        unsafe { Self::in_room(room, held) }
    }

    /// The record of the publisher whose write filter's row `held` lends, under that hold, made,
    /// saying nothing, with room for no metadata, where it had none. Refused as [`Self::of`] is
    /// answered none, and where the session has no room for it.
    pub(crate) fn kept_held(held: &crate::session::HeldFilter<'h>) -> Result<Self, ZResult> {
        let lock = SessionValue::in_held(held).ok_or(Z_ERR_GENERIC)?.settings();
        let at = WriteFilter::keep_room_held(held, LEAST_BYTES)?;
        // SAFETY: as in [`Self::of`].
        unsafe { Self::in_room(at, lock) }.ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)
    }

    /// [`Self::of`] of the publisher whose write filter's row `held` lends, under that hold.
    pub(crate) fn of_held(held: &crate::session::HeldFilter<'h>) -> Option<Self> {
        let room = held.room()?;
        let lock = SessionValue::in_held(held)?.settings();
        // SAFETY: as in [`Self::of`].
        unsafe { Self::in_room(room, lock) }
    }

    /// The record of the publisher `filter` is of, made in bytes enough for `room` where it had
    /// none.
    #[cfg(feature = "publisher-metadata")]
    fn with_room(
        filter: &'h WriteFilter,
        engine: &'h EngineHold,
        room: MetadataRoom,
    ) -> Result<Self, ZResult> {
        let held = SessionValue::of(engine).ok_or(Z_ERR_GENERIC)?.settings();
        let bytes = room.record_bytes().ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
        let at = filter.keep_room(engine, bytes)?;
        // SAFETY: as in [`Self::of`].
        unsafe { Self::in_room(at, held) }.ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)
    }

    /// The record in `room`, read and changed under `held`; `None` for a room that holds none.
    ///
    /// # Safety
    /// `room` stands for `'h`, was zero as it was made, and is written as a record under `held`
    /// alone.
    unsafe fn in_room(room: NonNull<[u8]>, held: &'h Lock<()>) -> Option<Self> {
        let start = room.cast::<u8>();
        let before = start.as_ptr().align_offset(align_of::<Fields>());
        let end = before.checked_add(size_of::<Fields>())?;
        if end > room.len() {
            return None;
        }
        // SAFETY: the fields lie aligned inside the room, whose bytes there are all zero or a
        // record's, fields each, and `end` is at most one past the room.
        Some(unsafe {
            Self {
                fields: start.add(before).cast::<Fields>().as_ref(),
                #[cfg(feature = "publisher-metadata")]
                bytes: start.add(end),
                held,
            }
        })
    }

    /// What `read` makes of the record, read or changed whole: no other thread reads or changes
    /// it meanwhile. `read` takes no lock.
    pub(crate) fn with<R>(&self, read: impl FnOnce(&Fields) -> R) -> R {
        self.held.with(|()| read(self.fields))
    }

    /// The room its publisher was declared with.
    #[cfg(feature = "publisher-metadata")]
    pub(crate) fn room(&self) -> MetadataRoom {
        MetadataRoom {
            schema: self.fields.schema_room.get(),
            attachment: self.fields.attachment_room.get(),
        }
    }

    /// The metadata that stands, lent to a write until what is answered is let go; `None` for
    /// none. `fields` is what [`Self::with`] handed.
    #[cfg(feature = "publisher-metadata")]
    pub(crate) fn lend(&self, fields: &Fields) -> Option<Lent<'h>> {
        let second = fields.second_stands.get();
        let copy = fields.copy(second);
        (copy.holds.get() != 0).then(|| {
            copy.lent.set(copy.lent.get().saturating_add(1));
            Lent {
                record: *self,
                second,
            }
        })
    }

    /// The metadata that stands, where it lies. `fields` is what [`Self::with`] handed.
    #[cfg(feature = "publisher-metadata")]
    pub(crate) fn read(&self, fields: &Fields) -> MetadataAt {
        let second = fields.second_stands.get();
        let copy = fields.copy(second);
        let held = |member: u32| copy.holds.get() & member != 0;
        let (attachment, attachment_len) = if held(Holds::ATTACHMENT) {
            let bytes = self.attachment(second);
            (bytes.cast::<u8>().as_ptr().cast_const(), bytes.len())
        } else {
            (core::ptr::null(), 0)
        };
        MetadataAt {
            encoding: if held(Holds::ENCODING) {
                copy.encoding.get().cast_const()
            } else {
                core::ptr::null()
            },
            attachment,
            attachment_len,
            source_info: if held(Holds::SOURCE_INFO) {
                copy.source_info.get().cast_const()
            } else {
                core::ptr::null()
            },
        }
    }

    /// The encoding that stands. `fields` is what [`Self::with`] handed.
    ///
    /// # Safety
    /// The publisher stands for `'a`, and its metadata is not changed while the answer is read.
    #[cfg(feature = "publisher-metadata")]
    pub(crate) unsafe fn encoding<'a>(&self, fields: &Fields) -> Option<EncodingRef<'a>> {
        // SAFETY: the caller's.
        unsafe { self.metadata(fields.second_stands.get()) }.encoding
    }

    /// Begin a change of the metadata: `ZEXT_ERR_BUSY` while another runs, and while a write is
    /// still sent with the copy it would write over.
    #[cfg(feature = "publisher-metadata")]
    pub(crate) fn change(&self) -> Result<Changing<'h>, ZResult> {
        self.with(|fields| {
            let second = !fields.second_stands.get();
            if fields.changing.get() || fields.copy(second).lent.get() != 0 {
                return Err(ZEXT_ERR_BUSY);
            }
            fields.changing.set(true);
            Ok(Changing {
                record: *self,
                second,
            })
        })
    }

    /// The second copy's bytes, or the first's, where they lie.
    #[cfg(feature = "publisher-metadata")]
    fn copy_at(&self, second: bool) -> NonNull<[u8]> {
        // The room was asked for with twice these bytes past the fields, so the sum holds.
        let bytes = self.room().copy_bytes().unwrap_or(0);
        // SAFETY: the copy's bytes lie whole inside the room (`MetadataRoom::record_bytes`).
        let start = unsafe { self.bytes.add(if second { bytes } else { 0 }) };
        NonNull::slice_from_raw_parts(start, bytes)
    }

    /// The second copy's attachment, or the first's, where it lies; for a copy that holds one.
    #[cfg(feature = "publisher-metadata")]
    fn attachment(&self, second: bool) -> NonNull<[u8]> {
        let copy = self.fields.copy(second);
        // SAFETY: it was written there, inside the copy's bytes ([`Changing::write`]).
        let start = unsafe {
            let bytes = self.copy_at(second).cast::<u8>();
            bytes.add(copy.attachment_at.get())
        };
        NonNull::slice_from_raw_parts(start, copy.attachment_len.get())
    }

    /// What the second copy holds, or the first.
    ///
    /// # Safety
    /// The publisher stands for `'a`, and the copy is not written while the answer is read: it is
    /// lent, or it stands and no change of it is begun.
    #[cfg(feature = "publisher-metadata")]
    unsafe fn metadata<'a>(&self, second: bool) -> Metadata<'a> {
        let copy = self.fields.copy(second);
        let held = |member: u32| copy.holds.get() & member != 0;
        // SAFETY: the caller's: the copy's values and bytes stand for `'a`, none being written,
        // the attachment's as many as were written.
        unsafe {
            Metadata {
                encoding: held(Holds::ENCODING).then(|| (*copy.state.get()).view()),
                attachment: held(Holds::ATTACHMENT).then(|| self.attachment(second).as_ref()),
                source_info: held(Holds::SOURCE_INFO).then(|| *copy.source_info.get()),
            }
        }
    }
}

/// A publisher's metadata lent to a write: no change writes over it until this is let go.
#[cfg(feature = "publisher-metadata")]
pub(crate) struct Lent<'h> {
    record: Record<'h>,
    second: bool,
}

#[cfg(feature = "publisher-metadata")]
impl Lent<'_> {
    /// The metadata.
    ///
    /// # Safety
    /// The publisher stands for `'a`, and the answer is read no more once this is let go.
    pub(crate) unsafe fn metadata<'a>(&self) -> Metadata<'a> {
        // SAFETY: the caller's; the copy is lent while this is held.
        unsafe { self.record.metadata(self.second) }
    }

    /// The body a put that brings nothing of its own carries, laid already, of a publisher whose
    /// declaration gave it an encoding where `declared`: `None` where the metadata holds none in
    /// that one's place, where a put cannot carry it as it is, and in a build that sends none so.
    ///
    /// # Safety
    /// As [`Self::metadata`].
    pub(crate) unsafe fn laid<'a>(&self, declared: bool) -> Option<&'a [u8]> {
        if !SENDS_LAID_BODIES {
            return None;
        }
        let copy = self.record.fields.copy(self.second);
        let len = copy.laid.get();
        if len == 0 || (declared && copy.holds.get() & Holds::ENCODING == 0) {
            return None;
        }
        let bytes = self.record.copy_at(self.second).cast::<u8>();
        // SAFETY: the caller's; so many were written there, and none are while the copy is lent.
        Some(unsafe { core::slice::from_raw_parts(bytes.as_ptr(), len) })
    }
}

#[cfg(feature = "publisher-metadata")]
impl Drop for Lent<'_> {
    fn drop(&mut self) {
        self.record.with(|fields| {
            let lent = &fields.copy(self.second).lent;
            lent.set(lent.get().saturating_sub(1));
        });
    }
}

/// A change of a publisher's metadata begun: the one that writes the copy that does not stand, let
/// go with nothing changed where it is not ended ([`Self::end`]).
#[cfg(feature = "publisher-metadata")]
pub(crate) struct Changing<'h> {
    record: Record<'h>,
    /// Whether the copy written is the second.
    second: bool,
}

#[cfg(feature = "publisher-metadata")]
impl Changing<'_> {
    /// Write what stands with `change` laid over it into the copy that does not stand.
    ///
    /// # Safety
    /// `change` fits the record's room ([`MetadataChange::fits`]), and its bytes stand for the
    /// call, no part of the copy written; they may be what a read of the one that stands handed
    /// ([`Record::read`]).
    pub(crate) unsafe fn write(&self, change: MetadataChange<'_>) {
        let record = &self.record;
        // SAFETY: the copy that stands is written by no one while this is the one change begun.
        let next = change.over(unsafe { record.metadata(!self.second) });
        let mut body = WriteBody::of_kind(SampleKind::Put);
        next.lay_under(&mut body);
        let schema = next.encoding.and_then(|encoding| encoding.schema);
        let (schema_len, attachment_len) = (
            schema.map_or(0, <[u8]>::len),
            next.attachment.map_or(0, <[u8]>::len),
        );
        let copy = record.fields.copy(self.second);
        // SAFETY: the copy written is lent to no write and does not stand, so this alone reaches
        // its bytes, and nothing of the change lies in them (the caller's).
        let bytes = unsafe { record.copy_at(self.second).as_mut() };
        let laid = lay_put_fields(bytes, &body);
        let (len, schema_at, attachment_at) = match laid {
            Some(LaidFields { len, schema_at }) => {
                (len, schema_at, len.saturating_sub(attachment_len))
            }
            // Kept to be read back alone, one after the other.
            None => {
                let runs = schema.into_iter().chain(next.attachment).flatten();
                bytes
                    .iter_mut()
                    .zip(runs)
                    .for_each(|(kept, byte)| *kept = *byte);
                (0, 0, schema_len)
            }
        };
        copy.laid.set(len);
        let mut holds = 0;
        if let Some(EncodingRef { packed_id, schema }) = next.encoding {
            let schema = schema.map(|_| {
                bytes
                    .get(schema_at..schema_at.saturating_add(schema_len))
                    .unwrap_or_default()
            });
            // SAFETY: the copy is this alone's to write, as above, and the state reads its schema
            // in the copy's bytes, which it lies beside.
            unsafe {
                let state = EncodingState::lent(packed_id, schema);
                copy.state.get().write(state);
                (*copy.encoding.get()).handle = copy.state.get().cast();
            }
            holds |= Holds::ENCODING;
        }
        if next.attachment.is_some() {
            copy.attachment_at.set(attachment_at);
            copy.attachment_len.set(attachment_len);
            holds |= Holds::ATTACHMENT;
        }
        if let Some(info) = next.source_info {
            // SAFETY: as above.
            unsafe { copy.source_info.get().write(info) };
            holds |= Holds::SOURCE_INFO;
        }
        copy.holds.set(holds);
    }

    /// Have the copy written stand, with what `told` does in the same holding of the lock.
    pub(crate) fn end(self, told: impl FnOnce(&Fields)) {
        self.record.with(|fields| {
            fields.second_stands.set(self.second);
            told(fields);
        });
    }
}

#[cfg(feature = "publisher-metadata")]
impl Drop for Changing<'_> {
    fn drop(&mut self) {
        self.record.with(|fields| fields.changing.set(false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes for a record of `room` wherever it starts in them, all zero.
    #[cfg(feature = "publisher-metadata")]
    fn bytes(room: MetadataRoom) -> std::vec::Vec<u8> {
        let asked = room.record_bytes().expect("a room the target can address");
        std::vec![0; asked + align_of::<Fields>()]
    }

    /// A source with `sn`.
    #[cfg(feature = "publisher-metadata")]
    fn source(sn: u32) -> z_source_info_t {
        z_source_info_t {
            _source_id: crate::entity::z_entity_global_id_t {
                zid: crate::zid::z_id_t { id: [7; 16] },
                eid: 3,
            },
            _source_sn: sn,
        }
    }

    /// A record in `bytes` with `room`.
    ///
    /// # Safety
    /// `bytes` are zero and reached no other way while the record is.
    #[cfg(feature = "publisher-metadata")]
    unsafe fn record<'h>(
        bytes: &'h mut [u8],
        room: MetadataRoom,
        held: &'h Lock<()>,
    ) -> Record<'h> {
        // SAFETY: the caller's.
        let record = unsafe { Record::in_room(NonNull::from(bytes), held) }.expect("room for one");
        record.with(|fields| {
            fields.schema_room.set(room.schema);
            fields.attachment_room.set(room.attachment);
        });
        record
    }

    /// Change what `record` holds.
    #[cfg(feature = "publisher-metadata")]
    fn change(record: &Record<'_>, change: MetadataChange<'_>) -> Result<(), ZResult> {
        change.fits(record.room())?;
        let changing = record.change()?;
        // SAFETY: it fits, and its bytes are the test's.
        unsafe { changing.write(change) };
        changing.end(|_| ());
        Ok(())
    }

    /// A record is found aligned in bytes of any alignment, says nothing while they are zero, and
    /// reads a retry back as it was kept, both ends of its ranges among them, until it is cleared;
    /// bytes too few for one hold none. Turned red by a record placed unaligned, or a member of
    /// the retry narrowed.
    #[test]
    fn a_record_reads_back_what_it_was_given() {
        let held = Lock::new(());
        let asked = FIELDS_BYTES;
        let mut bytes = std::vec![0; asked + align_of::<Fields>()];
        for from in 0..align_of::<Fields>() {
            bytes.fill(0);
            // SAFETY: the bytes are this frame's, zero, and borrowed no other way meanwhile.
            let record =
                unsafe { Record::in_room(NonNull::from(&mut bytes[from..from + asked]), &held) }
                    .expect("room for one");
            assert!(core::ptr::from_ref(record.fields).is_aligned());
            record.with(|fields| {
                let none = zext_retry_t::default();
                assert_eq!(fields.retry(), none, "zero says nothing");
                assert!(!fields.says());
                for (attempts, delay_us) in [(1, 0), (u32::MAX, u32::MAX), (3, 256), (0, 5)] {
                    let retry = zext_retry_t { attempts, delay_us };
                    fields.keep_retry(retry);
                    assert_eq!(fields.retry(), retry);
                    assert!(fields.says());
                }
                fields.keep_retry(none);
                assert_eq!(fields.retry(), none, "cleared");
                assert!(!fields.says());
            });
        }
        let short = NonNull::from(&mut bytes[..size_of::<Fields>() - 1]);
        // SAFETY: as above.
        assert!(unsafe { Record::in_room(short, &held) }.is_none());
    }

    /// Each member of the metadata is held from the change that states it, through the changes
    /// that do not, until the change that states none of it, in either copy; what a program reads
    /// and what a write is lent are the same bytes; and a change past the room is refused, all of
    /// it, however little of it is past. Turned red by a member not carried into the other copy, a
    /// place shared by two of them, or a bound read as the other's.
    #[cfg(feature = "publisher-metadata")]
    #[test]
    fn metadata_is_held_until_a_change_states_none_of_it() {
        let held = Lock::new(());
        let room = MetadataRoom {
            schema: 4,
            attachment: 6,
        };
        let mut bytes = bytes(room);
        // SAFETY: the bytes are this frame's, zero, and borrowed no other way meanwhile.
        let record = unsafe { record(&mut bytes, room, &held) };
        let typed = EncodingRef {
            packed_id: 9 << 1 | 1,
            schema: Some(b"utf8"),
        };
        change(
            &record,
            MetadataChange {
                encoding: Some(Some(typed)),
                attachment: Some(Some(b"sealed")),
                ..MetadataChange::default()
            },
        )
        .expect("it fits");
        for sn in 1..4 {
            change(
                &record,
                MetadataChange {
                    source_info: Some(Some(source(sn))),
                    ..MetadataChange::default()
                },
            )
            .expect("it fits");
            let lent = record.with(|fields| record.lend(fields)).expect("held");
            // SAFETY: read while it is lent.
            let sent = unsafe { lent.metadata() };
            assert_eq!(sent.encoding, Some(typed));
            assert_eq!(sent.attachment, Some(&b"sealed"[..]));
            assert_eq!(sent.source_info.expect("held")._source_sn, sn);
            let at = record.with(|fields| record.read(fields));
            // SAFETY: what it lends stands until a change after the next.
            unsafe {
                assert_eq!(crate::encoding::encoding_view(at.encoding), Some(typed));
                assert_eq!(
                    core::slice::from_raw_parts(at.attachment, at.attachment_len),
                    b"sealed"
                );
                assert_eq!((*at.source_info)._source_sn, sn);
            }
        }
        let long = EncodingRef {
            packed_id: 1,
            schema: Some(b"utf16"),
        };
        for (encoding, attachment) in [(Some(long), Some(&b"ok"[..])), (None, Some(b"too long"))] {
            assert_eq!(
                change(
                    &record,
                    MetadataChange {
                        encoding: Some(encoding),
                        attachment: Some(attachment),
                        source_info: Some(None),
                    }
                ),
                Err(Z_ERR_SYSTEM_OUT_OF_MEMORY)
            );
        }
        change(
            &record,
            MetadataChange {
                encoding: Some(None),
                ..MetadataChange::default()
            },
        )
        .expect("it fits");
        let lent = record.with(|fields| record.lend(fields)).expect("held");
        // SAFETY: read while it is lent.
        let sent = unsafe { lent.metadata() };
        assert_eq!(sent.encoding, None);
        assert_eq!(
            sent.attachment,
            Some(&b"sealed"[..]),
            "a refusal changes nothing"
        );
        assert_eq!(sent.source_info.expect("held")._source_sn, 3);
        drop(lent);
        let none = MetadataChange {
            attachment: Some(None),
            source_info: Some(None),
            ..MetadataChange::default()
        };
        change(&record, none).expect("it fits");
        assert!(record.with(|fields| record.lend(fields)).is_none());
        assert!(!record.with(Fields::says));
    }

    /// The body a copy keeps laid is the one its metadata makes, whichever copy stands: nothing of a
    /// member held no more is left in it, and there is none where the publisher's own encoding is
    /// missing from it. A schema no put can carry is kept and read back with the attachment beside
    /// it, laid nowhere, until a change takes it away. Turned red by a body not laid again, by one
    /// handed out short of the declared encoding, or by a place read as the laid body's.
    #[cfg(feature = "publisher-metadata")]
    #[test]
    fn a_record_keeps_the_body_its_puts_carry() {
        let held = Lock::new(());
        let room = MetadataRoom {
            schema: 300,
            attachment: 6,
        };
        let mut bytes = bytes(room);
        // SAFETY: the bytes are this frame's, zero, and borrowed no other way meanwhile.
        let record = unsafe { record(&mut bytes, room, &held) };
        let typed = |schema| EncodingRef {
            packed_id: 9 << 1 | 1,
            schema: Some(schema),
        };
        // What the record hands a put of a publisher declared with no encoding, and with one.
        let laid = || {
            let lent = record.with(|fields| record.lend(fields)).expect("held");
            // SAFETY: read while it is lent.
            [false, true].map(|declared| unsafe { lent.laid(declared) }.map(<[u8]>::to_vec))
        };
        let made = |body: &WriteBody<'_>| {
            let mut run = [0; PUT_FIELDS_MAX + 16];
            let made = lay_put_fields(&mut run, body).expect("room for it");
            SENDS_LAID_BODIES.then(|| run[..made.len].to_vec())
        };
        let attached = MetadataChange {
            attachment: Some(Some(b"sealed")),
            ..MetadataChange::default()
        };
        change(&record, attached).expect("it fits");
        let mut body = WriteBody::of_kind(SampleKind::Put);
        body.attachment = Some(b"sealed");
        assert_eq!(laid(), [made(&body), None], "no encoding in it");
        let encoded = |encoding| MetadataChange {
            encoding: Some(encoding),
            ..MetadataChange::default()
        };
        for schema in [&b"utf8"[..], b"b"] {
            change(&record, encoded(Some(typed(schema)))).expect("it fits");
            body.encoding = Some(typed(schema));
            assert_eq!(laid(), [made(&body), made(&body)]);
        }
        let long = [b'l'; 300];
        change(&record, encoded(Some(typed(&long)))).expect("it fits");
        assert_eq!(laid(), [None, None], "no put carries it");
        let lent = record.with(|fields| record.lend(fields)).expect("held");
        // SAFETY: read while it is lent.
        let kept = unsafe { lent.metadata() };
        assert_eq!(kept.encoding, Some(typed(&long)));
        assert_eq!(kept.attachment, Some(&b"sealed"[..]));
        drop(lent);
        change(&record, encoded(None)).expect("it fits");
        body.encoding = None;
        assert_eq!(laid(), [made(&body), None], "laid again without it");
    }

    /// A change waits for no write and writes over none: one made while a write is sent with what
    /// stands is taken, one more is refused until that write is over, and the write reads what it
    /// was lent throughout; a change begun refuses another until it is over, and one let go half
    /// done changes nothing. Turned red by a copy written while it is lent.
    #[cfg(feature = "publisher-metadata")]
    #[test]
    fn a_change_writes_over_nothing_a_write_is_sent_with() {
        let held = Lock::new(());
        let room = MetadataRoom {
            schema: 0,
            attachment: 3,
        };
        let mut bytes = bytes(room);
        // SAFETY: the bytes are this frame's, zero, and borrowed no other way meanwhile.
        let record = unsafe { record(&mut bytes, room, &held) };
        let attached = |bytes| MetadataChange {
            attachment: Some(Some(bytes)),
            ..MetadataChange::default()
        };
        change(&record, attached(b"one")).expect("it fits");
        let lent = record.with(|fields| record.lend(fields)).expect("held");
        change(&record, attached(b"two")).expect("the copy not lent");
        assert_eq!(change(&record, attached(b"six")), Err(ZEXT_ERR_BUSY));
        // SAFETY: read while it is lent.
        assert_eq!(unsafe { lent.metadata() }.attachment, Some(&b"one"[..]));
        drop(lent);
        let begun = record.change().expect("no write holds the copy");
        assert_eq!(change(&record, attached(b"six")), Err(ZEXT_ERR_BUSY));
        // SAFETY: it fits, and its bytes are static.
        unsafe { begun.write(attached(b"ten")) };
        drop(begun);
        let lent = record.with(|fields| record.lend(fields)).expect("held");
        // SAFETY: read while it is lent.
        assert_eq!(
            unsafe { lent.metadata() }.attachment,
            Some(&b"two"[..]),
            "a change let go changes nothing"
        );
    }

    /// Room past what the target can address is refused rather than asked for short. Turned red
    /// by a sum that wraps.
    #[cfg(feature = "publisher-metadata")]
    #[test]
    fn room_past_the_target_is_refused() {
        let most = MetadataRoom {
            schema: u32::MAX,
            attachment: u32::MAX,
        };
        let asked = most.record_bytes();
        if usize::BITS == 32 {
            assert_eq!(asked, None);
        } else {
            assert!(asked.is_some_and(|asked| asked > usize::try_from(u32::MAX).unwrap_or(0)));
        }
    }
}
