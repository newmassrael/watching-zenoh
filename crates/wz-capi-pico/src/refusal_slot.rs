// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The slot a wz door writes the reason of its refusal in: a string the program hands it room for
//! and drops.
//!
//! Every function reaches the core through `z_string_*` alone and holds no state of it, so both
//! libraries compile this file for themselves: the core, for the segment sender it runs, and the
//! doors' library (`scripts/lib/layer_direction_gate.py`'s `BOUNDARY_TOOLKIT`).

use alloc::string::String;
use core::ffi::c_char;

use wz_session_core::bounded::CapacityFull;
use wz_session_core::try_sentence;

use crate::abi::z_owned_string_t;
use crate::bytes::{z_internal_string_null, z_string_copy_from_substr};
use crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
#[cfg(any(
    feature = "segment-sender",
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "message-catalog",
    feature = "instance-key"
))]
use crate::result::{ZResult, Z_ERR_CONFIG_INVALID_VALUE};

/// What a reason cut to fit reads where its middle was.
const CUT: &str = "...";

/// The fewest bytes a reason is cut to: below it nothing would be told.
const LEAST: usize = 32;

/// Write the gravestone into the caller's refusal slot, when it gave one.
///
/// # Safety
/// `out` is null or writable for a `z_owned_string_t`.
pub(crate) unsafe fn clear_refusal(out: *mut z_owned_string_t) {
    z_internal_string_null(out);
}

/// Tell the caller's refusal by `rule`, a sentence of the image, when it gave a slot for one: a
/// string that describes the sentence where it lies. It takes no block, so a refusal is told when
/// the pools have none left, and one thread may tell what another drops: neither touches them.
///
/// # Safety
/// `out` is null or writable for a `z_owned_string_t`.
#[cfg(any(
    feature = "segment-sender",
    feature = "e2e-sender",
    feature = "message-payload",
    feature = "transfer-endpoint",
    feature = "replay-cache",
    all(
        feature = "message-catalog",
        any(feature = "e2e-receiver", feature = "e2e-supervision")
    )
))]
// Out of line: each rule a door refuses by inlined the making of the string over again.
#[cold]
#[inline(never)]
pub(crate) unsafe fn tell_refusal(out: *mut z_owned_string_t, rule: &'static core::ffi::CStr) {
    // A null slot is refused and nothing else is.
    let _ = crate::ffi::aside(|| {
        crate::bytes::z_string_from_str(out, rule.as_ptr().cast_mut(), None, core::ptr::null_mut())
    });
}

/// Write `text` as the caller's refusal, when it gave a slot for one: a string the core's
/// `z_string_*` made, which the program drops with them. It is for what the program wrote and a
/// handle was to be made of, whose place and names a fixed sentence cannot tell; a call on a handle
/// tells its refusal by `tell_refusal`.
///
/// A string's bytes lie in a block of the process's pools, the largest of which holds a message
/// and not any text: a reason that quotes what the program wrote (a name of kilobytes in a JSON
/// pointer) can be longer than every block, or than every one left free. It is then written cut in
/// its middle, halved until a block holds it: its head names the rule and its tail the reason.
///
/// # Safety
/// `out` is null or writable for a `z_owned_string_t`.
pub(crate) unsafe fn write_refusal(out: *mut z_owned_string_t, text: &str) {
    if out.is_null() || copy(out, text) {
        return;
    }
    let mut room = text.len() / 2;
    while room >= LEAST && !cut_to(text, room).is_ok_and(|cut| copy(out, &cut)) {
        room /= 2;
    }
}

/// Refuse what the program wrote for `why`, told after `heading`, by the code a door answers with:
/// a document that is refused, its reason in the slot, or a heap that has no room, which says
/// nothing of the document and leaves the slot as it was. The heap may have refused the reading of
/// it (`no_room`), or the sentence that would tell why it is refused.
///
/// # Safety
/// `out` is null or writable for a `z_owned_string_t`.
#[cfg(any(
    feature = "segment-sender",
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "message-catalog",
    feature = "instance-key"
))]
#[cold]
#[inline(never)]
pub(crate) unsafe fn refuse_document(
    out: *mut z_owned_string_t,
    heading: &str,
    why: &dyn wz_session_core::text_out::Pieces,
    no_room: bool,
) -> ZResult {
    if no_room {
        return Z_ERR_SYSTEM_OUT_OF_MEMORY;
    }
    let mut told = wz_session_core::text_out::HeapText::new();
    wz_session_core::put_pieces!(&mut told, heading);
    why.put_to(&mut told);
    refuse_told(out, told.finish())
}

/// Refuse what the program wrote for the reason `told`, or by the heap's refusal of the room it is
/// told in.
///
/// # Safety
/// As [`refuse_document`]'s.
#[cfg(any(
    feature = "segment-sender",
    feature = "e2e-sender",
    feature = "e2e-receiver",
    feature = "message-catalog",
    feature = "instance-key"
))]
pub(crate) unsafe fn refuse_told(
    out: *mut z_owned_string_t,
    told: Result<String, CapacityFull<()>>,
) -> ZResult {
    match told {
        Ok(text) => {
            write_refusal(out, &text);
            Z_ERR_CONFIG_INVALID_VALUE
        }
        Err(_) => Z_ERR_SYSTEM_OUT_OF_MEMORY,
    }
}

