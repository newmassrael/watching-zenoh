// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The codec's half of the outbound buffer seam: what lays out one network message
//! ([`WireWriter`]) and the count of what it lays out. The parent module re-exports every item
//! here, so callers name them under `crate::tx_buf`.
//!
//! A module of its own because the size ledger places a byte by the file of its source line
//! (`deploy/size_ledger.json`): the writer of a message and its count are the codec's, as
//! zenoh-pico's message encoders are.

use sce_forge_runtime::codec::CodecError;

use super::Layout;

crate::thin_fn! {
    /// What lays out one network message: the writer a send hands its dispatch, a closure's
    /// address and the one function that calls it, so the image holds no table for it. A writer
    /// is written as a closure where the message is sent (a message's own writer is one call in
    /// it) and handed over by value. The closure lays the message out next in its `out`, or
    /// refuses it with the codec's error; whether it fitted is not the writer's to ask: the layout
    /// is asked once, by whoever made it.
    pub struct WireWriter: Fn(out: &mut Layout<'_>) -> Result<(), CodecError>;
}

/// The bytes `encode` writes, counted with nothing written: the length a send
/// asks its link to lend for a message whose encoder is the one its dispatch then runs. Zero for
/// a message the encoder refuses, which the dispatch's own run refuses with the same error.
pub fn encoded_len(encode: WireWriter<'_>) -> usize {
    try_encoded_len(encode).unwrap_or(0)
}

/// [`encoded_len`] with the encoder's refusal kept: the length a chain's frames are counted from
/// before it is sent (`frame_encode::chain_frames`), where a message its encoder refuses is
/// answered with that error.
///
/// Kept out of line: it is the one count both forms share, and inlined it would be compiled
/// again into each.
#[inline(never)]
pub fn try_encoded_len(encode: WireWriter<'_>) -> Result<usize, CodecError> {
    let mut count = Layout::count();
    encode.call(&mut count)?;
    Ok(count.counted())
}

/// Write the message `body` writes into `into`, from its front: how many bytes it took, or
/// `None` where they do not fit or its encoder refuses the message. What a message that waits to
/// be framed later is kept as, written again from where it waits by [`kept_body`].
pub fn write_body_into(body: WireWriter<'_>, into: &mut [u8]) -> Option<usize> {
    super::over_slice(into, |out| body.call(out)).ok()
}

/// The writer of a message kept as its bytes ([`write_body_into`]): it writes them as they are.
pub fn kept_body(bytes: &[u8]) -> impl Fn(&mut Layout<'_>) -> Result<(), CodecError> + '_ {
    move |out| {
        out.bytes(bytes);
        Ok(())
    }
}

#[cfg(all(test, any(feature = "transport-tx-lend", not(feature = "alloc"))))]
mod tests {
    use super::{encoded_len, try_encoded_len, WireWriter};
    use crate::tx_buf::{over_slice, Layout};
    use sce_forge_runtime::codec::CodecError;

    #[test]
    fn the_encoded_length_is_what_the_encoder_writes_and_zero_for_a_refusal() {
        let written = encoded_len(WireWriter::new(&|out: &mut Layout<'_>| {
            out.byte(0x7f);
            out.bytes(&[0u8; 300]);
            Ok(())
        }));
        assert_eq!(written, 301);
        // A refusal after a byte was written still counts as nothing.
        let refused = encoded_len(WireWriter::new(&|out: &mut Layout<'_>| {
            out.byte(1);
            Err(CodecError::LengthOutOfRange)
        }));
        assert_eq!(refused, 0);
        assert_eq!(
            encoded_len(WireWriter::new(&|_: &mut Layout<'_>| Ok(()))),
            0
        );
    }

    #[test]
    fn the_tried_length_keeps_the_encoders_refusal() {
        let written = try_encoded_len(WireWriter::new(&|out: &mut Layout<'_>| {
            out.byte(0x7f);
            out.bytes(&[0u8; 300]);
            Ok(())
        }));
        assert_eq!(written, Ok(301));
        let refused = try_encoded_len(WireWriter::new(&|out: &mut Layout<'_>| {
            out.byte(1);
            Err(CodecError::LengthOutOfRange)
        }));
        assert_eq!(refused, Err(CodecError::LengthOutOfRange));
        assert_eq!(
            try_encoded_len(WireWriter::new(&|_: &mut Layout<'_>| Ok(()))),
            Ok(0)
        );
    }

    /// A writer handed over as a [`WireWriter`] writes what its closure writes and refuses what its
    /// closure refuses, through each of its copies. Turned red by a writer that calls anything but
    /// the closure it was made of.
    #[test]
    fn a_writer_handed_over_writes_what_its_closure_writes() {
        let write = |out: &mut Layout<'_>| {
            out.byte(0x5d);
            out.bytes(&[1, 2, 3]);
            Ok(())
        };
        let writer = WireWriter::new(&write);
        let copy = writer;
        let mut storage = [0u8; 8];
        let len = over_slice(&mut storage, |out| writer.call(out)).expect("the writer writes");
        assert_eq!(storage[..len], [0x5d, 1, 2, 3]);
        let mut again = [0u8; 8];
        let len = over_slice(&mut again, |out| copy.call(out)).expect("its copy writes");
        assert_eq!(again[..len], [0x5d, 1, 2, 3]);
        let refuse = |_: &mut Layout<'_>| Err::<(), CodecError>(CodecError::LengthOutOfRange);
        let refusing = WireWriter::new(&refuse);
        assert_eq!(
            over_slice(&mut storage, |out| refusing.call(out)),
            Err(CodecError::LengthOutOfRange)
        );
    }
}

#[cfg(test)]
mod kept_tests {
    use super::{kept_body, write_body_into, WireWriter};
    use crate::tx_buf::Layout;
    use sce_forge_runtime::codec::CodecError;

    /// A message kept as its bytes is written again as the same bytes, and one that does not fit
    /// the room it is kept in, or that its encoder refuses, is not kept. Turned red by a keep that
    /// writes past its room or cuts the message, or a kept writer that writes other bytes than it
    /// was given.
    #[test]
    fn a_kept_message_writes_again_as_the_bytes_it_was_kept_as() {
        let write = |out: &mut Layout<'_>| {
            out.byte(0x5d);
            out.bytes(&[1, 2, 3]);
            Ok(())
        };
        let mut room = [0u8; 8];
        let len = write_body_into(WireWriter::new(&write), &mut room).expect("it fits");
        assert_eq!(&room[..len], &[0x5d, 1, 2, 3]);
        let mut again = [0u8; 8];
        {
            let kept = kept_body(&room[..len]);
            assert_eq!(write_body_into(WireWriter::new(&kept), &mut again), Some(4));
        }
        assert_eq!(&again[..4], &[0x5d, 1, 2, 3]);
        let mut short = [0u8; 3];
        assert_eq!(
            write_body_into(WireWriter::new(&write), &mut short),
            None,
            "a message past its room is not kept"
        );
        let refuse = |_: &mut Layout<'_>| Err::<(), CodecError>(CodecError::LengthOutOfRange);
        assert_eq!(write_body_into(WireWriter::new(&refuse), &mut room), None);
    }
}
