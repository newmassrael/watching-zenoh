// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The puts of a message sent in pieces, each piece a put of its own on the program's publisher.
//!
//! A piece that some peers took and another did not (`ZEXT_SEND_PARTIAL`) is no reason to stop: the
//! peers that took it join the message only once they have every piece. The pieces after it are put,
//! and the caller is told once, at the end, by the code of the first piece a peer missed. A piece no
//! link took stops the message, as nobody can join it any more.
//!
//! The peer that missed a piece is still put the ones after it: a put names the peers it is for only
//! under `targeted-publication`, which a program turns on. Each piece its link had no room for is
//! counted by that link, as each is a message of its own.

use core::cell::Cell;

#[cfg(any(feature = "segment-sender", feature = "transfer-sender"))]
use crate::abi::z_moved_bytes_t;
#[cfg(any(feature = "segment-sender", feature = "transfer-sender"))]
use crate::publication::{zext_publisher_put, zext_publisher_put_options_t};
use crate::publication::{zext_send_report_t, ZEXT_SEND_PARTIAL, ZEXT_SEND_SENT};
#[cfg(any(feature = "segment-sender", feature = "transfer-sender"))]
use crate::pubsub::{z_loaned_publisher_t, z_publisher_put_options_t};
use crate::result::{ZResult, Z_OK};

/// The puts of one message's pieces, and the code of the first one a peer missed.
pub(crate) struct PiecePuts {
    missed: Cell<ZResult>,
}

impl PiecePuts {
    /// No piece put.
    pub(crate) const fn new() -> Self {
        Self {
            missed: Cell::new(Z_OK),
        }
    }

    /// Put `payload`, a piece, on `publisher`: the code of a put no link took, and none of one some
    /// peer took, though another missed it.
    ///
    /// # Safety
    /// As `z_publisher_put`'s.
    #[cfg(any(feature = "segment-sender", feature = "transfer-sender"))]
    pub(crate) unsafe fn put(
        &self,
        publisher: *const z_loaned_publisher_t,
        payload: *mut z_moved_bytes_t,
        options: *const z_publisher_put_options_t,
    ) -> Result<(), ZResult> {
        self.put_by(|report| {
            let stated = zext_publisher_put_options_t {
                report,
                ..zext_publisher_put_options_t::default()
            };
            // SAFETY: the caller's; the options are of this frame and the report outlives the put.
            unsafe { crate::ffi::step(|| zext_publisher_put(publisher, payload, options, &stated)) }
        })
    }

    /// Put a piece by `put`, which has the put write its report where it is handed: as [`Self::put`].
    pub(crate) fn put_by(
        &self,
        put: impl FnOnce(*mut zext_send_report_t) -> ZResult,
    ) -> Result<(), ZResult> {
        let mut report = zext_send_report_t {
            struct_size: core::mem::size_of::<zext_send_report_t>(),
            outcome: ZEXT_SEND_SENT,
            reserved: [0; core::mem::size_of::<usize>() - 1],
        };
        let code = put(&mut report);
        self.came_to(code, report.outcome == ZEXT_SEND_PARTIAL)
    }

    /// What a piece whose put answered `code` leaves the message to do, `in_part` where some peer
    /// took it and another did not.
    fn came_to(&self, code: ZResult, in_part: bool) -> Result<(), ZResult> {
        if code == Z_OK {
            return Ok(());
        }
        if !in_part {
            return Err(code);
        }
        if self.missed.get() == Z_OK {
            self.missed.set(code);
        }
        Ok(())
    }

    /// What the message answers, its pieces having come to `code`: that, and where every one was put,
    /// the code of the first a peer missed.
    pub(crate) fn answer(&self, code: ZResult) -> ZResult {
        if code == Z_OK {
            self.missed.get()
        } else {
            code
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PiecePuts;
    use crate::result::{ZEXT_ERR_BUSY, Z_ERR_GENERIC, Z_ERR_TRANSPORT_TX_FAILED, Z_OK};

    /// A message goes on past a piece taken in part, and answers the first such piece's code once
    /// every one was put; a piece no link took stops it and is its answer.
    #[test]
    fn a_piece_taken_in_part_is_told_at_the_end() {
        let pieces = PiecePuts::new();
        assert_eq!(pieces.came_to(Z_OK, false), Ok(()));
        assert_eq!(pieces.answer(Z_OK), Z_OK, "every piece was taken by all");
        assert_eq!(pieces.came_to(Z_ERR_TRANSPORT_TX_FAILED, true), Ok(()));
        assert_eq!(pieces.came_to(Z_ERR_GENERIC, true), Ok(()));
        assert_eq!(pieces.came_to(Z_OK, false), Ok(()));
        assert_eq!(pieces.answer(Z_OK), Z_ERR_TRANSPORT_TX_FAILED, "the first");
        assert_eq!(pieces.came_to(ZEXT_ERR_BUSY, false), Err(ZEXT_ERR_BUSY));
        assert_eq!(pieces.answer(ZEXT_ERR_BUSY), ZEXT_ERR_BUSY, "it stopped");
    }
}