/// Whether `text` was copied into `out`, which is left null when it was not.
unsafe fn copy(out: *mut z_owned_string_t, text: &str) -> bool {
    // The copy refuses only a null slot, a null text with a length, and a text no block holds.
    crate::ffi::aside(|| z_string_copy_from_substr(out, text.as_ptr().cast::<c_char>(), text.len()))
        != Z_ERR_SYSTEM_OUT_OF_MEMORY
}

/// The start and the end of `text`, in at most `room` bytes with the mark of the cut between
/// them, each cut at a character.
fn cut_to(text: &str, room: usize) -> Result<String, CapacityFull<()>> {
    let half = room.saturating_sub(CUT.len()) / 2;
    let head = text.floor_char_boundary(half);
    let tail = text.ceil_char_boundary(text.len().saturating_sub(half));
    try_sentence![
        text.get(..head).unwrap_or_default(),
        CUT,
        text.get(tail..).unwrap_or_default()
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytes::{
        z_internal_string_check, z_string_data, z_string_drop, z_string_len, z_string_loan,
        z_string_move,
    };

    /// The text of a slot `write_refusal` wrote, which is dropped; `None` for the gravestone.
    unsafe fn taken(slot: &mut z_owned_string_t) -> Option<String> {
        if !z_internal_string_check(slot) {
            return None;
        }
        let text = z_string_loan(slot);
        let bytes =
            core::slice::from_raw_parts(z_string_data(text).cast::<u8>(), z_string_len(text));
        let read = String::from(core::str::from_utf8(bytes).expect("a refusal is UTF-8"));
        z_string_drop(z_string_move(slot));
        Some(read)
    }

    /// A reason no block of the pools holds is told all the same, by its start and its end.
    /// Turned red by writing the whole text alone.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_reason_longer_than_any_block_is_told_cut() {
        let text = ["rule at /", &"n".repeat(1 << 22), ": the reason"].concat();
        // SAFETY: a local slot the helpers may write, dropped by `taken`.
        unsafe {
            let mut slot: z_owned_string_t = core::mem::zeroed();
            write_refusal(&mut slot, &text);
            let told = taken(&mut slot).expect("a refusal with a reason leaves a reason");
            assert!(told.starts_with("rule at /nnn"), "{}", told.len());
            assert!(told.ends_with("nnn: the reason"), "{}", told.len());
        }
    }

    /// A reason that fits is told whole in a string of the core's, no slot is written to when none
    /// is given, and a cleared slot is the gravestone whatever word it held.
    #[test]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_reason_that_fits_is_told_whole() {
        // SAFETY: as above; a null slot is one the helpers do not touch.
        unsafe {
            let mut slot: z_owned_string_t = core::mem::zeroed();
            write_refusal(&mut slot, "rule at /a: the reason");
            assert_eq!(taken(&mut slot).as_deref(), Some("rule at /a: the reason"));
            core::ptr::write_bytes(&mut slot, 0xa5, 1);
            clear_refusal(&mut slot);
            assert_eq!(taken(&mut slot), None);
            write_refusal(core::ptr::null_mut(), "nowhere");
            clear_refusal(core::ptr::null_mut());
        }
    }

    /// A sentence of the image is told where it lies, to a slot that is given one, and dropping it
    /// leaves the sentence. Turned red by telling a copy of it.
    #[test]
    #[cfg(any(
        feature = "segment-sender",
        feature = "e2e-sender",
        feature = "message-payload",
        feature = "transfer-endpoint",
        feature = "replay-cache",
        all(
            feature = "message-catalog",
            any(feature = "e2e-receiver", feature = "e2e-supervision")
        )
    ))]
    #[cfg_attr(
        all(miri, wz_additional_library),
        ignore = "the door reaches a C import of the core library here, which the \
                  interpreter does not call"
    )]
    fn a_sentence_of_the_image_is_told_where_it_lies() {
        let rule = c"the rule that refuses";
        // SAFETY: as above.
        unsafe {
            let mut slot: z_owned_string_t = core::mem::zeroed();
            for _ in 0..2 {
                tell_refusal(&mut slot, rule);
                assert_eq!(z_string_data(z_string_loan(&slot)), rule.as_ptr());
                assert_eq!(taken(&mut slot).as_deref(), Some("the rule that refuses"));
            }
            tell_refusal(core::ptr::null_mut(), rule);
        }
    }

    /// A cut keeps both ends within its room and splits no character. Turned red by a cut at a
    /// byte count alone, which a text of wider characters has none of.
    #[test]
    fn a_cut_keeps_both_ends_and_splits_no_character() {
        let cut_to = |text, room| cut_to(text, room).expect("room for the cut");
        assert_eq!(cut_to("abcdefghij", 7), "ab...ij");
        assert_eq!(cut_to("abcdefghij", 0), "...");
        // Each character is three bytes, so a half of four holds one.
        assert_eq!(
            cut_to("\u{ac00}\u{ac01}\u{ac02}", 11),
            "\u{ac00}...\u{ac02}"
        );
        for room in 0..40 {
            let cut = cut_to(
                "rule at /\u{ac00}\u{ac01}/\u{1f600}: why it is refused",
                room,
            );
            assert!(cut.len() <= room.max(CUT.len()), "{room}: {cut}");
        }
    }
}
