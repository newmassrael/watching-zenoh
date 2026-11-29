// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the lane of a data stream (`crate::plain_push`) reads of a Push by hand: its envelope (the
//! header, the key and the Push's own chain, judged as it is decoded) and a plain Put's inline
//! payload. Every record is otherwise read by its generated read with the crate's chain hook; the
//! lane reads these parts alone because what it keeps of a record ends at the body's header, where
//! no generated read stops.
//!
//! What each reads, and how it refuses what it does not, is the generated codec's, error for
//! error: the tests of the Push reader and of the plain lane hold it to the codec over every shape
//! and over damaged and cut bytes.

use sce_forge_runtime::codec::{Bounded, CodecError, ListView, SceCursor};
use wz_codecs::ext_entry::{ExtEntryView, ExtEntryWalk};
use wz_codecs::wireexpr::WireexprViewVariant;

use crate::ext_admit::{ExtAdmission, ExtCarrier};

/// The `N` flag of the header of a record that names a key: a key suffix follows the id.
const FLAG_N: u8 = 0x20;
/// The `M` flag of the header of a record that names a key: the id is in the sender's mapping,
/// the codec's `WireexprLocal` arm.
const FLAG_M: u8 = 0x40;
/// The `Z` flag of a record's header: an extension chain follows.
pub(super) const FLAG_Z: u8 = 0x80;
/// The longest key suffix the codec reads (`WireexprLocal` and `WireexprNonlocal`).
const SUFFIX_MAX: u64 = 65_535;
/// The longest inline payload the codec reads (`MsgPut`).
const PAYLOAD_MAX: u64 = 4_294_967_295;

/// The next byte, read past.
#[inline(always)]
pub(super) fn byte(cursor: &mut SceCursor<'_>) -> Result<u8, CodecError> {
    let byte = cursor.peek_u8()?;
    cursor.advance(1)?;
    Ok(byte)
}

/// A `vle_u64` field: one byte read here, any longer number by the runtime's reader, which
/// answers for it what the codec answers.
#[inline(always)]
pub(super) fn vle_u64(cursor: &mut SceCursor<'_>) -> Result<u64, CodecError> {
    match cursor.peek_u8() {
        Ok(byte) if byte & 0x80 == 0 => {
            cursor.advance(1)?;
            Ok(u64::from(byte))
        }
        _ => cursor.read_vle_u64(),
    }
}

/// A `vle_u64` field: one byte read here, any longer number by the runtime's reader, which
/// answers for it what the codec answers.
#[inline(always)]
fn vle_u64(cursor: &mut SceCursor<'_>) -> Result<u64, CodecError> {
    match cursor.peek_u8() {
        Ok(byte) if byte & 0x80 == 0 => {
            cursor.advance(1)?;
            Ok(u64::from(byte))
        }
        _ => cursor.read_vle_u64(),
    }
}

/// A `vle_u16` field, as `vle_u64` reads one.
#[inline(always)]
fn vle_u16(cursor: &mut SceCursor<'_>) -> Result<u16, CodecError> {
    match cursor.peek_u8() {
        Ok(byte) if byte & 0x80 == 0 => {
            cursor.advance(1)?;
            Ok(u16::from(byte))
        }
        _ => cursor.read_vle_u16(),
    }
}

/// The admission rule over a chain read one entry at a time: what
/// [`judge_ext_entries`](crate::ext_admit::judge_ext_entries) answers for the whole chain, its
/// first offender, without a second walk of the chain to find it. Each entry goes through the
/// rule's inline screen and, when the screen cannot pass it, the rule's one body
/// (`crate::ext_admit::judge_one`).
pub(super) struct Judge {
    carrier: ExtCarrier,
    /// The first offender of the entries judged so far, or `Admissible`.
    pub(super) verdict: ExtAdmission,
}

impl Judge {
    /// The rule of `carrier`, before any entry is judged.
    pub(super) fn new(carrier: ExtCarrier) -> Self {
        Self {
            carrier,
            verdict: ExtAdmission::Admissible,
        }
    }

    /// The next entry: its header, and the body of an extension the carrier declares.
    fn entry(&mut self, entry: &ExtEntryView<'_>) {
        if self.verdict == ExtAdmission::Admissible {
            self.verdict = crate::ext_admit::judge_one(self.carrier, entry)
                .unwrap_or(ExtAdmission::Admissible);
        }
    }
}

/// The extension chain at the cursor, to the entry whose `Z` flag is clear, as the list the
/// codec's view holds it as: the bytes from its first entry to the end of the frame, and how many
/// entries it has. Each entry is judged in order as it is decoded.
pub(super) fn read_chain<'f>(
    cursor: &mut SceCursor<'f>,
    judge: &mut Judge,
) -> Result<Bounded<ListView<'f, ExtEntryWalk, 0>, { usize::MAX }, 1>, CodecError> {
    let rest = cursor.peek_slice(cursor.remaining())?;
    let mut count: u32 = 0;
    loop {
        let entry = ExtEntryView::decode(cursor)?;
        judge.entry(&entry);
        // An entry is a byte at least, so no frame holds `u32::MAX` of them.
        count = count.saturating_add(1);
        if !entry.z() {
            break;
        }
    }
    Bounded::new(ListView::new(rest, count, [])).ok_or(CodecError::TooManyElements)
}

/// The key of a Push whose header is `header`: its id, and with `N` its suffix, in the arm its `M`
/// flag names. Held in place in the plain lane's envelope read, so it reads its key with no call.
#[inline(always)]
pub(super) fn read_key<'f>(
    cursor: &mut SceCursor<'f>,
    header: u8,
    out: &mut WireexprViewVariant<'f>,
) -> Result<(), CodecError> {
    let id = vle_u16(cursor)?;
    let (suffix_len, suffix) = if header & FLAG_N != 0 {
        let length = vle_u64(cursor)?;
        if length > SUFFIX_MAX {
            return Err(CodecError::LengthOutOfRange);
        }
        // At most `SUFFIX_MAX`, which every `usize` holds.
        let length_bytes = length as usize;
        let text = core::str::from_utf8(cursor.peek_slice(length_bytes)?)
            .map_err(|_| CodecError::InvalidUtf8)?;
        cursor.advance(length_bytes)?;
        (
            Some(length),
            Some(Bounded::new(text).ok_or(CodecError::LengthOutOfRange)?),
        )
    } else {
        (None, None)
    };
    *out = if header & FLAG_M != 0 {
        WireexprViewVariant::WireexprLocal(wz_codecs::wireexpr_local::WireexprLocal {
            id,
            suffix_len,
            suffix,
        })
    } else {
        WireexprViewVariant::WireexprNonlocal(wz_codecs::wireexpr_nonlocal::WireexprNonlocal {
            id,
            suffix_len,
            suffix,
        })
    };
    Ok(())
}

/// The payload of a Put that carries it inline: its length, and that many bytes, where they lie.
#[inline(always)]
pub(crate) fn read_payload<'f>(cursor: &mut SceCursor<'f>) -> Result<(u64, &'f [u8]), CodecError> {
    let length = vle_u64(cursor)?;
    if length > PAYLOAD_MAX {
        return Err(CodecError::LengthOutOfRange);
    }
    let length_bytes = usize::try_from(length).map_err(|_| CodecError::NeedMoreBytes)?;
    let payload = cursor.peek_slice(length_bytes)?;
    cursor.advance(length_bytes)?;
    Ok((length, payload))
}
