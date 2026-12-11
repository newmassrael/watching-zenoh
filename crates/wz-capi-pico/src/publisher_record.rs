// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a live publisher's settings have it send that its handle's word has no bits for
//! (`crate::pubsub::PlainPublisher`): the retry of its writes for links with no room. It lies in
//! bytes the publisher's filter's row keeps
//! (`wz_session_core::session_tables::SessionTables::keep_filter_room`), taken at the first change
//! that states something for it, so a publisher no change of that kind ever reached takes none.
//!
//! The word says whether the record says anything, and the two are read together and changed
//! together under the one lock of the session's value (`crate::session_value::SessionValue`), so a
//! write is sent wholly with the settings before a change or wholly with those after it.

use core::cell::Cell;
use core::mem::{align_of, size_of};
use core::ptr::NonNull;

use wz_session_core::admission_retry::AdmissionRetry;

use crate::result::{ZResult, Z_ERR_SYSTEM_OUT_OF_MEMORY};
use crate::session::EngineHold;
use crate::write_filter::WriteFilter;

/// One publisher's record; all-zero bytes are one that says nothing. Every member is read and
/// written under the lock of the session's value alone.
#[repr(C)]
pub(crate) struct Record {
    /// The retry of each write, its attempts above its delay's sixteen bits; 0 for none, as a
    /// retry of no attempts is none.
    retry: Cell<u32>,
}

/// The bytes asked for a record: the record, and what may lie before its place in bytes of no
/// alignment.
const ROOM: usize = size_of::<Record>() + align_of::<Record>() - 1;

impl Record {
    /// The record of the publisher `filter` is of, made, saying nothing, where it had none. The
    /// refusal's code where the session has no room for it or is closed.
    pub(crate) fn kept<'a>(
        filter: &'a WriteFilter,
        engine: &EngineHold,
    ) -> Result<&'a Self, ZResult> {
        let room = filter.keep_room(engine, ROOM)?;
        // SAFETY: the room is the filter's, which stands while its owner lends `filter`, and was
        // zero as it was made.
        unsafe { Self::in_room(room) }.ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)
    }

    /// The record of the publisher `filter` is of; `None` where none was made, and on a closed
    /// session.
    pub(crate) fn of<'a>(filter: &'a WriteFilter, engine: &EngineHold) -> Option<&'a Self> {
        let room = filter.room(engine)?;
        // SAFETY: as in [`Self::kept`], which alone asks for the room.
        unsafe { Self::in_room(room) }
    }

    /// The record in `room`; `None` for a room that holds none.
    ///
    /// # Safety
    /// `room` stands for `'a`, was zero as it was made, and is written as a record alone.
    unsafe fn in_room<'a>(room: NonNull<[u8]>) -> Option<&'a Self> {
        let start = room.cast::<u8>();
        let before = start.as_ptr().align_offset(align_of::<Self>());
        if before.checked_add(size_of::<Self>())? > room.len() {
            return None;
        }
        // SAFETY: the record lies aligned inside the room, whose bytes are all zero or a record's,
        // a record each.
        Some(unsafe { start.add(before).cast::<Self>().as_ref() })
    }

    /// The retry of each write; `None` for none.
    pub(crate) fn retry(&self) -> Option<AdmissionRetry> {
        let [_, attempts, delay @ ..] = self.retry.get().to_be_bytes();
        AdmissionRetry::new(attempts, u16::from_be_bytes(delay)).ok()
    }

    /// Give each write `retry`, or none.
    pub(crate) fn keep_retry(&self, retry: Option<AdmissionRetry>) {
        self.retry.set(retry.map_or(0, |retry| {
            u32::from(retry.attempts) << 16 | u32::from(retry.delay_ms)
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A record is found aligned in bytes of any alignment, says nothing while they are zero, and
    /// reads a retry back as it was kept, both ends of its ranges among them, until it is cleared;
    /// bytes too few for one hold none. Turned red by a record placed unaligned, or a member of
    /// the retry narrowed.
    #[test]
    fn a_record_reads_back_what_it_was_given() {
        let mut bytes = [0u8; ROOM + align_of::<Record>()];
        for from in 0..align_of::<Record>() {
            bytes.fill(0);
            let room = NonNull::from(&mut bytes[from..from + ROOM]);
            // SAFETY: the bytes are this frame's, zero, and borrowed no other way meanwhile.
            let record = unsafe { Record::in_room(room) }.expect("room for one");
            assert!(core::ptr::from_ref(record).is_aligned());
            assert_eq!(record.retry(), None, "zero says nothing");
            for (attempts, delay_ms) in [(1, 1), (255, 65_535), (3, 256)] {
                let retry = AdmissionRetry::new(attempts, delay_ms).expect("in range");
                record.keep_retry(Some(retry));
                assert_eq!(record.retry(), Some(retry));
            }
            record.keep_retry(None);
            assert_eq!(record.retry(), None, "cleared");
        }
        let short = NonNull::from(&mut bytes[..size_of::<Record>() - 1]);
        // SAFETY: as above.
        assert!(unsafe { Record::in_room(short) }.is_none());
    }
}
