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
