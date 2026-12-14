// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The codec's half of the outbound buffer seam: what writes one network message into a sink
//! ([`WireWrite`]) and the count of what it writes. The buffers it writes into and the sink's
//! byte writes are the parent module's, which re-exports every item here, so callers name them
//! under `crate::tx_buf`.
//!
//! A module of its own because the size ledger places a byte by the file of its source line
//! (`deploy/size_ledger.json`): the buffers and the sink are counted with the language's
//! support, as zenoh-pico's buffer primitives are, and the writer of a message and its count with
//! the codec, as zenoh-pico's message encoders are.

use sce_forge_runtime::codec::CodecError;

use super::TxSink;
#[cfg(any(feature = "transport-tx-lend", not(feature = "alloc")))]
use super::{CountTxBuf, TxBuf};

/// What writes one network message into a sink: the writer a send hands its dispatch, as a trait
/// object of its own and not `dyn Fn`, whose table would also hold the closure's `FnMut` and
/// `FnOnce` shims, each of which can carry another copy of the writer's body. Every closure that
/// writes a message is one, so a writer is still written as a closure.
pub trait WireWrite {
    /// Write the message into `sink`, or refuse it with the codec's error. Called through the
    /// trait object's `write_body`.
    fn write_wire(&self, sink: &mut TxSink<'_>) -> Result<(), CodecError>;

    /// Lay the message whole into `room` from `at`, the bytes [`Self::write_wire`] writes, each
    /// stored where it lies under one proof of the room: where it ends in `room`. `None` for a
    /// message with no such form, and for one the room does not hold; the sender then writes it
    /// with [`Self::write_wire`], which says why a message it refuses is refused. What was laid
    /// of `room` past `at` is then no message. Called through the trait object's `lay_body`.
    fn lay(&self, room: &mut [u8], at: usize) -> Option<usize> {
        let _ = (room, at);
        None
    }
}

impl<F> WireWrite for F
where
    F: Fn(&mut TxSink<'_>) -> Result<(), CodecError>,
{
    fn write_wire(&self, sink: &mut TxSink<'_>) -> Result<(), CodecError> {
        self(sink)
    }
}

impl dyn WireWrite + '_ {
    /// Write the message into `sink`, or refuse it. Every call of a writer handed over is this
    /// one line, so the stack bound's rule for the call through the writer's table claims it by
    /// its place here (`deploy/stack_call_contracts.json`, `tx-encoder`).
    #[inline(always)]
    pub fn write_body(&self, sink: &mut TxSink<'_>) -> Result<(), CodecError> {
        self.write_wire(sink)
    }

    /// Lay the message into `room` from `at` ([`WireWrite::lay`]): where it ends, or `None`.
    /// Every call of a handed writer's lay is this one line, as every write is `write_body`'s
    /// (`deploy/stack_call_contracts.json`, `tx-layer`).
    #[inline(always)]
    pub fn lay_body(&self, room: &mut [u8], at: usize) -> Option<usize> {
        self.lay(room, at)
    }
}

/// `body` as the closure a generic frame writer takes: one closure type for every writer handed
/// over as a [`WireWrite`], so each such frame writer is compiled once for all of them and not
/// once per call site.
#[inline(always)]
pub fn wire_body<'a>(
    body: &'a dyn WireWrite,
) -> impl Fn(&mut TxSink<'_>) -> Result<(), CodecError> + 'a {
    move |sink| body.write_body(sink)
}

/// The bytes `encode` writes, counted with nothing written ([`CountTxBuf`](crate::tx_buf::CountTxBuf)): the length a send
/// asks its link to lend for a message whose encoder is the one its dispatch then runs. Zero for
/// a message the encoder refuses, which the dispatch's own run refuses with the same error.
///
/// Present where the encoders write through `dyn TxBuf` ([`EncodeBuf`](crate::tx_buf::EncodeBuf)), which is what lets one
/// compiled encoder serve the count and the slot.
#[cfg(any(feature = "transport-tx-lend", not(feature = "alloc")))]
pub fn encoded_len(encode: &dyn WireWrite) -> usize {
    try_encoded_len(encode).unwrap_or(0)
}

/// [`encoded_len`] with the encoder's refusal kept: the length a chain's frames are counted from
/// before it is sent (`frame_encode::chain_frames`), where a message its encoder refuses is
/// answered with that error.
///
/// Kept out of line: it is the one count both forms share, and inlined it would be compiled
/// again into each.
#[cfg(any(feature = "transport-tx-lend", not(feature = "alloc")))]
#[inline(never)]
pub fn try_encoded_len(encode: &dyn WireWrite) -> Result<usize, CodecError> {
    let mut count = CountTxBuf::new();
    encode.write_body(&mut TxSink::new(&mut count))?;
    Ok(count.len())
}

/// Write the message `body` writes into `into`, from its front: how many bytes it took, or
/// `None` where they do not fit or its encoder refuses the message. What a message that waits to
/// be framed later is kept as, written again from where it waits by [`kept_body`].
pub fn write_body_into(body: &dyn WireWrite, into: &mut [u8]) -> Option<usize> {
    #[cfg(any(feature = "transport-tx-lend", not(feature = "alloc")))]
    {
        let mut buf = super::SliceTxBuf::new(into);
        body.write_body(&mut TxSink::new(&mut buf)).ok()?;
        Some(buf.len())
    }
    // A build whose encoders write a vector writes one, and keeps its bytes.
    #[cfg(all(not(feature = "transport-tx-lend"), feature = "alloc"))]
    {
        let mut bytes = alloc::vec::Vec::new();
        body.write_body(&mut TxSink::new(&mut bytes)).ok()?;
        into.get_mut(..bytes.len())?.copy_from_slice(&bytes);
        Some(bytes.len())
    }
}

/// The writer of a message kept as its bytes ([`write_body_into`]): it writes them as they are.
pub fn kept_body(bytes: &[u8]) -> impl Fn(&mut TxSink<'_>) -> Result<(), CodecError> + '_ {
    move |sink| sce_forge_runtime::codec::SceSink::write_bytes(sink, bytes)
}

#[cfg(all(test, any(feature = "transport-tx-lend", not(feature = "alloc"))))]
mod tests {
    use super::{encoded_len, try_encoded_len, wire_body, WireWrite};
    use crate::tx_buf::{SliceTxBuf, TxBuf, TxSink};
    use sce_forge_runtime::codec::{CodecError, SceSink};

    #[test]
    fn the_encoded_length_is_what_the_encoder_writes_and_zero_for_a_refusal() {
        let written = encoded_len(&|sink: &mut TxSink<'_>| {
            sink.write_u8(0x7f)?;
            sink.write_bytes(&[0u8; 300])
        });
        assert_eq!(written, 301);
        // A refusal after a byte was written still counts as nothing.
        let refused = encoded_len(&|sink: &mut TxSink<'_>| {
            sink.write_u8(1)?;
            Err(CodecError::LengthOutOfRange)
        });
        assert_eq!(refused, 0);
        assert_eq!(
            encoded_len(&|_: &mut TxSink<'_>| Ok::<(), CodecError>(())),
            0
        );
    }

    #[test]
    fn the_tried_length_keeps_the_encoders_refusal() {
        let written = try_encoded_len(&|sink: &mut TxSink<'_>| {
            sink.write_u8(0x7f)?;
            sink.write_bytes(&[0u8; 300])
        });
        assert_eq!(written, Ok(301));
        let refused = try_encoded_len(&|sink: &mut TxSink<'_>| {
            sink.write_u8(1)?;
            Err(CodecError::LengthOutOfRange)
        });
        assert_eq!(refused, Err(CodecError::LengthOutOfRange));
        assert_eq!(
            try_encoded_len(&|_: &mut TxSink<'_>| Ok::<(), CodecError>(())),
            Ok(0)
        );
    }

    /// A writer handed over as a [`WireWrite`], whole or as the closure `wire_body` makes of it,
    /// writes what its closure writes and refuses what its closure refuses. Turned red by the
    /// blanket writer or `wire_body` calling anything but the closure it holds.
    #[test]
    fn a_writer_handed_over_writes_what_its_closure_writes() {
        let write = |sink: &mut TxSink<'_>| {
            sink.write_u8(0x5d)?;
            sink.write_bytes(&[1, 2, 3])
        };
        let writer: &dyn WireWrite = &write;
        let mut storage = [0u8; 8];
        let mut buf = SliceTxBuf::new(&mut storage);
        writer
            .write_body(&mut TxSink::new(&mut buf))
            .expect("the writer writes");
        assert_eq!(buf.as_slice(), &[0x5d, 1, 2, 3]);
        let mut storage = [0u8; 8];
        let mut buf = SliceTxBuf::new(&mut storage);
        wire_body(writer)(&mut TxSink::new(&mut buf)).expect("the closure writes");
        assert_eq!(
            buf.as_slice(),
            &[0x5d, 1, 2, 3],
            "the closure of the writer"
        );
        let refuse = |_: &mut TxSink<'_>| Err::<(), CodecError>(CodecError::LengthOutOfRange);
        let mut storage = [0u8; 8];
        let mut buf = SliceTxBuf::new(&mut storage);
        assert_eq!(
            wire_body(&refuse)(&mut TxSink::new(&mut buf)),
            Err(CodecError::LengthOutOfRange)
        );
    }
}

#[cfg(test)]
mod kept_tests {
    use super::{kept_body, write_body_into};
    use crate::tx_buf::TxSink;
    use sce_forge_runtime::codec::{CodecError, SceSink};

    /// A message kept as its bytes is written again as the same bytes, and one that does not fit
    /// the room it is kept in, or that its encoder refuses, is not kept. Turned red by a keep that
    /// writes past its room or cuts the message, or a kept writer that writes other bytes than it
    /// was given.
    #[test]
    fn a_kept_message_writes_again_as_the_bytes_it_was_kept_as() {
        let write = |sink: &mut TxSink<'_>| {
            sink.write_u8(0x5d)?;
            sink.write_bytes(&[1, 2, 3])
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
        let refuse = |_: &mut TxSink<'_>| Err::<(), CodecError>(CodecError::LengthOutOfRange);
        assert_eq!(write_body_into(&refuse, &mut room), None);
    }
}
