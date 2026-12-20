// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The codec's half of the outbound buffer seam: what lays out one network message
//! ([`WireWrite`]) and the count of what it lays out. The parent module re-exports every item
//! here, so callers name them under `crate::tx_buf`.
//!
//! A module of its own because the size ledger places a byte by the file of its source line
//! (`deploy/size_ledger.json`): the writer of a message and its count are the codec's, as
//! zenoh-pico's message encoders are.

use sce_forge_runtime::codec::CodecError;

use super::Layout;

/// What lays out one network message: the writer a send hands its dispatch, as a trait
/// object of its own and not `dyn Fn`, whose table would also hold the closure's `FnMut` and
/// `FnOnce` shims, each of which can carry another copy of the writer's body. Every closure that
/// writes a message is one, so a writer is still written as a closure.
pub trait WireWrite {
    /// Lay the message out next in `out`, or refuse it with the codec's error. Called through
    /// the trait object's `write_body`. Whether it fitted is not the writer's to ask: the layout
    /// is asked once, by whoever made it.
    fn write_wire(&self, out: &mut Layout<'_>) -> Result<(), CodecError>;
}

impl<F> WireWrite for F
where
    F: Fn(&mut Layout<'_>) -> Result<(), CodecError>,
{
    fn write_wire(&self, out: &mut Layout<'_>) -> Result<(), CodecError> {
        self(out)
    }
}

impl dyn WireWrite + '_ {
    /// Lay the message out next in `out`, or refuse it. Every call of a writer handed over is this
    /// one line, so the stack bound's rule for the call through the writer's table claims it by
    /// its place here (`deploy/stack_call_contracts.json`, `tx-encoder`).
    #[inline(always)]
    pub fn write_body(&self, out: &mut Layout<'_>) -> Result<(), CodecError> {
        self.write_wire(out)
    }
}

/// The bytes `encode` writes, counted with nothing written: the length a send
/// asks its link to lend for a message whose encoder is the one its dispatch then runs. Zero for
/// a message the encoder refuses, which the dispatch's own run refuses with the same error.
pub fn encoded_len(encode: &dyn WireWrite) -> usize {
    try_encoded_len(encode).unwrap_or(0)
}

/// [`encoded_len`] with the encoder's refusal kept: the length a chain's frames are counted from
/// before it is sent (`frame_encode::chain_frames`), where a message its encoder refuses is
/// answered with that error.
///
/// Kept out of line: it is the one count both forms share, and inlined it would be compiled
/// again into each.
#[inline(never)]
pub fn try_encoded_len(encode: &dyn WireWrite) -> Result<usize, CodecError> {
    let mut count = Layout::count();
    encode.write_body(&mut count)?;
    Ok(count.counted())
}

/// Write the message `body` writes into `into`, from its front: how many bytes it took, or
/// `None` where they do not fit or its encoder refuses the message. What a message that waits to
/// be framed later is kept as, written again from where it waits by [`kept_body`].
pub fn write_body_into(body: &dyn WireWrite, into: &mut [u8]) -> Option<usize> {
    super::over_slice(into, |out| body.write_body(out)).ok()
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
    use super::{encoded_len, try_encoded_len, WireWrite};
    use crate::tx_buf::{over_slice, Layout};
    use sce_forge_runtime::codec::CodecError;

    #[test]
    fn the_encoded_length_is_what_the_encoder_writes_and_zero_for_a_refusal() {
        let written = encoded_len(&|out: &mut Layout<'_>| {
            out.byte(0x7f);
            out.bytes(&[0u8; 300]);
            Ok(())
        });
        assert_eq!(written, 301);
        // A refusal after a byte was written still counts as nothing.
        let refused = encoded_len(&|out: &mut Layout<'_>| {
            out.byte(1);
            Err(CodecError::LengthOutOfRange)
        });
        assert_eq!(refused, 0);
        assert_eq!(
            encoded_len(&|_: &mut Layout<'_>| Ok::<(), CodecError>(())),
            0
        );
    }

    #[test]
    fn the_tried_length_keeps_the_encoders_refusal() {
        let written = try_encoded_len(&|out: &mut Layout<'_>| {
            out.byte(0x7f);
            out.bytes(&[0u8; 300]);
            Ok(())
        });
        assert_eq!(written, Ok(301));
        let refused = try_encoded_len(&|out: &mut Layout<'_>| {
            out.byte(1);
            Err(CodecError::LengthOutOfRange)
        });
        assert_eq!(refused, Err(CodecError::LengthOutOfRange));
        assert_eq!(
            try_encoded_len(&|_: &mut Layout<'_>| Ok::<(), CodecError>(())),
            Ok(0)
        );
    }

    /// A writer handed over as a [`WireWrite`] writes what its closure writes and refuses what its
    /// closure refuses. Turned red by the blanket writer calling anything but the closure it holds.
    #[test]
    fn a_writer_handed_over_writes_what_its_closure_writes() {
        let write = |out: &mut Layout<'_>| {
            out.byte(0x5d);
            out.bytes(&[1, 2, 3]);
            Ok(())
        };
        let writer: &dyn WireWrite = &write;
        let mut storage = [0u8; 8];
        let len =
            over_slice(&mut storage, |out| writer.write_body(out)).expect("the writer writes");
        assert_eq!(storage[..len], [0x5d, 1, 2, 3]);
        let refuse = |_: &mut Layout<'_>| Err::<(), CodecError>(CodecError::LengthOutOfRange);
        assert_eq!(
            over_slice(&mut storage, |out| (&refuse as &dyn WireWrite)
                .write_body(out)),
            Err(CodecError::LengthOutOfRange)
        );
    }
}

#[cfg(test)]
mod kept_tests {
    use super::{kept_body, write_body_into};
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
        let len = write_body_into(&write, &mut room).expect("it fits");
        assert_eq!(&room[..len], &[0x5d, 1, 2, 3]);
        let mut again = [0u8; 8];
        {
            let kept = kept_body(&room[..len]);
            assert_eq!(write_body_into(&kept, &mut again), Some(4));
        }
        assert_eq!(&again[..4], &[0x5d, 1, 2, 3]);
        let mut short = [0u8; 3];
        assert_eq!(
            write_body_into(&write, &mut short),
            None,
            "a message past its room is not kept"
        );
        let refuse = |_: &mut Layout<'_>| Err::<(), CodecError>(CodecError::LengthOutOfRange);
        assert_eq!(write_body_into(&refuse, &mut room), None);
    }
}
