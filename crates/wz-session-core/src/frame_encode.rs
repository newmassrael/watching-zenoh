// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Outbound `T_MID_FRAME` envelope encoders.
//!
//! `encode_frame_envelope` composes the parent-flags byte + `VLE(sn)` +
//! a sink-encoded network-message payload into one growable `Vec`; the
//! `encode_frame_with_*` family are the per-network-message wrappers
//! (Push / Declare / Request / Response / ResponseFinal / Interest) the
//! `SessionLinkActions` action layer emits.
//!
//! Hoisted from `wz-runtime-tokio::session_glue` so both runtime profiles
//! share one outbound encode SSOT — the MCU `#![no_std]` profile cannot
//! depend on the tokio crate. Pure (no runtime / no tokio); owned `Vec`
//! output makes it the alloc-profile encoder (`alloc`-gated at the
//! `lib.rs` module declaration).

#[cfg(feature = "alloc")]
use alloc::vec::Vec;

// The union of the gates of the items that name it: [`begin_frame`], whose gate holds those of the
// envelope writers built on it, [`push_body`], [`oam_body`], and [`write_fragment_head`], whose
// gate holds those of the fragment writers. A heap alone frames an owned message through the
// vector's sink, which refuses no write, so it does not import it.
#[cfg(any(
    all(
        any(
            feature = "alloc",
            all(
                any(
                    feature = "codec-push",
                    feature = "codec-request",
                    feature = "codec-response",
                    feature = "codec-response-final",
                    feature = "codec-declare",
                ),
                any(feature = "session-unicast", feature = "session-multicast")
            )
        ),
        any(
            all(
                feature = "alloc",
                any(
                    all(test, feature = "transport-qos"),
                    all(
                        feature = "storage-profile",
                        feature = "session-unicast",
                        not(feature = "tx-lend-only"),
                        wz_data_send
                    ),
                    all(
                        feature = "session-multicast",
                        feature = "codec-frame",
                        feature = "storage-profile",
                        any(
                            feature = "codec-push",
                            feature = "codec-response",
                            feature = "codec-response-final",
                            feature = "liveliness-token",
                            feature = "declare-subscriber"
                        )
                    )
                )
            ),
            all(
                feature = "storage-profile",
                feature = "session-unicast",
                feature = "transport-tx-lend",
                wz_data_send
            ),
            all(
                feature = "session-multicast",
                feature = "codec-frame",
                feature = "storage-profile",
                feature = "codec-push",
                feature = "transport-tx-lend"
            ),
            all(test, feature = "codec-push"),
            all(test, feature = "transport-fragmentation"),
            all(test, feature = "transport-qos")
        )
    ),
    // `push_body` and `push_capacity_hint`.
    all(
        feature = "codec-push",
        feature = "alloc",
        any(
            test,
            all(
                feature = "storage-profile",
                any(feature = "session-unicast", feature = "session-multicast")
            )
        )
    ),
    all(
        feature = "codec-linkstate",
        feature = "codec-push",
        feature = "session-unicast"
    ),
    all(feature = "codec-fragment", feature = "reassembly")
))]
use sce_forge_runtime::codec::CodecError;
#[cfg(feature = "alloc")]
use sce_forge_runtime::codec::VecSink;
// The two imports below serve the frame writers, which a build has when it has a heap or a link
// kind to send over for a message kind (the gate of [`frame_flags`]), and the fragment writers,
// which a build has when it can reassemble fragments (the gate of [`write_fragment_head`]).
#[cfg(any(
    feature = "alloc",
    all(
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "codec-declare",
        ),
        any(feature = "session-unicast", feature = "session-multicast")
    ),
    all(feature = "codec-fragment", feature = "reassembly")
))]
use wz_codecs::wire_const;

#[cfg(any(
    feature = "alloc",
    all(
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "codec-declare",
        ),
        any(feature = "session-unicast", feature = "session-multicast")
    ),
    all(feature = "codec-fragment", feature = "reassembly")
))]
use crate::qos::Priority;
// `TxBuf` is needed for the method calls on `EncodeBuf`, which a build that
// writes no frame here does not make.
#[allow(unused_imports)]
use crate::tx_buf::{EncodeBuf, TxBuf, TxSink};

#[cfg(all(feature = "codec-declare", feature = "alloc"))]
use crate::transport_profile::owned::DeclareOwned;
#[cfg(feature = "alloc")]
use crate::transport_profile::owned::InterestOwned;
// R311y578 (G7) — tracks [`oam_body`]'s gate exactly, `session-unicast`
// included: the import exists for that one signature, so any predicate the
// function does not have makes the import unused under `-D warnings`.
#[cfg(all(
    feature = "codec-linkstate",
    feature = "codec-push",
    feature = "session-unicast",
    feature = "alloc"
))]
use crate::transport_profile::owned::OamOwned;
#[cfg(all(feature = "codec-response-final", feature = "alloc"))]
use crate::transport_profile::owned::ResponseFinalOwned;
#[cfg(all(feature = "codec-push", feature = "alloc"))]
use crate::wire::PushOwned;
#[cfg(all(feature = "codec-request", feature = "alloc"))]
use crate::wire::RequestOwned;
#[cfg(all(feature = "codec-response", feature = "alloc"))]
use crate::wire::ResponseOwned;

/// R311jq — the FRAME parent-flags byte for a channel: `FLAG_T_FRAME_R`
/// (0x20) when reliable, 0 otherwise, matching zenoh-pico's
/// `_z_frame_encode` (`src/protocol/codec/transport.c:380`). `FLAG_T_Z`
/// (0x80, Frame-level transport extensions) is never set — the MVP data
/// path has no Frame-level ext chain (see `ExtChainRole` for the
/// handshake chains).
// The union of its callers: the heap encoders of this module (`alloc`), and the unicast and
// multicast transmit paths for a message kind this build has. A build with neither link kind and
// no heap writes no frame, so the function is not compiled into it.
#[cfg(any(
    feature = "alloc",
    all(
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "codec-declare",
        ),
        any(feature = "session-unicast", feature = "session-multicast")
    )
))]
pub(crate) fn frame_flags(reliable: bool) -> u8 {
    if reliable {
        wire_const::FLAG_T_FRAME_R
    } else {
        0u8
    }
}

/// R311y215 — the `ext_qos` transport-extension header byte written after
/// `VLE(sn)` on a QoS Frame / Fragment: ext-id `0x1`, encoding `z64` (`0b01 <<
/// 5` = `0x20`), MANDATORY (`M`, `0x10`) → `0x31`. zenoh
/// `frame::ext::QoS = fragment::ext::QoS = zextz64!(0x1, true)`
/// (`commons/zenoh-protocol/src/transport/{frame,fragment}.rs`); the ext-header
/// bit layout is `id[0:3] | M[4] | enc[5:6] | Z[7]`
/// (`commons/zenoh-protocol/src/common/extension.rs:60-68`), matching the wz
/// `ExtEntry` codec. The z64 body is a single `VLE(priority)` (the transport
/// `QoSType` packs the priority in the low 3 bits, the rest reserved —
/// congestion/express are network-QoS, not transport;
/// `transport/mod.rs:268-286`). Mandatory means a peer that does not understand
/// QoS must reject the frame rather than skip the ext — but a peer only sees
/// this ext when it negotiated `is_qos` in the first place, so the M bit is a
/// belt-and-braces faithfulness detail (RANK1) rather than a live divergence.
#[cfg(feature = "transport-qos")]
const QOS_EXT_HEADER: u8 = 0x31;

/// R311y215 — the on-wire byte width of one `ext_qos` extension: the `0x31`
/// header + a single-byte `VLE(priority)` (priority is `0..=7`, always `< 0x80`,
/// so the VLE is one byte). The fragment chunk-budget subtracts this on every
/// fragment when QoS rides the chain (see [`fragment_chunk_size`]).
#[cfg(all(feature = "codec-fragment", feature = "reassembly"))]
const QOS_EXT_WIRE_BYTES: usize = 2;

/// R311y215 — the `ext_qos` entry of a Frame's or a Fragment's chain: its header, with the
/// chain-continuation `Z` bit set where `more` says another extension follows (zenoh writes the
/// exts in id-ascending order, `0x1` QoS, then `0x2` First,
/// `zenoh-codec/src/transport/fragment.rs` `write`), then the priority as its one-byte VLE
/// (`0..=7`, under `0x80`).
#[cfg(feature = "transport-qos")]
fn qos_entry(priority: Priority, more: bool) -> [u8; 2] {
    [chained(QOS_EXT_HEADER, more), priority.wire_byte()]
}

/// An extension header with its chain-continuation `Z` bit stated by `more`.
#[cfg(any(
    feature = "transport-qos",
    all(feature = "codec-fragment", feature = "reassembly")
))]
const fn chained(header: u8, more: bool) -> u8 {
    if more {
        header | crate::ext_header::EXT_FLAG_Z
    } else {
        header & !crate::ext_header::EXT_FLAG_Z
    }
}

/// R311jq — write the FRAME prefix (header byte + `VLE(sn)`) into `buf`.
/// The single home of the prefix wire format, shared by the
/// frame a send place opens and the fixed-buffer [`encode_frame_envelope_into`]. The prefix is the Frame header, written by
/// its document (`sources/codecs/transport_frame_header.scxml`): the SN is the
/// codec's VLE, at most nine bytes, as upstream reads it.
///
/// R311y215 — `ext_qos` carries the Frame's QoS priority (`Some` iff a QoS
/// session sends a non-DEFAULT priority; see
/// [`crate::session_actions::SessionLinkActions::dispatch_network_message_at`]).
/// When present the header gains `FLAG_T_Z` and a single z64 ext_qos
/// (`[0x31][VLE(priority)]`, `qos_entry`) is written between `VLE(sn)` and
/// the payload — zenoh `frame::ext::QoS`, written only when `!= DEFAULT`
/// (`zenoh-codec/src/transport/frame.rs`). A `None` (DEFAULT / non-QoS) Frame is
/// byte-identical to a pre-QoS Frame. The Frame carries only the QoS ext (no
/// First/Drop markers — those are Fragment-only), so the ext is never chained.
///
/// The destination is any [`TxBuf`]: a heap `Vec` never refuses, a fixed buffer
/// (a pool slot's storage) returns [`CodecError::BufferOverflow`] if even the
/// prefix, at most 13 bytes, does not fit.
// The union of its callers: see [`frame_flags`].
// Its readers: a send place's frame, [`encode_frame_envelope_into`], and the frame, fragment,
// compose and QoS tests.
#[cfg(all(
    any(
        feature = "alloc",
        all(
            any(
                feature = "codec-push",
                feature = "codec-request",
                feature = "codec-response",
                feature = "codec-response-final",
                feature = "codec-declare",
            ),
            any(feature = "session-unicast", feature = "session-multicast")
        )
    ),
    any(
        all(
            feature = "storage-profile",
            any(feature = "session-unicast", feature = "session-multicast"),
            wz_data_send
        ),
        all(test, feature = "codec-push"),
        all(test, feature = "transport-fragmentation"),
        all(test, feature = "transport-qos")
    )
))]
pub(crate) fn begin_frame(
    buf: &mut EncodeBuf<'_>,
    sn: u64,
    parent_flags: u8,
    ext_qos: Option<Priority>,
) -> Result<(), CodecError> {
    // The codec writes the header on the stack through a sink it calls directly, and the header
    // lands in `buf` in one write, whole or not at all: written into `buf` itself, each of its
    // bytes was a call through the buffer's table.
    let mut head = [0u8; frame_head::FRAME_HEAD_ROOM];
    let len = frame_head::lay_frame_head(&mut head, sn, parent_flags, ext_qos)?;
    TxBuf::append(buf, head.get(..len).unwrap_or(&head))
}

/// The Frame header as its codec lays it in a fixed room, apart from the buffer it is written to.
#[cfg(all(
    any(
        feature = "alloc",
        all(
            any(
                feature = "codec-push",
                feature = "codec-request",
                feature = "codec-response",
                feature = "codec-response-final",
                feature = "codec-declare",
            ),
            any(feature = "session-unicast", feature = "session-multicast")
        )
    ),
    any(
        all(
            feature = "storage-profile",
            any(feature = "session-unicast", feature = "session-multicast"),
            wz_data_send
        ),
        all(test, feature = "codec-push"),
        all(test, feature = "transport-fragmentation"),
        all(test, feature = "transport-qos")
    )
))]
pub(crate) mod frame_head {
    use super::{write_frame_head, CodecError, Priority};

    /// The room of the longest Frame header: its header byte and an SN of the codec's widest VLE.
    pub(crate) const FRAME_HEAD_ROOM: usize = 1
        + wz_codecs::vle::VLE_LEN
        + if cfg!(feature = "transport-qos") {
            // The one QoS extension, its header and its value, an integer encoded where the widest fits.
            1 + wz_codecs::vle::VLE_LEN
        } else {
            0
        };

    /// The Frame header [`super::begin_frame`] writes, into the first bytes of `out`: how many they are.
    ///
    /// # Errors
    ///
    /// `BufferOverflow` for an `out` shorter than [`FRAME_HEAD_ROOM`].
    // Out of line where a link lends its one ring record (`wz_rest_puts`), whose puts each open
    // the frame they leave in: the codec's body then has this one copy, with its encoding inline.
    // Elsewhere inlined into its one caller (`super::begin_frame`), the encoding's loop out of
    // line, for what the image holds.
    #[cfg_attr(wz_rest_puts, inline(never))]
    #[cfg_attr(not(wz_rest_puts), inline(always))]
    pub(crate) fn lay_frame_head(
        out: &mut [u8],
        sn: u64,
        parent_flags: u8,
        ext_qos: Option<Priority>,
    ) -> Result<usize, CodecError> {
        let mut laid = HeadSink { out, at: 0 };
        write_frame_head(&mut laid, sn, parent_flags, ext_qos)?;
        Ok(laid.at)
    }

    /// The room of one Frame header as its codec writes it: each write is a store in it, where a sink
    /// over a buffer is a call of the buffer.
    struct HeadSink<'r> {
        out: &'r mut [u8],
        at: usize,
    }

    impl sce_forge_runtime::codec::SceSink for HeadSink<'_> {
        type Error = CodecError;

        fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
            let end = self.at.saturating_add(bytes.len());
            self.out
                .get_mut(self.at..end)
                .ok_or(CodecError::BufferOverflow)?
                .copy_from_slice(bytes);
            self.at = end;
            Ok(())
        }

        #[inline(always)]
        fn write_u8(&mut self, byte: u8) -> Result<(), CodecError> {
            *self
                .out
                .get_mut(self.at)
                .ok_or(CodecError::BufferOverflow)? = byte;
            self.at = self.at.saturating_add(1);
            Ok(())
        }

        fn position(&self) -> usize {
            self.at
        }

        // Every width's encoding is the 64-bit one (`TxSink::write_vle_inner`), encoded where it
        // lies: by the loop's one body out of line, but where the header has a body of its own
        // (`wz_rest_puts`), which takes a copy of it here for what a put costs.
        #[inline(always)]
        fn write_vle_inner(&mut self, value: u64, _max_bits: u32) -> Result<(), CodecError> {
            let out = self
                .out
                .get_mut(self.at..)
                .and_then(<[u8]>::first_chunk_mut)
                .ok_or(CodecError::BufferOverflow)?;
            let len = if cfg!(wz_rest_puts) {
                wz_codecs::vle::encode_zint(out, value)
            } else {
                wz_codecs::vle::encode_zint_out(out, value)
            };
            self.at = self.at.saturating_add(len);
            Ok(())
        }
    }
}

/// The Frame header [`begin_frame`] writes, into any sink: a sink that cannot
/// refuse a write (`VecSink`) gets an error type with no value, so its caller
/// holds no failure to handle.
#[cfg(any(
    feature = "alloc",
    all(
        any(
            feature = "codec-push",
            feature = "codec-request",
            feature = "codec-response",
            feature = "codec-response-final",
            feature = "codec-declare",
        ),
        any(feature = "session-unicast", feature = "session-multicast")
    )
))]
pub(crate) fn write_frame_head<K: sce_forge_runtime::codec::SceSink>(
    w: &mut K,
    sn: u64,
    parent_flags: u8,
    ext_qos: Option<Priority>,
) -> Result<(), K::Error> {
    // Written by hand, as zenoh-pico's `_z_frame_encode` writes it from its fields: the header,
    // with `Z` where the QoS entry follows, the SN, then the QoS entry as the chain's one entry.
    // The tests hold it to the bytes the header's document writes.
    #[cfg(not(feature = "transport-qos"))]
    let ext_qos: Option<core::convert::Infallible> = {
        let _ = ext_qos;
        None
    };
    let header = parent_flags | wire_const::T_MID_FRAME;
    w.write_u8(if ext_qos.is_some() {
        header | wire_const::FLAG_T_Z
    } else {
        header & !wire_const::FLAG_T_Z
    })?;
    w.write_vle_u64(sn)?;
    #[cfg(feature = "transport-qos")]
    if let Some(priority) = ext_qos {
        w.write_bytes(&qos_entry(priority, false))?;
    }
    Ok(())
}

/// R121h-perf-bump-3 — single-allocation transport-envelope encode.
/// Composes the parent-flags byte, `VLE(sn)`, and a sink-encoded
/// payload into one growable `Vec`, eliminating the prior
/// `payload.encode_to_vec()` + `Frame.encode_to_vec()` +
/// `wire.extend_from_slice(&body_bytes)` chain (3 allocations per
/// hot-path emit). `worst_case_payload` is the network message's own
/// size, which each caller measures off the value (`{Codec}::measure`),
/// so the one reservation is what the frame needs and not a codec-wide
/// ceiling.
/// R311jq lifts the prefix write into [`begin_frame`] so the batching
/// open-frame writer shares the same bytes-producing code.
// Its readers: the QoS wire tests; a send frames its message where its place writes it.
#[cfg(all(feature = "alloc", test, feature = "transport-qos"))]
///
/// # Errors
///
/// The refusal of `payload_encode`: a body composed as it is written can refuse its message
/// (a key or a payload past its protocol bound), and the vector does not change that. Nothing is
/// framed then.
pub(crate) fn encode_frame_envelope<P>(
    sn: u64,
    parent_flags: u8,
    worst_case_payload: usize,
    ext_qos: Option<Priority>,
    payload_encode: P,
) -> Result<Vec<u8>, CodecError>
where
    P: FnMut(&mut TxSink<'_>) -> Result<(), CodecError>,
{
    // +2 for a possible ext_qos ([0x31][VLE(priority)]); harmless slack when absent.
    let mut wire = Vec::with_capacity(worst_case_payload.saturating_add(13));
    let mut payload_encode = payload_encode;
    crate::tx_buf::over_vec(&mut wire, |buf| {
        encode_frame_envelope_into(buf, sn, parent_flags, ext_qos, &mut payload_encode)
    })?;
    Ok(wire)
}

/// The frame of one owned message: the head [`begin_frame`] writes, then `body`, written through
/// the codec's own vector sink. An owned message is a value its writer cannot refuse and the vector
/// refuses no write, so the frame has no failure; a body that can refuse its message is framed by
/// [`encode_frame_envelope`].
#[cfg(feature = "alloc")]
fn owned_frame(
    sn: u64,
    parent_flags: u8,
    worst_case_payload: usize,
    ext_qos: Option<Priority>,
    body: impl FnOnce(&mut VecSink<'_>) -> Result<(), core::convert::Infallible>,
) -> Vec<u8> {
    // +2 for a possible ext_qos ([0x31][VLE(priority)]), as the envelope reserves.
    let mut wire = Vec::with_capacity(worst_case_payload.saturating_add(13));
    let mut sink = VecSink::new(&mut wire);
    let written = match write_frame_head(&mut sink, sn, parent_flags, ext_qos) {
        Ok(()) => body(&mut sink),
        Err(never) => match never {},
    };
    match written {
        Ok(()) => {}
        Err(never) => match never {},
    }
    wire
}

/// The same envelope, written into a destination the caller chose: a heap
/// `Vec` (what [`encode_frame_envelope`] passes), or a fixed buffer such as a
/// pool slot's storage, which is the ARCHITECTURE section 9.1 form ("the codec
/// writes directly into a pool slot"). On a fixed buffer the frame that does
/// not fit is an `Err(CodecError::BufferOverflow)` and not a panic; the bytes
/// already written stay in the buffer, so the caller rolls back with
/// [`TxBuf::truncate`] to the length it saw before the call.
// The union of its callers: see [`frame_flags`].
// Its readers: [`encode_frame_envelope`] and the fixed-buffer tests, all of them tests with
// an allocator.
#[cfg(all(
    test,
    feature = "alloc",
    any(feature = "codec-push", feature = "transport-qos")
))]
pub(crate) fn encode_frame_envelope_into<P>(
    buf: &mut EncodeBuf<'_>,
    sn: u64,
    parent_flags: u8,
    ext_qos: Option<Priority>,
    payload_encode: P,
) -> Result<(), CodecError>
where
    P: FnOnce(&mut TxSink<'_>) -> Result<(), CodecError>,
{
    begin_frame(buf, sn, parent_flags, ext_qos)?;
    let mut sink = TxSink::new(buf);
    payload_encode(&mut sink)
}

/// R311jq — the Push body encoder the session's sends share: the unicast dispatch
/// (`SessionLinkActions`, `Fn` and not `FnOnce` because the batch-overflow retry encodes
/// twice) and the lend-only count ([`push_capacity_hint`]), so each links one Push writer over
/// the transmit sink, a link's owned sends and a group's alike (`owned_send::push`). Gated by
/// those callers: a build that frames a Push only through `encode_frame_with_push` writes it with
/// the vector's own sink. Every caller lives in a link's or a group's session (`storage-profile`
/// with `session-unicast` or `session-multicast`), the lend-only count included, so a
/// lend-only build without a session compiles none of them and not this either.
#[cfg(all(
    feature = "codec-push",
    feature = "alloc",
    any(
        test,
        all(
            feature = "storage-profile",
            any(feature = "session-unicast", feature = "session-multicast")
        )
    )
))]
pub(crate) fn push_body(
    push: &PushOwned,
) -> impl Fn(&mut TxSink<'_>) -> Result<(), CodecError> + '_ {
    // Written straight from the owned fields. A borrowed projection holds its
    // lists as the owner's profile holds them, so at `Heap` it would allocate a vector for the
    // extension chain on every send (measured: one allocation and 40 bytes a subscriber on the
    // router's forward).
    move |sink| push.encode(sink)
}

/// The bytes `push` encodes to: what a frame buffer for it needs to reserve. It is the generated
/// codec's own count (`Push::measure`), so it is exact and cannot drift from what [`push_body`]
/// writes. A Push has no size constant to reserve instead: its payload's bound is upstream's u32
/// length, so its largest frame passes what a target can address (SCE ADR 0077 section 7), and the
/// constant it had before sized an eighteen-byte Put's buffer at 2 456 bytes (measured: 2.4 of the
/// 2.8 KiB a delivered copy cost the router).
///
/// Exact matters, because the lend path asks a link for a slot of this size and a slot too small is
/// a refused send.
///
/// Its callers are the owned send of a link and a group (`owned_send::push`).
///
/// In the lend-only build (`tx-lend-only`) the count is [`push_body`]'s own run into a buffer that
/// keeps nothing ([`crate::tx_buf::encoded_len`]), so the Push's encoder is compiled once, over the
/// sink the send writes its slot through: `measure` is the same field walk compiled a second time
/// over a sink of its own, which a build that counts its text pays for twice.
#[cfg(all(
    feature = "codec-push",
    feature = "alloc",
    any(
        test,
        all(feature = "storage-profile", feature = "session-unicast"),
        all(
            feature = "session-multicast",
            feature = "codec-frame",
            feature = "storage-profile"
        )
    )
))]
pub(crate) fn push_capacity_hint(push: &PushOwned) -> usize {
    #[cfg(feature = "tx-lend-only")]
    {
        crate::tx_buf::encoded_len(&push_body(push))
    }
    #[cfg(not(feature = "tx-lend-only"))]
    {
        wz_codecs::push::PushWire::measure(push).len()
    }
}

/// The `OAM_LINKSTATE` body encoder — the linkstate-peer routing TX path
/// (c3d) floods a self-built OAM carrier through the same
/// `dispatch_network_message_at` chokepoint as the data-plane senders. It
/// encodes the owned message as [`push_body`] does. Co-gated on
/// `codec-push` (the send path it feeds), so an encode-only `codec-linkstate`
/// build does not compile this orphaned.
///
/// R311y578 (G7) — `session-unicast` joined the gate, and the reason is the
/// general rule rather than this one symbol: **a helper's cfg must include
/// the gate of every module that calls it.** `oam_body` and [`push_body`] are the body
/// encoders this module keeps as functions: the other owned messages are written where they are
/// sent, and the `encode_frame_with_*` wrappers here write them through the vector's own sink.
/// `oam_body`'s sole consumer is `session_actions::dispatch_oam`, and `session_actions`
/// is `all(alloc, session-unicast)`-gated at the `lib.rs` declaration. Select
/// `codec-linkstate` + `codec-push` WITHOUT `session-unicast` and the
/// function is genuinely unreachable, which `-D warnings` correctly rejects.
///
/// This was measured from a consumer crate outside the workspace, whose
/// feature choice is its own and need not resemble any lane in wz's subset
/// matrix. The matrix now carries the combination
/// (`scripts/run-ci.sh`, Layer C1h) so the class does not reopen.
#[cfg(all(
    feature = "codec-linkstate",
    feature = "codec-push",
    feature = "session-unicast",
    feature = "alloc"
))]
pub(crate) fn oam_body(oam: &OamOwned) -> impl Fn(&mut TxSink<'_>) -> Result<(), CodecError> + '_ {
    move |sink| {
        // R311y880 (R311y879 carry 3) — the EMIT half of the OAM id's two
        // widths. `OamOwned.id` is the WIRE width (a full zint), but upstream's
        // `OamId` is a `u16` reached by TRUNCATION
        // (`wire_const::oam_id_from_wire`), so an id past `u16::MAX` names one
        // addressee to the caller and a DIFFERENT one to every conforming peer
        // — `0x1_0001` is delivered as `OAM_LINKSTATE_ID` and walked as a
        // topology advertisement by the whole network.
        //
        // Refusing is right HERE and truncating is right on the read side, and
        // the asymmetry is not an inconsistency: a reader must render what the
        // network delivered, while a sender can simply decline to produce a
        // message whose addressee it cannot express. Silently truncating on
        // emit would send the caller's message somewhere the caller did not ask
        // for, which is the confident-wrong-answer failure with the blame moved
        // onto the wire.
        if u64::from(wz_codecs::wire_const::oam_id_from_wire(oam.id)) != oam.id {
            return Err(CodecError::VleWidthOverflow);
        }
        oam.encode(sink)
    }
}

/// R121j-3 — build the wire bytes for a `Frame` transport-message
/// carrying a single `Response` network-message in its payload.
/// Mirror of the other `encode_frame_with_*` helpers (PUSH /
/// DECLARE / REQUEST / RESPONSE_FINAL).
///
/// Reply data delivery is on the reliable channel by default — a
/// dropped Reply leaves the requester's `z_get` waiting for a
/// reply that never arrives, then for the matching
/// `ResponseFinal` that the queryable never re-emits (because from
/// its perspective the reply was sent). The default `reliable=true`
/// is the production-safe choice; callers passing `false` accept
/// the consequence.
#[cfg(all(feature = "codec-response", feature = "alloc"))]
pub fn encode_frame_with_response(sn: u64, response: ResponseOwned, reliable: bool) -> Vec<u8> {
    encode_frame_with_response_qos(sn, response, reliable, None)
}

/// R2594 — the QoS-carrying twin of [`encode_frame_with_response`], for the
/// reason `encode_frame_with_push_qos` exists: the multicast TX emit rides a
/// reply on the band its Response carries, so the Frame must say which. `None`
/// is byte-identical to the anchor.
#[cfg(all(feature = "codec-response", feature = "alloc"))]
pub fn encode_frame_with_response_qos(
    sn: u64,
    response: ResponseOwned,
    reliable: bool,
    ext_qos: Option<Priority>,
) -> Vec<u8> {
    owned_frame(
        sn,
        frame_flags(reliable),
        wz_codecs::response::ResponseWire::measure(&response).len(),
        ext_qos,
        |sink| response.encode(sink),
    )
}

/// R121j-2 — build the wire bytes for a `Frame` transport-message
/// carrying a single `ResponseFinal` network-message in its payload.
/// Mirror of the other `encode_frame_with_*` helpers (PUSH /
/// DECLARE / REQUEST).
///
/// ResponseFinal is unconditionally reliable in zenoh-pico's model:
/// dropping a ResponseFinal would leave the requesting peer's
/// `z_get` future hung waiting for sequence termination. The default
/// `reliable=true` is the production-safe choice; callers passing
/// `false` accept the consequence (typically only fuzz / negative
/// tests).
#[cfg(all(feature = "codec-response-final", feature = "alloc"))]
pub fn encode_frame_with_response_final(
    sn: u64,
    response_final: ResponseFinalOwned,
    reliable: bool,
) -> Vec<u8> {
    encode_frame_with_response_final_qos(sn, response_final, reliable, None)
}

/// R2595 — the QoS-carrying twin of [`encode_frame_with_response_final`], the
/// terminator's mirror of the Response one: the multicast TX emit rides a
/// final on its query's clamped band, so the Frame must name it. `None` is
/// byte-identical to the anchor.
#[cfg(all(feature = "codec-response-final", feature = "alloc"))]
pub fn encode_frame_with_response_final_qos(
    sn: u64,
    response_final: ResponseFinalOwned,
    reliable: bool,
    ext_qos: Option<Priority>,
) -> Vec<u8> {
    owned_frame(
        sn,
        frame_flags(reliable),
        wz_codecs::response_final::ResponseFinalWire::measure(&response_final).len(),
        ext_qos,
        |sink| response_final.encode(sink),
    )
}

/// R121j-1 — build the wire bytes for a `Frame` transport-message
/// carrying a single `Request` network-message in its payload. Mirror
/// of [`encode_frame_with_push`] / [`encode_frame_with_declare`] for
/// the REQUEST outbound path.
///
/// Like the DECLARE outbound path, Request(Query) goes on the
/// reliable channel by default — the peer's responder side needs to
/// see the Query to dispatch into its queryable callback; an
/// unreliable Query could silently drop and leave the local
/// `z_get` future hung without a Response or ResponseFinal. Callers
/// that pass `reliable=false` accept that risk explicitly.
#[cfg(all(feature = "codec-request", feature = "alloc"))]
pub fn encode_frame_with_request(sn: u64, request: RequestOwned, reliable: bool) -> Vec<u8> {
    owned_frame(
        sn,
        frame_flags(reliable),
        wz_codecs::request::RequestWire::measure(&request).len(),
        None,
        |sink| request.encode(sink),
    )
}

/// R121g — build the wire bytes for a `Frame` transport-message
/// carrying a single `Declare` network-message in its payload.
/// Mirror of [`encode_frame_with_push`] for the DECLARE outbound
/// path.
///
/// `parent_flags` carries `FLAG_T_FRAME_R (0x20)` when `reliable`,
/// matching zenoh-pico's `_z_frame_encode` at
/// `vendor/zenoh-pico/src/protocol/codec/transport.c:380`.
/// DECLARE outbound is always reliable in the AP MVP path — the
/// session-FSM reliable-channel SN window orders DECLARE before
/// any dependent aliased Push, so the peer's keyexpr table is
/// populated before the first resolving Push arrives. Callers
/// passing `reliable=false` accept that the DECLARE may arrive
/// after a referencing Push and the peer's resolver will reject
/// the unknown id — useful only for fuzz / negative tests.
#[cfg(all(feature = "codec-declare", feature = "alloc"))]
pub fn encode_frame_with_declare(sn: u64, declare: DeclareOwned, reliable: bool) -> Vec<u8> {
    owned_frame(
        sn,
        frame_flags(reliable),
        wz_codecs::declare::DeclareWire::measure(&declare).len(),
        None,
        |sink| declare.encode(sink),
    )
}

/// R279 — build the wire bytes for a `Frame` transport-message
/// carrying a single `Interest` network-message in its payload.
/// Mirror of `encode_frame_with_declare` for the INTEREST outbound
/// path (declarations-discovery / liveliness-subscriber registration).
///
/// `parent_flags` carries `FLAG_T_FRAME_R (0x20)` when `reliable`,
/// matching zenoh-pico's `_z_frame_encode` at
/// `vendor/zenoh-pico/src/protocol/codec/transport.c:380`. INTEREST
/// outbound is always reliable in the wz path: the peer's
/// `_z_interest_process_*` runs against an ordered stream of
/// DeclToken / UndeclToken / InterestFinal records on the reliable
/// channel, and the SN-window orders the Interest before any peer
/// reply just as the DECLARE path orders DeclSubscriber before any
/// resolving Push. Callers passing `reliable=false` accept that the
/// Interest may arrive after a peer-side state change and the peer's
/// resolver may serve a stale history snapshot — useful only for
/// fuzz / negative tests.
#[cfg(feature = "alloc")]
pub fn encode_frame_with_interest(sn: u64, interest: InterestOwned, reliable: bool) -> Vec<u8> {
    owned_frame(
        sn,
        frame_flags(reliable),
        wz_codecs::interest::InterestWire::measure(&interest).len(),
        None,
        |sink| interest.encode(sink),
    )
}

/// R121e — build the wire bytes for a `Frame` transport-message
/// (T_MID_FRAME) carrying a single `Push` network-message in its
/// payload.
///
/// Wire shape (composes the transport-envelope header byte that
/// lives outside the body codec's scope with `Frame.encode_to_vec()`'s
/// `VLE(sn) + payload` body):
///
/// ```text
///   [parent_flags | T_MID_FRAME (0x05)]
///     VLE(sn) | push.encode_bytes
/// ```
///
/// `parent_flags` carries `FLAG_T_FRAME_R` (0x20) when
/// `reliable`, matching zenoh-pico's `_z_frame_encode` per
/// `vendor/zenoh-pico/src/protocol/codec/transport.c:380`.
/// `FLAG_T_Z` (0x80) — Frame-level transport extensions — is not
/// set: the MVP pub/sub path has no use for transport-level
/// Frame extensions and the wireless QoS / Auth ext chains live
/// on the InitSyn / InitAck negotiation paths (see
/// `ExtChainRole`).
///
/// The `Frame { sn, payload }.encode_to_vec()` body is verified
/// byte-identical to zenoh-pico's `_z_frame_encode` by
/// `crates/wz-integration-tests/tests/layer3_frame.rs`. This
/// helper composes only the one transport header byte that
/// `Frame::encode` does not emit.
#[cfg(all(feature = "codec-push", feature = "alloc"))]
pub fn encode_frame_with_push(sn: u64, push: PushOwned, reliable: bool) -> Vec<u8> {
    // DEFAULT anchor: no Frame ext_qos, byte-identical to every pre-QoS caller
    // (the ~10 existing call sites + all layer3 byte-equiv tests). The multicast
    // per-priority TX emit uses the `_qos` twin below (R311y227); keeping this
    // ext_qos-free preserves the anchor exactly (the y226 build_push_literal
    // idiom — the DEFAULT fast path stays the byte-verified reference).
    encode_frame_with_push_qos(sn, push, reliable, None)
}

/// R311y227 — the QoS-carrying twin of [`encode_frame_with_push`]: writes the
/// Frame `ext_qos` (id 0x1, header 0x31, low-3-bit priority — `begin_frame` /
/// `qos_entry`) when `ext_qos` is `Some(non-DEFAULT priority)`, else
/// byte-identical to the anchor. A group's frame is written by its transmit state
/// ([`crate::transport_tx::GroupTx`]) with the clamped conduit priority; `None` (DEFAULT / non-qos group) carries no ext, so a pico /
/// non-qos receiver never decodes an "Unknown priority" frame (zenoh
/// `io/zenoh-transport/src/multicast/rx.rs` bails on a non-DEFAULT frame at a
/// non-qos peer). The unicast TX writes the same ext through its batch writer
/// ([`crate::session_actions`]), not this helper.
#[cfg(all(feature = "codec-push", feature = "alloc"))]
pub fn encode_frame_with_push_qos(
    sn: u64,
    push: PushOwned,
    reliable: bool,
    ext_qos: Option<Priority>,
) -> Vec<u8> {
    owned_frame(
        sn,
        frame_flags(reliable),
        wz_codecs::push::PushWire::measure(&push).len(),
        ext_qos,
        |sink| push.encode(sink),
    )
}

// ── transport fragmentation (transport-fragmentation gated) ───────────────
// zenoh-pico `_z_transport_tx_send_fragment` parity
// (`src/transport/common/tx.c`): when a serialized network-message body does
// not fit the link MTU, split it into `T_MID_FRAGMENT` chunks — M (more) set
// on every chunk but the last, R (reliable) per the channel — each consuming
// one outbound frame SN. The fragment wire body is `VLE(sn) + tail payload`
// (the R/M/Z flags live in the 1-byte header, not the body); it is inlined
// here for the same reason `encode_frame_envelope` inlines the FRAME
// `VLE(sn)` — it IS the wire format, and the decode side (`inbound.rs`
// `T_MID_FRAGMENT` arm) inlines the symmetric `VLE(sn) + tail` parse. The
// reassembly dispatcher requires the chunk SNs to be consecutive (it aborts a
// chain on `fragment.ooo`), so the caller draws the SN block atomically.

// Base-128 VLE byte width of an SN: the offset math the fragmentation body-slice uses to locate
// a FRAME's network-message tail behind the 1-byte header + `VLE(sn)` prefix that
// `encode_frame_envelope` wrote, by the codec crate's one count of the encoder's bytes.
//
// cfg = fragmentation only: the codec-agnostic `multicast_frame_or_fragments` body-slice is
// its consumer, so no wire-emit codec union bounds where the symbol is live: any fragmentation
// build slices.
#[cfg(all(feature = "transport-fragmentation", feature = "alloc"))]
use wz_codecs::vle::zint_len as vle_width;

/// R311kq — the network-message body of an already-encoded outbound
/// `T_MID_FRAME`: the tail behind the 1-byte header + `VLE(sn)` prefix
/// [`encode_frame_envelope`] wrote. The single home of the FRAME-prefix
/// offset contract — the fragmentation re-framer ([`multicast_frame_or_fragments`]) slices
/// through this instead of re-deriving `1 + vle_width(sn)`.
///
/// R311y215 — a QoS Frame additionally carries a 2-byte `ext_qos`
/// ([`QOS_EXT_WIRE_BYTES`], `[0x31][VLE(priority)]`) between `VLE(sn)` and the
/// NetworkMessage batch. When re-fragmenting such a frame the ext_qos MUST be
/// stripped here too — each fragment re-frames its OWN ext_qos, so the fragment
/// payloads carry ONLY the batch; leaving the frame's ext_qos in `body` would
/// prepend a stray `[0x31][priority]` to the reassembled batch and break the
/// peer's `parse_frame_payload` (`0x31 & 0x1F` is not a valid network MID). The
/// non-QoS / DEFAULT path passes `None` and slices exactly as before.
#[cfg(all(feature = "transport-fragmentation", feature = "alloc"))]
pub(crate) fn frame_wire_body(frame: &[u8], sn: u64, ext_qos: Option<Priority>) -> &[u8] {
    let qos = if ext_qos.is_some() {
        QOS_EXT_WIRE_BYTES
    } else {
        0
    };
    let off = vle_width(sn).saturating_add(1).saturating_add(qos);
    frame.get(off..).unwrap_or_default()
}

/// Conservative per-fragment header budget: 1 flags byte + the maximum u64
/// VLE width (10). Sizing chunks against the *maximum* SN width (rather than
/// each fragment's actual SN width) makes the fragment count computable
/// *before* the SN block is reserved, and guarantees every emitted fragment is
/// `<= mtu` whatever its SN. The few unused payload bytes per fragment are
/// negligible against a multi-KB body.
///
/// The FIRST fragment additionally carries the 1-byte [`FRAGMENT_FIRST_EXT_HEADER`]
/// after its `VLE(sn)`. It still fits `<= mtu`: the first-fragment wire is
/// `1(header) + vle_width(sn) + 1(ext) + (mtu - BUDGET)` = `mtu - 9 +
/// vle_width(sn)`, and a ring-masked SN's real `vle_width` is `<= 9` (a
/// 63-bit `seq_num_res` is the widest ring), so the ext rides the slack between
/// the reserved max VLE width (10) and the real width — no chunk resize needed.
#[cfg(all(feature = "codec-fragment", feature = "reassembly"))]
const FRAG_HEADER_BUDGET: usize = 1 + 10;

/// The `FRAGMENT_FIRST` transport extension header byte written after `VLE(sn)`
/// on the FIRST fragment of a chain: ext-id `0x02`, encoding `unit` (`0b00`,
/// no body), non-mandatory (M=0), sole ext (Z=0) → `0x02`. zenoh
/// `fragment::ext::First = zextunit!(0x2, false)`
/// (`commons/zenoh-protocol/src/transport/fragment.rs`); zenoh-pico
/// `_Z_MSG_EXT_ID_FRAGMENT_FIRST` (`include/zenoh-pico/protocol/ext.h`). A peer
/// that negotiated protocol patch >= 1 (which wz always advertises, see
/// [`crate::session_actions::default_init_patch_ext_entry`]) REQUIRES this
/// marker on the chain's first fragment and silently drops the whole chain
/// without it (zenoh-pico `src/transport/unicast/rx.c`, "First fragment
/// received without the start marker").
///
/// R311y578 — the literal moved to [`crate::extfragment`], which is now the
/// SSOT the emit here and the RX interpretation in
/// [`crate::reassembly_dispatch`] share. Before, the marker byte existed only
/// on the TX side and no reader anywhere in the tree matched against it.
#[cfg(all(feature = "codec-fragment", feature = "reassembly"))]
const FRAGMENT_FIRST_EXT_HEADER: u8 = crate::extfragment::FRAGMENT_FIRST_EXT_ID;

/// R2238 (open-debt item 580) — the `FRAGMENT_DROP` transport extension header
/// byte: ext-id `0x03`, encoding `unit` (`0b00`, no body), non-mandatory (M=0)
/// → `0x03`. zenoh `fragment::ext::Drop = zextunit!(0x3, false)`.
///
/// It announces that the SENDER abandoned the chain, so the receiver may
/// release its defragmentation buffer instead of holding a chain that will
/// never complete. zenoh's receiver honours it —
/// `io/zenoh-transport/src/unicast/universal/rx.rs:180-185` at the 1.10.0 pin
/// (`if ext_drop.is_some() { guard.defrag.clear(); return Ok(()); }`, the
/// multicast twin at `:225`) — and so does zenoh-pico's decoder
/// (`vendor/zenoh-pico/src/protocol/codec/transport.c:442` reads `msg->drop`).
///
/// ⚠ NO implementation puts it ON the wire at this pin, which is the whole
/// reason this side can. Upstream has one emit site (`common/pipeline.rs`,
/// the `zgetbatch_rets!` restore arm) and it encodes the header against a
/// reader that `fragbuf.clear()` has just emptied, so `ZBufReader::siphon`
/// returns `DidntSiphon`, the codec rewinds past the header, and an EMPTY
/// batch goes out instead — measured and pinned by
/// `wz-integration-tests/tests/wz_chain_drop_zenohd_interop.rs` (open-debt
/// item 575). zenoh-pico's one call site passes `false`
/// (`src/transport/common/tx.c:466`).
#[cfg(all(feature = "codec-fragment", feature = "reassembly"))]
const FRAGMENT_DROP_EXT_HEADER: u8 = crate::extfragment::FRAGMENT_DROP_EXT_ID;

/// Per-fragment payload capacity at this `mtu`. Floored at 1 so a pathological
/// `mtu <= FRAG_HEADER_BUDGET` still terminates (one body byte per fragment)
/// rather than dividing by zero; production `mtu` is the negotiated batch size,
/// far above the header budget.
///
/// R311y215 — a `qos` chain carries an `ext_qos` ([`QOS_EXT_WIRE_BYTES`]) on
/// EVERY fragment, so the budget grows by that width; a non-QoS chain (every
/// build without `transport-qos`, and every DEFAULT-priority frame) keeps the
/// pre-QoS budget, so its chunking — and its byte layout — is unchanged.
#[cfg(feature = "transport-fragmentation")]
fn fragment_chunk_size(mtu: usize, qos: bool) -> usize {
    let budget = FRAG_HEADER_BUDGET.saturating_add(if qos { QOS_EXT_WIRE_BYTES } else { 0 });
    mtu.saturating_sub(budget).max(1)
}

/// How many frames a `body_len`-byte network message can take at `mtu`, never fewer than it
/// takes: one when the body fits one fragment's chunk, which a frame's own header (no wider than
/// a fragment's) also fits, and otherwise its fragment count. The chunk is the narrower one of a
/// chain that carries `ext_qos`, so a message whose priority leaves it without one is counted a
/// frame too many at most, never too few. What a sender that reserves the room of a whole chain
/// before it sends asks for.
#[cfg(feature = "transport-fragmentation")]
pub fn chain_frames(body_len: usize, mtu: usize) -> usize {
    body_len.div_ceil(fragment_chunk_size(mtu, true)).max(1)
}

/// Number of `T_MID_FRAGMENT` frames a `body_len`-byte network message splits
/// into at this `mtu`. The caller reserves exactly this many consecutive SNs
/// before calling [`fragment_body`].
#[cfg(all(feature = "transport-fragmentation", feature = "alloc"))]
pub(crate) fn fragment_count(body_len: usize, mtu: usize, qos: bool) -> usize {
    let chunk = fragment_chunk_size(mtu, qos);
    // ceil(body_len / chunk), min 1 (an empty body still emits one final
    // fragment — though the oversize precondition means body is never empty).
    body_len.div_ceil(chunk).max(1)
}

/// Split a serialized network-message `body` into the `T_MID_FRAGMENT` wire
/// frames, SNs walking the ring of `sn_mask` from `base_sn & sn_mask` for
/// `N == fragment_count(body.len(), mtu)` steps ([`crate::sn::increment`],
/// zenoh-pico `_z_sn_increment` — R311kb closed the unmasked walk that
/// diverged at the ring seam). `base_sn` may be the raw reserved counter
/// value; this walk is the chain's single masking point. Every fragment but
/// the last carries the M (more) flag; R (reliable) is set per `reliable`.
/// zenoh-pico `_z_transport_tx_send_fragment_inner` parity.
///
/// R311y215 — `ext_qos` (`Some` iff a QoS session sends a non-DEFAULT priority)
/// is written on EVERY fragment (zenoh `fragment::ext::QoS`,
/// `zenoh-codec/src/transport/fragment.rs`): a continuation fragment that
/// decoded as DEFAULT would miss its per-(priority,reliability) reassembly
/// chain, so the priority must ride each chunk. The first fragment chains the
/// QoS ext ahead of the `FRAGMENT_FIRST` marker (id order `0x1` then `0x2`). A
/// `None` chain is byte-identical to the pre-QoS fragment wire.
#[cfg(all(feature = "transport-fragmentation", feature = "alloc"))]
pub fn fragment_body(
    body: &[u8],
    reliable: bool,
    mtu: usize,
    base_sn: crate::sn::Sn,
    sn_mask: crate::sn::Sn,
    ext_qos: Option<Priority>,
) -> Vec<Vec<u8>> {
    let chain = FragmentChain::new(body, reliable, mtu, base_sn, sn_mask, ext_qos);
    let mut out = Vec::with_capacity(chain.remaining_fragments());
    out.extend(chain);
    out
}

/// R2238 (open-debt item 580) — the same chain [`fragment_body`] returns, but
/// yielded ONE FRAGMENT AT A TIME so a sender can stop part-way and say so.
///
/// ## Why this exists rather than the `Vec` alone
///
/// `fragment_body` builds the WHOLE chain before a byte leaves, which is why
/// wz had no "abandoned the chain" STATE to report: there was no moment at
/// which some fragments had been emitted and the rest could not be. Upstream
/// has that moment because it pulls a batch per fragment from a finite pool
/// (`common/pipeline.rs`, `zgetbatch_rets!`) and can fail to get one; this
/// iterator is the shape that gives wz the same seam, and
/// the transport's fragment credit (`TransportTx`)
/// is the finite resource it draws against.
///
/// ⚠ The budget is deliberately NOT consulted here. This type stays a pure
/// wire producer — the emit site owns the policy, because the budget is a
/// SHARED session resource: another sender may take the last credit between
/// two fragments of this chain, so "will this chain fit" cannot be decided
/// before the walk starts. That is the same reason upstream streams rather
/// than pre-checking its pool.
///
/// Byte-for-byte identical to [`fragment_body`]: that function is now this
/// iterator collected, so the wire SSOT has ONE producer and cannot drift
/// between the streaming and the whole-chain caller.
///
/// The heap profile's: each fragment is a vector. A build with no allocator walks the
/// same [`FragmentPlan`] a fragment at a time and writes each into the buffer it is
/// lent (`write_fragment`).
#[cfg(all(feature = "transport-fragmentation", feature = "alloc"))]
pub struct FragmentChain<'a> {
    body: &'a [u8],
    plan: FragmentPlan,
    reliable: bool,
    ext_qos: Option<Priority>,
}

#[cfg(all(feature = "transport-fragmentation", feature = "alloc"))]
impl<'a> FragmentChain<'a> {
    /// Start a chain over `body` with the same parameters [`fragment_body`]
    /// takes; `base_sn` is the oversize FRAME's already-minted SN, which IS
    /// the first fragment's SN (R311y206).
    pub fn new(
        body: &'a [u8],
        reliable: bool,
        mtu: usize,
        base_sn: crate::sn::Sn,
        sn_mask: crate::sn::Sn,
        ext_qos: Option<Priority>,
    ) -> Self {
        Self {
            body,
            plan: FragmentPlan::new(body.len(), mtu, base_sn, sn_mask, ext_qos),
            reliable,
            ext_qos,
        }
    }

    /// Fragments this chain has NOT yet yielded — `fragment_count` of the
    /// unwalked tail, so `fragment_body`'s `Vec` reserves exactly what the
    /// pre-R2238 code did.
    pub fn remaining_fragments(&self) -> usize {
        self.plan.remaining_fragments()
    }

    /// The SN the NEXT emitted transport message on this conduit carries.
    ///
    /// This is the abandon marker's SN when a sender stops here: upstream
    /// stamps its stop fragment with exactly this value (`fragment.sn =
    /// tch.sn.get()` after the last successful encode). ⚠ The marker must
    /// then CONSUME that SN rather than leave it for the next chain —
    /// zenoh's receive-side `SeqNum::roll` (`common/seq_num.rs:145-155`)
    /// advances on every accepted transport message and rejects a repeat
    /// (`gap == 0` → `Ok(false)` → dropped), so a marker that did not spend
    /// its SN would make the NEXT message unreadable to a real zenohd. That
    /// divergence from upstream is invisible there only because upstream's
    /// marker never reaches the wire at all (item 575).
    pub fn next_sn(&self) -> crate::sn::Sn {
        self.plan.next_sn()
    }
}

#[cfg(all(feature = "transport-fragmentation", feature = "alloc"))]
impl Iterator for FragmentChain<'_> {
    type Item = Vec<u8>;

    fn next(&mut self) -> Option<Vec<u8>> {
        let span = self.plan.next_span()?;
        Some(build_fragment_wire(
            crate::sn::to_wire(span.sn),
            self.body.get(span.start..span.end)?,
            self.reliable,
            span.more,
            span.first,
            false,
            self.ext_qos,
        ))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = self.remaining_fragments();
        (n, Some(n))
    }
}

/// ARCHITECTURE section 9.1 -- WHERE each fragment of a chain lies in the
/// message it is cut from, and which SN it carries, without the bytes.
///
/// `FragmentChain` walks a body that already exists as bytes and builds each
/// fragment as a vector. A sender that encodes each fragment straight into a
/// slot its link lends has no such body: the message is encoded once per
/// fragment, and only the part of it inside that fragment's window is written
/// (see `write_fragment`). Both walk this plan, so the chunking, the SN walk,
/// the `more` flag and the first-fragment marker are decided in one place and
/// a lent chain is the heap chain byte for byte.
#[cfg(feature = "transport-fragmentation")]
#[derive(Debug, Clone, Copy)]
pub struct FragmentPlan {
    len: usize,
    off: usize,
    chunk: usize,
    sn: crate::sn::Sn,
    sn_mask: crate::sn::Sn,
    done: bool,
}

/// One fragment of a [`FragmentPlan`]: its SN, the byte range of the message it
/// carries, whether more follow, and whether it opens the chain. `drop_marker`
/// is set only on the payload-less stop fragment that announces an abandoned
/// chain ([`FragmentSpan::stop`]), which no plan yields.
#[cfg(feature = "transport-fragmentation")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FragmentSpan {
    /// The fragment's SN.
    pub sn: crate::sn::Sn,
    /// First byte of the message this fragment carries.
    pub start: usize,
    /// One past its last byte.
    pub end: usize,
    /// More fragments follow (the M flag).
    pub more: bool,
    /// It opens the chain (the `0x2 First` marker).
    pub first: bool,
    /// It is the stop fragment (the `0x3 Drop` marker).
    pub drop_marker: bool,
}

#[cfg(feature = "transport-fragmentation")]
impl FragmentSpan {
    /// The stop fragment at `sn`: no payload, M set, the `0x3 Drop` marker
    /// (the shape `build_fragment_drop_wire` writes).
    pub fn stop(sn: crate::sn::Sn) -> Self {
        Self {
            sn,
            start: 0,
            end: 0,
            more: true,
            first: false,
            drop_marker: true,
        }
    }

    /// The fragments that follow this one in the chain of a `len`-byte message,
    /// each a chunk of this one's width but the last: what a chain measured by its
    /// first fragment has left past it, asked before the plan is told `len`.
    pub fn fragments_after(&self, len: usize) -> usize {
        len.saturating_sub(self.end)
            .div_ceil(self.end.saturating_sub(self.start).max(1))
    }

    /// The most bytes this fragment can take on the wire: the conservative
    /// header budget, the two one-byte markers, a possible `ext_qos`, and the
    /// chunk. What a slot is asked for before the fragment is written into it.
    pub fn wire_bound(&self) -> usize {
        // A span's end is at or past its start.
        (FRAG_HEADER_BUDGET + 2 + QOS_EXT_WIRE_BYTES)
            .saturating_add(self.end.saturating_sub(self.start))
    }
}

#[cfg(feature = "transport-fragmentation")]
impl FragmentPlan {
    /// The plan for a `len`-byte message at `mtu`, from `base_sn` on the ring
    /// of `sn_mask`; `ext_qos` decides the per-fragment budget as it decides
    /// whether each fragment carries the extension.
    pub fn new(
        len: usize,
        mtu: usize,
        base_sn: crate::sn::Sn,
        sn_mask: crate::sn::Sn,
        ext_qos: Option<Priority>,
    ) -> Self {
        // A QoS chain shrinks every chunk by the per-fragment ext_qos width;
        // without `transport-qos` the ext is never present, so the chunking is
        // unchanged.
        #[cfg(feature = "transport-qos")]
        let qos = ext_qos.is_some();
        #[cfg(not(feature = "transport-qos"))]
        let qos = {
            let _ = ext_qos;
            false
        };
        Self {
            len,
            off: 0,
            chunk: fragment_chunk_size(mtu, qos),
            sn: base_sn & sn_mask,
            sn_mask,
            done: false,
        }
    }

    /// The plan of a message whose length its first fragment's write measures
    /// (`write_fragment` reads the whole message whatever the fragment keeps): the
    /// first span is cut as every message past one chunk is cut, one chunk with more
    /// to follow, and the walk past it waits for [`Self::measure`]. What a sender
    /// that has the message only as its encoder cuts it by, so nothing counts the
    /// message before it is written.
    pub fn measured_by_first(
        mtu: usize,
        base_sn: crate::sn::Sn,
        sn_mask: crate::sn::Sn,
        ext_qos: Option<Priority>,
    ) -> Self {
        Self::new(usize::MAX, mtu, base_sn, sn_mask, ext_qos)
    }

    /// Tell a plan measured by its first fragment the message's length, which
    /// that fragment's write answered. It is past the first span's end:
    /// `write_fragment` refuses a fragment that says more follow of a message
    /// that ends inside it.
    pub fn measure(&mut self, len: usize) {
        self.len = len;
    }

    /// Whether the plan waits for [`Self::measure`]: one measured by its first fragment
    /// ([`Self::measured_by_first`]) that has not been told the message's length, so the write
    /// of its next span is the one that measures it.
    pub fn awaits_measure(&self) -> bool {
        self.len == usize::MAX
    }

    /// Fragments not yet yielded.
    pub fn remaining_fragments(&self) -> usize {
        if self.done {
            return 0;
        }
        // `off` never passes `len`, and `chunk` is at least one.
        self.len
            .saturating_sub(self.off)
            .div_ceil(self.chunk.max(1))
            .max(1)
    }

    /// The SN the next transport message on this conduit carries (see
    /// `FragmentChain::next_sn`).
    pub fn next_sn(&self) -> crate::sn::Sn {
        self.sn
    }

    /// The fragments yielded before the next one: of a plan sent back to the fragment that found
    /// no room (`Self::back_to`), the fragments of its message that left.
    pub fn yielded(&self) -> usize {
        // Every span before the last is a whole chunk, so the bytes walked count them.
        self.off.div_ceil(self.chunk.max(1))
    }

    /// Go back to `span`, a span this plan yielded, so that it is the next one yielded again:
    /// what a chain kept where that fragment found no room goes on from, the plan's walk being
    /// the chain's whole state.
    pub fn back_to(&mut self, span: &FragmentSpan) {
        self.off = span.start;
        self.sn = span.sn;
        self.done = false;
    }

    /// The next fragment, or `None` once the last has been yielded.
    pub fn next_span(&mut self) -> Option<FragmentSpan> {
        if self.done {
            return None;
        }
        let end = core::cmp::min(self.off.saturating_add(self.chunk), self.len);
        let more = end < self.len;
        let span = FragmentSpan {
            sn: self.sn,
            start: self.off,
            end,
            more,
            first: self.off == 0,
            drop_marker: false,
        };
        self.off = end;
        // The SN advances past EVERY emitted fragment, the last one included,
        // so `next_sn` names the conduit's next value whether the walk ran to
        // completion or stopped mid-chain.
        self.sn = crate::sn::increment(self.sn_mask, self.sn);
        if !more {
            self.done = true;
        }
        Some(span)
    }
}

/// The message a fragment chain is cut from, in one of the two forms a sender
/// has it in.
#[cfg(feature = "transport-fragmentation")]
#[derive(Clone, Copy)]
pub enum FragmentBody<'a> {
    /// Already bytes: the body of a frame encoded on the heap.
    Bytes(&'a [u8]),
    /// Not yet bytes: the encoder that writes it. Each fragment runs it once
    /// and keeps only the bytes inside its own range, so the message is never
    /// written out whole anywhere (ARCHITECTURE section 9.1).
    #[cfg(feature = "transport-tx-lend")]
    Encoded(&'a BodyEncoder<'a>),
}

/// The body encoder a lent chain re-runs per fragment, as a trait object so a
/// chain over any message type is one function and not one per message type.
/// Named in every build: a group's lent push (`transport_tx::OutboundMessage`) carries one
/// whether or not its build lends slots or cuts chains.
#[cfg(any(
    feature = "alloc",
    all(feature = "transport-fragmentation", feature = "transport-tx-lend")
))]
pub type BodyEncoder<'f> = dyn crate::tx_buf::WireWrite + 'f;

/// Write ONE fragment of `body` (the range `span` names) into `buf`: the header
/// `write_fragment_head` writes, then the payload. The one producer of a
/// fragment's bytes for the heap chain and the lent chain alike, so the two put
/// the same bytes on the wire.
///
/// Answers the length of the message the fragment was cut from: the encoder runs
/// to its end whatever the fragment keeps, so a fragment's write measures the
/// message, and a plan measured by its first fragment
/// ([`FragmentPlan::measured_by_first`]) is told the length by it. A fragment that
/// carries none of the message (the stop fragment) reads none of it and answers
/// its span's end.
///
/// On a fixed buffer (a lent slot) a fragment that does not fit is an
/// `Err(CodecError::BufferOverflow)` and the caller gives the slot back.
#[cfg(feature = "transport-fragmentation")]
pub fn write_fragment(
    buf: &mut EncodeBuf<'_>,
    span: &FragmentSpan,
    body: FragmentBody<'_>,
    reliable: bool,
    ext_qos: Option<Priority>,
) -> Result<usize, CodecError> {
    write_fragment_head(
        buf,
        crate::sn::to_wire(span.sn),
        reliable,
        span.more,
        span.first,
        span.drop_marker,
        ext_qos,
    )?;
    if span.start == span.end {
        return Ok(span.end);
    }
    let reached = match body {
        FragmentBody::Bytes(bytes) => {
            TxBuf::append(
                buf,
                bytes
                    .get(span.start..span.end)
                    .ok_or(CodecError::BufferOverflow)?,
            )?;
            bytes.len()
        }
        #[cfg(feature = "transport-tx-lend")]
        FragmentBody::Encoded(encode) => {
            let mut window = crate::tx_buf::Window::new(span.start, span.end);
            buf.through_window(&mut window, |windowed| {
                encode.write_body(&mut TxSink::new(windowed))
            })
            .ok_or(CodecError::BufferOverflow)??;
            window.reached()
        }
    };
    // The message reaches the fragment's end, and passes it when more follow. An
    // encoder that wrote less is not the message the plan was cut from, and a
    // message that ends at a fragment saying more follow would leave a chain no
    // fragment ends: refused rather than sent.
    let short = if span.more {
        reached <= span.end
    } else {
        reached < span.end
    };
    if short {
        return Err(CodecError::BufferOverflow);
    }
    Ok(reached)
}

/// Write the stop fragment at `sn` ([`FragmentSpan::stop`]) into `buf`: its head alone, as it
/// carries none of the message, so the bytes [`write_fragment`] writes for that span without
/// the message's writer.
#[cfg(feature = "transport-fragmentation")]
pub fn write_stop_fragment(
    buf: &mut EncodeBuf<'_>,
    sn: crate::sn::Sn,
    reliable: bool,
    ext_qos: Option<Priority>,
) -> Result<(), CodecError> {
    let span = FragmentSpan::stop(sn);
    write_fragment_head(
        buf,
        crate::sn::to_wire(span.sn),
        reliable,
        span.more,
        span.first,
        span.drop_marker,
        ext_qos,
    )
}

/// R2238 (open-debt item 580) — the STOP FRAGMENT that announces an abandoned
/// chain: a payload-less `T_MID_FRAGMENT` carrying the `0x3 Drop` marker
/// (`FRAGMENT_DROP_EXT_HEADER`, private to this module — a code span rather
/// than an intra-doc link, which on a public item's docs is a BROKEN link and
/// spends the Layer C1bz budget) at `sn`, with M (more) SET.
///
/// The shape mirrors upstream's ephemeral stop batch (`common/pipeline.rs`:
/// `more: true`, `ext_first: None`, `ext_drop: Some(..)`, empty payload) —
/// with the one difference that decides the whole item: here the empty
/// payload is written, so the message actually reaches the wire. Upstream
/// hands the same empty payload to a codec whose `siphon` refuses a
/// zero-length read and rewinds the header away with it.
///
/// M is set because the chain did NOT complete; a receiver that ignores the
/// marker (a patch-0 peer) then treats this as one more continuation
/// fragment and stays in the same state it was already in, rather than being
/// told a truncated chain ended cleanly.
#[cfg(all(feature = "transport-fragmentation", feature = "alloc"))]
pub fn build_fragment_drop_wire(sn: u64, reliable: bool, ext_qos: Option<Priority>) -> Vec<u8> {
    build_fragment_wire(sn, &[], reliable, true, false, true, ext_qos)
}

/// Encode one `T_MID_FRAGMENT` wire frame: a `[flags | T_MID_FRAGMENT]`
/// transport-message header byte (R/M/Z ride the header) followed by the
/// `wz_codecs::fragment` codec body (`VLE(sn) + tail payload`). The body is
/// the byte-verified SSOT — `layer3_fragment.rs` checks `Fragment::encode`
/// against zenoh-pico `_z_fragment_encode`, and `inbound.rs` decodes the
/// symmetric shape — so production TX shares it rather than re-deriving the
/// VLE wire. Mirrors zenoh-pico, where `_z_transport_message_encode` writes the
/// header and the fragment codec writes the body.
///
/// `first` (the chain's leading fragment) sets the header `Z` bit and inserts
/// the `FRAGMENT_FIRST_EXT_HEADER` (`0x02`) ext byte between `VLE(sn)` and
/// the payload — the chain-start marker a protocol-patch >= 1 peer requires.
/// R2417 — the three private constants and the private writer this paragraph
/// and the two below NAME are no longer LINKED, because this function is now
/// `pub` and an intra-doc link from public documentation to a private item is
/// a broken link the doc-link ratchet counts. They are code spans instead:
/// the reader gets the same names, and the gate is told the truth. Composed
/// here rather than in the
/// fragment codec, symmetric with `inbound.rs`'s hand-rolled `T_MID_FRAGMENT`
/// Z-gated ext-chain decode (the codec stays a pure `VLE(sn) + tail` SSOT; the
/// transport-level R/M/Z flags + ext chain live at this frame-composer layer).
///
/// R311y215 — `ext_qos` (`Some` iff a QoS chain) prepends a z64 `ext_qos`
/// (`qos_entry`) ahead of any `FRAGMENT_FIRST` marker, in zenoh's
/// id-ascending order (`0x1` QoS, then `0x2` First;
/// `zenoh-codec/src/transport/fragment.rs`). The ext-chain `Z` header bit is set
/// whenever EITHER ext is present; the QoS ext carries the chain-continuation
/// bit iff the First marker follows it.
///
/// R2238 — `drop_marker` appends the `0x3 Drop` ext
/// (`FRAGMENT_DROP_EXT_HEADER`) LAST, keeping the same id-ascending order
/// (`0x1` QoS, `0x2` First, `0x3` Drop). Every entry ahead of it now carries
/// the chain-continuation bit, which is why `first` gates that bit through
/// `drop_marker` too rather than being the chain's assumed tail. Production
/// reaches this through `build_fragment_drop_wire`, where `first` is false
/// and the payload empty; the two are nonetheless INDEPENDENT here, because
/// zenoh's own header codec writes `ext_first` and `ext_drop` from separate
/// `Option`s and a wz reader that could not decode the pair would be reading
/// a shape upstream can emit.
///
/// R2417 — `pub` so a FIXTURE that has to speak a chain-start cannot spell the
/// marker itself. The multicast beacon now announces this node's patch level,
/// so a multicast peer admitted through the real encoder is held to the marker
/// contract, and every hand-built marker-less chain in a test became a wire no
/// such peer emits. One producer for that wire is the point: a second spelling
/// of the `0x2` byte in a test fixture is the drift this composer exists to
/// prevent, and it would drift SILENTLY, since a fixture that disagrees with
/// production still parses.
/// R2448 — the gate NAMES what the body uses instead of the capability it
/// serves. Spelling ONE `T_MID_FRAGMENT` message is a CODEC-level act
/// (`codec-fragment`: the `wz_codecs::fragment` body this writes, plus the
/// `crate::extfragment` marker ids); deciding to SPLIT a frame into a chain
/// stays `transport-fragmentation` (`FragmentChain`, `fragment_body`,
/// `fragment_chunk_size`, `build_fragment_drop_wire`). `reassembly` is the
/// second conjunct because `crate::extfragment` — the marker-id SSOT this
/// reads — is itself `any(reassembly, transport-fragmentation)`, so the pair
/// is exactly "carries the fragment codec AND is in the fragment business at
/// all". `transport-fragmentation` implies BOTH conjuncts
/// (`= ["reassembly", "codec-fragment", "alloc"]`), so no build that had this
/// composer loses it.
///
/// What that admits is the RX-only build's FIXTURE: an `reassembly` peer
/// cannot fragment, but a test that feeds it a chain must spell the wire a
/// fragmenting peer emits, and R2417's one-producer rule says that spelling
/// exists once. Under the old gate it did not exist there at all, and the
/// multicast fragment-RX fixture in `wz-runtime-tokio`'s `multicast_glue`
/// referenced it anyway — a break that only `--features
/// transport-multicast,reassembly` could show, which no local gate builds
/// (hosted Layers C3 and C1q both died on it, one error, two lanes).
#[cfg(all(feature = "codec-fragment", feature = "reassembly", feature = "alloc"))]
pub fn build_fragment_wire(
    sn: u64,
    payload: &[u8],
    reliable: bool,
    more: bool,
    first: bool,
    drop_marker: bool,
    ext_qos: Option<Priority>,
) -> Vec<u8> {
    #[cfg(feature = "transport-qos")]
    let has_qos = ext_qos.is_some();
    #[cfg(not(feature = "transport-qos"))]
    let has_qos = false;
    let qos_reserve = if has_qos { QOS_EXT_WIRE_BYTES } else { 0 };
    let mut wire = Vec::with_capacity(
        FRAG_HEADER_BUDGET
            .saturating_add(payload.len())
            .saturating_add(usize::from(first))
            .saturating_add(usize::from(drop_marker))
            .saturating_add(qos_reserve),
    );
    let head = write_fragment_head_to(
        &mut sce_forge_runtime::codec::VecSink::new(&mut wire),
        sn,
        reliable,
        more,
        first,
        drop_marker,
        ext_qos,
    );
    // A growing vector refuses no write: the error type has no value.
    match head {
        Ok(()) => {}
        Err(never) => match never {},
    }
    // The payload is the codec's raw tail (`Fragment::encode` is
    // `write_vle_u64 + write_bytes`, no length prefix), so appending it after
    // the head is the bytes the codec writes for the two together.
    wire.extend_from_slice(payload);
    wire
}

/// Everything of one `T_MID_FRAGMENT` before its payload, written by the
/// header's document (`sources/codecs/transport_fragment_header.scxml`): the
/// header byte (R / M, and Z derived from the chain), `VLE(sn)`, and the
/// extension chain in id-ascending order (`0x1` QoS, `0x2` First, `0x3` Drop).
/// `build_fragment_wire` appends the payload to it on the heap; a lent chain
/// writes the same head into a slot and the payload after it, so the head has
/// one producer.
///
/// On a fixed buffer a head that does not fit is an
/// `Err(CodecError::BufferOverflow)`.
// Out of line: a chain's fragments and its stop fragment write this head, and inlined into each
// writer it cost more than the call.
#[cfg(all(feature = "codec-fragment", feature = "reassembly"))]
#[inline(never)]
pub fn write_fragment_head(
    buf: &mut EncodeBuf<'_>,
    sn: u64,
    reliable: bool,
    more: bool,
    first: bool,
    drop_marker: bool,
    ext_qos: Option<Priority>,
) -> Result<(), CodecError> {
    // Laid out over the session's one sink and stored by its one store: a buffer that hands out
    // no window (a count of the transmit buffer) is written in turn.
    crate::lent_layout::store_tx(
        &mut TxSink::new(buf),
        true,
        &|out: &mut crate::lent_layout::Layout<'_>| {
            let Ok(()) =
                write_fragment_head_to(out, sn, reliable, more, first, drop_marker, ext_qos);
            Ok(())
        },
    )
}

/// The Fragment head [`write_fragment_head`] writes, into any sink: a sink
/// that cannot refuse a write gets an error type with no value.
#[cfg(all(feature = "codec-fragment", feature = "reassembly"))]
fn write_fragment_head_to<K: sce_forge_runtime::codec::SceSink>(
    w: &mut K,
    sn: u64,
    reliable: bool,
    more: bool,
    first: bool,
    drop_marker: bool,
    ext_qos: Option<Priority>,
) -> Result<(), K::Error> {
    // Written by hand, as zenoh-pico's `_z_fragment_encode` writes it from its fields: the chain in
    // id order, QoS, First, Drop, each entry's `Z` set while another follows and the header's
    // while any does. The tests hold it to the bytes the header's document writes.
    #[cfg(not(feature = "transport-qos"))]
    let ext_qos: Option<core::convert::Infallible> = {
        let _ = ext_qos;
        None
    };
    let mut header = wire_const::T_MID_FRAGMENT;
    if reliable {
        header |= wire_const::FLAG_T_FRAGMENT_R;
    }
    if more {
        header |= wire_const::FLAG_T_FRAGMENT_M;
    }
    if ext_qos.is_some() || first || drop_marker {
        header |= wire_const::FLAG_T_Z;
    }
    w.write_u8(header)?;
    w.write_vle_u64(sn)?;
    #[cfg(feature = "transport-qos")]
    if let Some(priority) = ext_qos {
        w.write_bytes(&qos_entry(priority, first || drop_marker))?;
    }
    if first {
        w.write_u8(chained(FRAGMENT_FIRST_EXT_HEADER, drop_marker))?;
    }
    if drop_marker {
        w.write_u8(chained(FRAGMENT_DROP_EXT_HEADER, false))?;
    }
    Ok(())
}

/// Encode one `T_MID_FRAME` wire frame from its explicit fields: the Frame
/// header (`R` from `reliable`, `Z` iff `ext_qos` is present, `VLE(sn)`, the
/// optional `ext_qos`) as `begin_frame` writes it, then `payload` verbatim.
///
/// The Frame twin of `build_fragment_wire`, with the same shape and for the
/// same reason: a caller that has to SAY every field (the transport build door
/// in `wz-capture`) takes `sn` and `ext_qos` as given, and only `Z` and the
/// width of the VLE are derived from them. The VLE is the codec's at every
/// value, nine bytes for the top bucket as upstream reads it
/// (`commons/zenoh-codec/src/core/zint.rs` @ `const fn vle_len(x: u64) -> usize {`).
///
/// `ext_qos` is written as `begin_frame` writes it (never chained: a Frame
/// carries no other extension), so its presence is the caller's decision and a
/// DEFAULT priority is written when it is asked for.
#[cfg(all(feature = "codec-frame", feature = "transport-qos", feature = "alloc"))]
pub fn build_frame_wire(
    sn: u64,
    payload: &[u8],
    reliable: bool,
    ext_qos: Option<Priority>,
) -> Vec<u8> {
    // header + the widest VLE + a possible `[0x31][VLE(priority)]`, as
    // `encode_frame_envelope` reserves.
    let mut wire = Vec::with_capacity(payload.len().saturating_add(12));
    let head = write_frame_head(
        &mut sce_forge_runtime::codec::VecSink::new(&mut wire),
        sn,
        frame_flags(reliable),
        ext_qos,
    );
    // A growing vector refuses no write: the error type has no value.
    match head {
        Ok(()) => {}
        Err(never) => match never {},
    }
    wire.extend_from_slice(payload);
    wire
}

/// R311ko — terminal framing for one multicast outbound emission: the
/// already-encoded `T_MID_FRAME` passes through when it fits `mtu`
/// (the group batch budget, `MulticastParams::batch_size`), else its
/// network-message body — the tail after the 1-byte header + `VLE(sn)` —
/// re-frames as a `T_MID_FRAGMENT` chain (zenoh-pico
/// `_z_transport_tx_send_n_msg_inner` -> `_z_transport_tx_send_fragment`,
/// common/tx.c — multicast rides the same common TX path). The multicast
/// twin of a send place's chain, hosted here
/// (pure, driver-free) so the AP drive loop and a future MCU multicast
/// loop share one egress SSOT — the TX mirror of
/// the group's fragment ingest (`multicast_dispatch::ingest_multicast_fragment_in_place`).
///
/// SN policy (pico parity, `_z_transport_tx_send_fragment_inner`): the
/// oversize frame's already-minted `sn` IS the first fragment SN, and
/// each further fragment mints the channel's next — the drive loop owns
/// `tx_sn` exclusively, so the chain stays ring-consecutive by
/// construction and no SN is ever skipped. A send place's chain keeps the
/// same SN policy. The follow-on mints
/// advance `tx_sn`, so the next JOIN beacon advertises the post-chain `next_*`.
///
/// Without `transport-fragmentation` the frame passes through whatever
/// its size (zenoh-pico "Sending the message required fragmentation
/// feature that is deactivated") — the signature stays stable so the
/// drive loop carries no cfg at the call site.
#[cfg(feature = "alloc")]
pub fn multicast_frame_or_fragments(
    frame: Vec<u8>,
    sn: crate::sn::Sn,
    reliable: bool,
    mtu: usize,
    tx_sn: &mut crate::sn::MulticastTxConduits,
    ext_qos: Option<Priority>,
) -> Vec<Vec<u8>> {
    // R311y227 — a qos multicast frame carries its `ext_qos` (id 0x1) exactly as
    // the unicast per-priority path does: the fragment re-frame re-emits that ext
    // on EVERY fragment and slices the frame body PAST it ([`frame_wire_body`]),
    // and the follow-on SNs mint on the SAME priority conduit the head frame drew
    // (`ext_qos.unwrap_or(DEFAULT)`) so a fragment chain never splits across
    // conduits (the per-(priority,reliability) reassembly key stays intact). A
    // `None` chain (DEFAULT / non-qos group) is byte-identical to the pre-qos
    // re-frame — the pico-faithful 2-channel path, where `tx_sn` collapses to the
    // single conduit and `mint` ignores the priority.
    #[cfg(feature = "transport-fragmentation")]
    if frame.len() > mtu {
        let body = frame_wire_body(&frame, crate::sn::to_wire(sn), ext_qos);
        // `fragment_count` / `fragment_body` size chunks against the per-fragment
        // ext_qos width iff a qos chain; `ext_qos.is_some()` is that flag, and it
        // is always false without `transport-qos` (the emit passes `None`).
        let qos = ext_qos.is_some();
        let count = fragment_count(body.len(), mtu, qos);
        let mint_priority = ext_qos.unwrap_or(Priority::DEFAULT);
        let mask = tx_sn.mask();
        for _ in 1..count {
            tx_sn.mint(mint_priority, reliable);
        }
        return fragment_body(body, reliable, mtu, sn, mask, ext_qos);
    }
    #[cfg(not(feature = "transport-fragmentation"))]
    let _ = (sn, reliable, mtu, tx_sn, ext_qos);
    alloc::vec![frame]
}

// Each frame test builds a payload via a sibling codec builder, so the
// whole module gates on the union of those codecs (the ungated
// encode_frame_with_interest path has its coverage in the layer3 interop
// tests, not here).
#[cfg(all(
    test,
    feature = "alloc",
    any(
        feature = "codec-push",
        feature = "codec-declare",
        feature = "request-query",
        feature = "codec-response",
        feature = "codec-response-final"
    )
))]
mod tests {
    use super::*;
    // parse_inbound / InboundFrame / Push are named only by the
    // encode_frame_with_push round-trip test (codec-push).
    #[cfg(feature = "codec-push")]
    use crate::inbound::{parse_inbound, InboundFrame};
    #[cfg(feature = "request-query")]
    use crate::request_build::build_request_query;
    #[cfg(feature = "codec-response")]
    use crate::response_build::build_response_reply;
    #[cfg(feature = "codec-response-final")]
    use crate::response_final_build::build_response_final;
    #[cfg(feature = "codec-push")]
    use wz_codecs::lent::Push;
    // `vec!` and `Vec` for the tests that build a message of several shapes; `Vec` is the crate's
    // `alloc` one, which the module root already imports.
    #[cfg(all(feature = "codec-push", feature = "alloc"))]
    use alloc::vec;
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-declare",
        feature = "request-query",
        feature = "codec-response",
        feature = "codec-response-final"
    ))]
    use wz_codecs_test_support::TestWire;

    /// `encode_frame_with_push` composes the transport-envelope
    /// header byte (T_MID_FRAME | parent_flags) with the
    /// `Frame.wire()` body (VLE(sn) + payload). With reliable=true
    /// the FLAG_T_FRAME_R bit appears in the header byte.
    /// A `Push::default()` whose Put carries an explicit, empty payload.
    ///
    /// The payload's layout is the extension chain's (`msg_put.scxml`), so these
    /// tests name it: an empty inline payload, which is what the default used to
    /// mean.
    #[cfg(feature = "codec-push")]
    fn empty_payload_push() -> crate::wire::PushOwned {
        let mut push = Push::default();
        if let wz_codecs::lent::PushVariant::CodecZenohMsgPut(put) = &mut push.body {
            put.payload_len = Some(0).into();
            put.extensions_has_0x12 = wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                extensions: None,
                payload: sce_forge_runtime::codec::Bytes::try_from(&[] as &[u8]).unwrap(),
            };
        }
        push.try_into_owned_in::<crate::wire::WireStorage>()
            .unwrap()
    }

    /// The capacity hint of a Push is exactly what [`push_body`] writes, for the shapes a Push
    /// takes: the lend path asks a link for a slot of this size, and a slot a byte too small is a
    /// refused send, while a hint far above is a buffer the message pays for and does not use.
    #[cfg(all(feature = "codec-push", feature = "alloc"))]
    #[test]
    fn the_push_capacity_hint_is_what_the_body_writes() {
        use crate::metadata::PushMetadata;
        use crate::push_build::{
            build_push_aliased, build_push_del_literal, build_push_del_literal_with_meta,
            build_push_literal, build_push_literal_with_meta,
        };
        use crate::qos::CongestionControl;
        use crate::sample::{EncodingHint, QosLevel, SourceInfo, TimestampHint};

        let long_key = "a/".repeat(100) + "z";
        let stamp = TimestampHint::new(u64::MAX, &[0xAB; 16]).unwrap();
        let encoded = EncodingHint {
            packed_id: u32::MAX,
            schema: Some(b"application/x-schema".repeat(3)),
        };
        let everything = PushMetadata {
            timestamp: Some(&stamp),
            encoding: Some(encoded.view()),
            source_info: Some(SourceInfo {
                zid: [0xCD; 16],
                zid_len: 16,
                eid: u32::MAX,
                sn: u32::MAX,
            }),
            attachment: Some(&[7; 300]),
            qos: Some(QosLevel::DEFAULT.with_congestion(CongestionControl::Block)),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        };
        let shapes: Vec<(&str, crate::wire::PushOwned)> = vec![
            ("literal", build_push_literal("demo/x", b"payload").unwrap()),
            ("empty", build_push_literal("", b"").unwrap()),
            ("long key", build_push_literal(&long_key, b"p").unwrap()),
            (
                "2 KiB",
                build_push_literal("demo/x", &vec![1u8; 2048]).unwrap(),
            ),
            (
                "aliased",
                build_push_aliased(crate::wire_id::ExprId::MAX, Some("tail"), b"v").unwrap(),
            ),
            ("delete", build_push_del_literal("demo/x").unwrap()),
            (
                "all metadata",
                build_push_literal_with_meta("demo/x", b"payload", &everything).unwrap(),
            ),
            (
                "delete with metadata",
                build_push_del_literal_with_meta("demo/x", &everything).unwrap(),
            ),
        ];
        for (shape, push) in shapes {
            let mut wire = Vec::new();
            {
                let mut sink = TxSink::new(&mut wire);
                push_body(&push)(&mut sink).expect("a Vec grows");
            }
            let hint = push_capacity_hint(&push);
            assert_eq!(
                hint,
                wire.len(),
                "{shape}: the hint is not the {} bytes the body writes",
                wire.len()
            );
        }
    }

    /// The length the lend-only build asks a slot for (each body writer run into a count,
    /// `tx_buf::encoded_len`) is the codec's measure of the same message, for every owned kind
    /// that build sends through its dispatch: a Push of each shape, a Declare, a Request, a
    /// Response and a ResponseFinal.
    #[cfg(all(feature = "codec-push", feature = "alloc"))]
    #[test]
    fn the_counted_length_of_each_body_is_the_codecs_measure() {
        use crate::push_build::{build_push_del_literal, build_push_literal};
        use crate::tx_buf::encoded_len;
        for push in [
            build_push_literal("demo/x", b"payload").unwrap(),
            build_push_literal("", b"").unwrap(),
            build_push_literal("demo/x", &vec![3u8; 70_000]).unwrap(),
            build_push_del_literal("demo/x").unwrap(),
        ] {
            assert_eq!(
                encoded_len(&push_body(&push)),
                wz_codecs::push::PushWire::measure(&push).len()
            );
        }
        #[cfg(feature = "codec-declare")]
        {
            let declare = fx::stamped(fx::declare(fx::decl_kexpr(7, "demo/test")));
            assert_eq!(
                encoded_len(&|sink: &mut TxSink<'_>| declare.encode(sink)),
                wz_codecs::declare::DeclareWire::measure(&declare).len()
            );
        }
        #[cfg(feature = "request-query")]
        {
            let request = build_request_query(
                42,
                crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            )
            .unwrap();
            assert_eq!(
                encoded_len(&|sink: &mut TxSink<'_>| request.encode(sink)),
                wz_codecs::request::RequestWire::measure(&request).len()
            );
        }
        #[cfg(feature = "codec-response")]
        {
            let response = build_response_reply(
                42,
                crate::wire_key::WireKey::literal("k").expect("a literal key"),
                b"v",
            )
            .unwrap();
            assert_eq!(
                encoded_len(&|sink: &mut TxSink<'_>| response.encode(sink)),
                wz_codecs::response::ResponseWire::measure(&response).len()
            );
        }
        #[cfg(feature = "codec-response-final")]
        {
            let response_final = build_response_final(42, crate::sample::QosLevel::DEFAULT);
            assert_eq!(
                encoded_len(&|sink: &mut TxSink<'_>| response_final.encode(sink)),
                wz_codecs::response_final::ResponseFinalWire::measure(&response_final).len()
            );
        }
    }

    /// ARCHITECTURE section 9.1: the codec writes directly into a pool slot. A
    /// slot's storage is a fixed slice, so the frame that lands there has to be
    /// the bytes the heap path makes, or a link handed the slot would send a
    /// different frame than the one every other test in this module pins.
    #[cfg(feature = "codec-push")]
    #[test]
    fn a_frame_encoded_into_a_fixed_buffer_is_the_heap_frames_bytes() {
        use crate::tx_buf::SliceTxBuf;
        for reliable in [false, true] {
            // A VLE sn of one, two and three bytes: the prefix is the part a
            // different destination could get wrong.
            for sn in [0x7Fu64, 0x80, 0x4000] {
                let want = encode_frame_with_push(sn, empty_payload_push(), reliable);
                let push = empty_payload_push();
                let mut storage = [0u8; 256];
                let mut slot = SliceTxBuf::new(&mut storage);
                encode_frame_envelope_into(
                    &mut EncodeBuf::from(&mut slot),
                    sn,
                    frame_flags(reliable),
                    None,
                    push_body(&push),
                )
                .expect("the frame fits the slot");
                assert_eq!(
                    slot.as_slice(),
                    want.as_slice(),
                    "sn {sn:#x} reliable {reliable}"
                );
            }
        }
    }

    /// The boundary is the frame's own length: a slot exactly that long takes
    /// the frame and one a byte short refuses it. A fixed buffer that panicked
    /// (or silently truncated) would be a transmit path that corrupts or dies on
    /// the first oversize message, which is what the heap `Vec` could never do.
    #[cfg(feature = "codec-push")]
    #[test]
    fn a_frame_one_byte_past_the_fixed_buffer_is_refused_and_the_exact_fit_is_not() {
        use crate::tx_buf::SliceTxBuf;
        let want = encode_frame_with_push(0x80, empty_payload_push(), true);
        let push = empty_payload_push();

        let mut exact = alloc::vec![0u8; want.len()];
        let mut slot = SliceTxBuf::new(&mut exact);
        encode_frame_envelope_into(
            &mut EncodeBuf::from(&mut slot),
            0x80,
            frame_flags(true),
            None,
            push_body(&push),
        )
        .expect("a slot of exactly the frame's length takes it");
        assert_eq!(slot.as_slice(), want.as_slice());

        let mut short = alloc::vec![0u8; want.len() - 1];
        let mut slot = SliceTxBuf::new(&mut short);
        assert_eq!(
            encode_frame_envelope_into(
                &mut EncodeBuf::from(&mut slot),
                0x80,
                frame_flags(true),
                None,
                push_body(&push),
            ),
            Err(CodecError::BufferOverflow),
            "a frame one byte past the slot is an error and not a panic"
        );
    }

    /// The Frame header lands in its buffer in one write, whatever the width of its SN and whether
    /// it carries the QoS extension, and is the bytes the codec writes; a buffer too short for it
    /// is left as it was. Turned red by a header written into its buffer a byte or a field at a
    /// time, each a call of the buffer's dispatch.
    #[cfg(all(
        feature = "codec-push",
        feature = "transport-tx-lend",
        feature = "alloc"
    ))]
    #[test]
    fn a_frame_header_lands_in_one_write_or_not_at_all() {
        struct Counting {
            bytes: alloc::vec::Vec<u8>,
            room: usize,
            writes: usize,
        }
        impl TxBuf for Counting {
            type Error = CodecError;
            fn len(&self) -> usize {
                self.bytes.len()
            }
            fn as_slice(&self) -> &[u8] {
                &self.bytes
            }
            fn truncate(&mut self, len: usize) {
                self.bytes.truncate(len);
            }
            fn append(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
                self.writes += 1;
                if self.bytes.len() + bytes.len() > self.room {
                    return Err(CodecError::BufferOverflow);
                }
                self.bytes.extend_from_slice(bytes);
                Ok(())
            }
        }
        let mut compared = 0usize;
        for reliable in [false, true] {
            for ext_qos in [None, Some(Priority::Control)] {
                for sn in [0u64, 0x7F, 0x80, 0x4000, u64::from(u32::MAX)] {
                    let mut want = alloc::vec::Vec::new();
                    write_frame_head(
                        &mut TxSink::over(&mut want),
                        sn,
                        frame_flags(reliable),
                        ext_qos,
                    )
                    .expect("a vector grows");
                    let mut buf = Counting {
                        bytes: alloc::vec::Vec::new(),
                        room: usize::MAX,
                        writes: 0,
                    };
                    let probe: &mut dyn TxBuf<Error = CodecError> = &mut buf;
                    begin_frame(
                        &mut EncodeBuf::from(probe),
                        sn,
                        frame_flags(reliable),
                        ext_qos,
                    )
                    .expect("room");
                    assert_eq!(buf.bytes, want, "sn {sn:#x} reliable {reliable}");
                    assert_eq!(buf.writes, 1, "sn {sn:#x} reliable {reliable}");

                    let mut short = Counting {
                        bytes: alloc::vec![9],
                        room: want.len(),
                        writes: 0,
                    };
                    let probe: &mut dyn TxBuf<Error = CodecError> = &mut short;
                    assert_eq!(
                        begin_frame(
                            &mut EncodeBuf::from(probe),
                            sn,
                            frame_flags(reliable),
                            ext_qos
                        ),
                        Err(CodecError::BufferOverflow)
                    );
                    assert_eq!(
                        short.bytes,
                        [9],
                        "a refused header leaves the buffer as it was"
                    );
                    compared += 1;
                }
            }
        }
        assert_eq!(compared, 20);
    }

    /// The batching writer appends a message to an open frame and, when it does
    /// not fit, rolls the partial write back. Rolling back is `truncate` to the
    /// length seen before the call, and it has to leave the open frame's own
    /// bytes exactly as they were.
    #[cfg(feature = "codec-push")]
    #[test]
    fn a_refused_append_rolls_back_to_the_open_frames_prefix() {
        use crate::tx_buf::SliceTxBuf;
        let push = empty_payload_push();
        let mut storage = [0u8; 24];
        let mut slot = SliceTxBuf::new(&mut storage);
        begin_frame(&mut EncodeBuf::from(&mut slot), 5, frame_flags(true), None)
            .expect("the prefix fits");
        let open = slot.as_slice().to_vec();

        // Append bodies until one is refused; every refusal must leave the
        // buffer as the last accepted append left it.
        let mut accepted = 0usize;
        loop {
            let before = slot.len();
            let mut sink = TxSink::new(&mut slot);
            match push_body(&push)(&mut sink) {
                Ok(()) => accepted += 1,
                Err(CodecError::BufferOverflow) => {
                    slot.truncate(before);
                    assert_eq!(slot.len(), before, "the rollback restored the length");
                    break;
                }
                Err(other) => panic!("unexpected refusal: {other:?}"),
            }
        }
        assert!(accepted >= 1, "the first body fits a slot of this size");
        assert_eq!(
            &slot.as_slice()[..open.len()],
            open.as_slice(),
            "the open frame's prefix is untouched by the refused append"
        );
    }

    #[cfg(feature = "codec-push")]
    #[test]
    fn encode_frame_with_push_emits_transport_header_plus_frame_body() {
        // Empty-payload Push at sn=0 keeps the assertion focused on
        // the transport-envelope header byte and the Frame body
        // shape. Push::default()'s wire bytes are independently
        // pinned by layer3_push.rs's byte-equiv test.
        let push = empty_payload_push();
        let push_bytes = push.wire();

        // Reliable Frame at sn=0.
        let wire_reliable = encode_frame_with_push(0, empty_payload_push(), true);
        assert_eq!(
            wire_reliable[0],
            wire_const::FLAG_T_FRAME_R | wire_const::T_MID_FRAME,
            "reliable Frame must set FLAG_T_FRAME_R (0x20) on the parent header byte"
        );
        // Body shape: VLE(sn=0) = single byte 0x00, followed by
        // Push.wire() bytes verbatim.
        assert_eq!(wire_reliable[1], 0x00, "Frame.sn=0 VLE width = 1 byte 0x00");
        assert_eq!(
            &wire_reliable[2..],
            push_bytes.as_slice(),
            "tail of Frame envelope must be the Push.wire() bytes byte-for-byte"
        );

        // Best-effort Frame: same shape minus FLAG_T_FRAME_R.
        let wire_best_effort = encode_frame_with_push(0, empty_payload_push(), false);
        assert_eq!(
            wire_best_effort[0],
            wire_const::T_MID_FRAME,
            "best-effort Frame must NOT set FLAG_T_FRAME_R; only T_MID_FRAME in the header"
        );
    }

    /// `encode_frame_with_push` round-trips the sn VLE width
    /// boundaries (single-byte 0..=127, two-byte 128..=16383,
    /// etc.) so a downstream `parse_frame_payload` consumer can
    /// recover the original sn. The Frame.encode body's VLE writer
    /// is shared with layer3_frame.rs's byte-equiv coverage; this
    /// test pins the transport-envelope wrapper around it.
    #[cfg(feature = "codec-push")]
    #[test]
    fn encode_frame_with_push_carries_vle_sn_across_widths() {
        for sn in [0u64, 1, 127, 128, 16383, 16384, 1_000_000] {
            let wire = encode_frame_with_push(sn, empty_payload_push(), true);
            // Round-trip through parse_inbound to recover the
            // sn — it carries us through both the transport-header
            // byte decode AND the Frame.sn VLE decode.
            let parsed = parse_inbound(&wire).expect("parse_inbound on round-tripped Frame");
            match parsed {
                InboundFrame::Frame {
                    sn: parsed_sn,
                    reliable,
                    ..
                } => {
                    assert_eq!(parsed_sn, sn, "sn must round-trip through encode+parse");
                    assert!(
                        reliable,
                        "reliable=true → FLAG_T_FRAME_R → InboundFrame.reliable=true"
                    );
                }
                // InboundFrame intentionally omits Debug derive
                // (sce-codegen wz-codecs structs only derive
                // Default, so a wrapping `#[derive(Debug)]` here
                // would not compile). The variant's own name stands
                // in — through `kind_name`, which lives beside the
                // variants under the same `#[cfg]`s, so a new one
                // cannot arrive here as a stale spelling. The
                // hand-rolled copy this replaces was a second place
                // to remember, and it was already one variant short.
                other => panic!(
                    "encode_frame_with_push must produce an InboundFrame::Frame; got {}",
                    other.kind_name()
                ),
            }
        }
    }

    /// R121g — `encode_frame_with_declare` produces the same
    /// `[parent_flags | T_MID_FRAME]` + `Frame.wire()` wrapping
    /// as `encode_frame_with_push`, with `Declare.wire()` as the
    /// inner payload bytes. Reliable / best-effort header flag
    /// behaviour mirrors the Push variant.
    #[cfg(feature = "codec-declare")]
    #[test]
    fn encode_frame_with_declare_wraps_declare_in_frame_envelope() {
        let declare = fx::stamped(fx::declare(fx::decl_kexpr(7, "demo/test")));
        let declare_bytes = declare.wire();

        let wire_reliable = encode_frame_with_declare(
            0,
            fx::stamped(fx::declare(fx::decl_kexpr(7, "demo/test"))),
            true,
        );
        assert_eq!(
            wire_reliable[0],
            wire_const::FLAG_T_FRAME_R | wire_const::T_MID_FRAME,
            "reliable Frame must set FLAG_T_FRAME_R on the parent header",
        );
        assert_eq!(wire_reliable[1], 0x00, "sn=0 VLE = single byte 0x00");
        assert_eq!(
            &wire_reliable[2..],
            declare_bytes.as_slice(),
            "Frame body tail must be Declare.wire() bytes verbatim",
        );

        let wire_best_effort = encode_frame_with_declare(
            0,
            fx::stamped(fx::declare(fx::decl_kexpr(7, "demo/test"))),
            false,
        );
        assert_eq!(
            wire_best_effort[0],
            wire_const::T_MID_FRAME,
            "best-effort Frame must omit FLAG_T_FRAME_R",
        );
    }

    /// R121j-2 — `encode_frame_with_response_final` produces the
    /// same Frame envelope wrap as the other `encode_frame_with_*`
    /// helpers, with `ResponseFinal.wire()` as the payload bytes.
    /// Reliable / best-effort header-flag behaviour mirrors the
    /// other three helpers; the production action layer hard-codes
    /// reliable=true but the helper accepts the flag for fuzz /
    /// negative-test paths.
    #[cfg(feature = "codec-response-final")]
    #[test]
    fn encode_frame_with_response_final_wraps_in_frame_envelope() {
        let rf = build_response_final(42, crate::sample::QosLevel::DEFAULT);
        let rf_bytes = rf.wire();

        let wire_reliable = encode_frame_with_response_final(
            0,
            build_response_final(42, crate::sample::QosLevel::DEFAULT),
            true,
        );
        assert_eq!(
            wire_reliable[0],
            wire_const::FLAG_T_FRAME_R | wire_const::T_MID_FRAME,
            "reliable Frame must set FLAG_T_FRAME_R on the parent header",
        );
        assert_eq!(wire_reliable[1], 0x00, "sn=0 VLE = single byte 0x00");
        assert_eq!(
            &wire_reliable[2..],
            rf_bytes.as_slice(),
            "Frame body tail must be ResponseFinal.wire() bytes verbatim",
        );

        let wire_best_effort = encode_frame_with_response_final(
            0,
            build_response_final(42, crate::sample::QosLevel::DEFAULT),
            false,
        );
        assert_eq!(
            wire_best_effort[0],
            wire_const::T_MID_FRAME,
            "best-effort Frame must omit FLAG_T_FRAME_R",
        );
    }

    /// R121j-3 — `encode_frame_with_response` produces the same
    /// `[parent_flags | T_MID_FRAME]` + `Frame.wire()` wrapping as
    /// the other helpers, with `Response.wire()` as the inner
    /// payload bytes. Reply data delivery defaults to reliable.
    #[cfg(feature = "codec-response")]
    #[test]
    fn encode_frame_with_response_wraps_response_in_frame_envelope() {
        let response = build_response_reply(
            42,
            crate::wire_key::WireKey::literal("k").expect("a literal key"),
            b"v",
        )
        .unwrap();
        let response_bytes = response.wire();

        let wire_reliable = encode_frame_with_response(
            0,
            build_response_reply(
                42,
                crate::wire_key::WireKey::literal("k").expect("a literal key"),
                b"v",
            )
            .unwrap(),
            true,
        );
        assert_eq!(
            wire_reliable[0],
            wire_const::FLAG_T_FRAME_R | wire_const::T_MID_FRAME,
            "reliable Frame must set FLAG_T_FRAME_R",
        );
        assert_eq!(wire_reliable[1], 0x00, "sn=0 VLE = 0x00");
        assert_eq!(
            &wire_reliable[2..],
            response_bytes.as_slice(),
            "Frame body tail must be Response.wire() bytes verbatim",
        );

        let wire_best_effort = encode_frame_with_response(
            0,
            build_response_reply(
                42,
                crate::wire_key::WireKey::literal("k").expect("a literal key"),
                b"v",
            )
            .unwrap(),
            false,
        );
        assert_eq!(
            wire_best_effort[0],
            wire_const::T_MID_FRAME,
            "best-effort Frame must omit FLAG_T_FRAME_R",
        );
    }

    /// The Frame's body is written from the owned fields (SCE `{Codec}Owned::encode`) and must be
    /// the bytes the borrowed projection and its `encode` wrote before (`.wire()` still takes that
    /// path), for a reply that carries the envelope extensions too: the QoS entry and the
    /// responder, which are the lists the projection bounded.
    #[cfg(feature = "codec-response")]
    #[test]
    fn encode_frame_with_response_writes_what_the_projection_wrote_with_extensions() {
        let build = || {
            crate::response_build::ResponseReplyBuilder::new(
                42,
                crate::wire_key::WireKey::literal("k/x").expect("a literal key"),
                b"payload",
            )
            .qos(crate::sample::QosLevel::DEFAULT.with_express(true))
            .responder(&[1, 2, 3, 4], 9)
            .build()
            .unwrap()
        };
        let want = build().wire();
        let frame = encode_frame_with_response(0, build(), true);
        assert!(
            want.len()
                > build_response_reply(
                    42,
                    crate::wire_key::WireKey::literal("k/x").expect("a literal key"),
                    b"payload"
                )
                .unwrap()
                .wire()
                .len(),
            "the extensions are on the wire, or this test compares nothing",
        );
        assert_eq!(&frame[2..], want.as_slice());
    }

    #[cfg(feature = "request-query")]
    #[test]
    fn encode_frame_with_request_wraps_request_in_frame_envelope() {
        let request = build_request_query(
            42,
            crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
        )
        .unwrap();
        let request_bytes = request.wire();

        let wire_reliable = encode_frame_with_request(
            0,
            build_request_query(
                42,
                crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            )
            .unwrap(),
            true,
        );
        assert_eq!(
            wire_reliable[0],
            wire_const::FLAG_T_FRAME_R | wire_const::T_MID_FRAME,
            "reliable Frame must set FLAG_T_FRAME_R on the parent header",
        );
        assert_eq!(wire_reliable[1], 0x00, "sn=0 VLE = single byte 0x00");
        assert_eq!(
            &wire_reliable[2..],
            request_bytes.as_slice(),
            "Frame body tail must be Request.wire() bytes verbatim",
        );

        let wire_best_effort = encode_frame_with_request(
            0,
            build_request_query(
                42,
                crate::wire_key::WireKey::from_parts(7, None).expect("a key"),
            )
            .unwrap(),
            false,
        );
        assert_eq!(
            wire_best_effort[0],
            wire_const::T_MID_FRAME,
            "best-effort Frame must omit FLAG_T_FRAME_R",
        );
    }

    /// An OAM id past `u16::MAX` must be REFUSED at the emit boundary, not
    /// written and left for every peer to truncate onto a different addressee.
    ///
    /// R311y880, closing R311y879's carry 3. The read side truncates
    /// (`wire_const::oam_id_from_wire`) because a reader must render what the
    /// network delivered; the emit side refuses because a sender can decline to
    /// produce a message whose addressee it cannot express. `0x1_0001` is the
    /// value that makes the difference visible: every conforming peer is
    /// delivered `OAM_LINKSTATE_ID` and walks the body as a topology
    /// advertisement.
    #[test]
    #[cfg(all(
        feature = "codec-linkstate",
        feature = "codec-push",
        feature = "session-unicast",
        feature = "alloc"
    ))]
    fn an_oam_id_past_u16_is_refused_at_the_emit_boundary() {
        use wz_codecs::ext_unit::ExtUnit;
        use wz_codecs::oam::{OamOwned, OamOwnedVariant};

        let ok = OamOwned {
            header: wire_const::N_MID_OAM,
            id: u64::from(wire_const::OAM_LINKSTATE_ID),
            extensions: Default::default(),
            body: OamOwnedVariant::CodecZenohExtUnit(ExtUnit {}),
        };
        let mut buf: Vec<u8> = Vec::new();
        let mut sink = TxSink::new(&mut buf);
        oam_body(&ok)(&mut sink).expect("an addressable id encodes");

        // The CONTROL is the pair: the same message differing ONLY in bits no
        // peer reads is the one that must not ship.
        let wide = OamOwned {
            id: 0x1_0001,
            ..ok.clone()
        };
        let mut buf: Vec<u8> = Vec::new();
        let mut sink = TxSink::new(&mut buf);
        assert_eq!(
            oam_body(&wide)(&mut sink),
            Err(CodecError::VleWidthOverflow),
            "0x1_0001 is delivered as OAM_LINKSTATE_ID; wz must not emit it"
        );
    }
}

#[cfg(all(test, feature = "transport-fragmentation"))]
mod chain_frames_tests {
    use super::{chain_frames, fragment_chunk_size};

    /// A body that fits one chunk is one frame; past it, one frame per chunk, rounded up; an
    /// empty body is still one frame. The count is never below the plan's for either chunk.
    #[test]
    fn a_chain_is_counted_by_its_narrowest_chunk_and_never_short() {
        let mtu = 100;
        let chunk = fragment_chunk_size(mtu, true);
        assert_eq!(chain_frames(0, mtu), 1);
        assert_eq!(chain_frames(chunk, mtu), 1);
        assert_eq!(chain_frames(chunk + 1, mtu), 2);
        assert_eq!(chain_frames(3 * chunk, mtu), 3);
        assert_eq!(chain_frames(3 * chunk + 1, mtu), 4);
        for len in 1usize..1000 {
            let plain = len.div_ceil(fragment_chunk_size(mtu, false)).max(1);
            assert!(chain_frames(len, mtu) >= plain, "{len} bytes");
        }
    }
}

// The fragmenting send and the fragment it decodes to are the heap profile's (`alloc`).
#[cfg(all(test, feature = "transport-fragmentation", feature = "alloc"))]
mod fragment_tests {
    use super::{
        build_fragment_drop_wire, build_fragment_wire, fragment_body, fragment_count,
        write_fragment, write_stop_fragment, FragmentBody, FragmentChain, FragmentSpan,
    };
    use crate::inbound::{parse_inbound, InboundFrame};
    use crate::qos::Priority;
    use alloc::vec::Vec;
    use wz_codecs::wire_const;

    /// A plan sent back to each span it yielded yields that span again and then the rest of the
    /// chain, span for span the walk it was taken from, the last span among them. Turned red by a
    /// rewind that keeps the walk's offset or number, or one that leaves a plan that yielded its
    /// last span done.
    #[test]
    fn a_plan_sent_back_to_a_span_walks_on_from_it() {
        use super::FragmentPlan;

        let mask = crate::sn::mask_from_res(0x02);
        let mut whole = FragmentPlan::new(100, 40, 9, mask, None);
        let spans: Vec<FragmentSpan> = core::iter::from_fn(|| whole.next_span()).collect();
        assert!(spans.len() > 2, "a chain of three or more");
        for at in 0..spans.len() {
            let mut plan = FragmentPlan::new(100, 40, 9, mask, None);
            let walked: Vec<FragmentSpan> = (0..=at).filter_map(|_| plan.next_span()).collect();
            plan.back_to(&walked[at]);
            let again: Vec<FragmentSpan> = core::iter::from_fn(|| plan.next_span()).collect();
            assert_eq!(again, spans[at..], "the walk on from span {at}");
        }
    }

    /// The stop fragment's writer writes the bytes the fragment writer writes for the stop span,
    /// on both channels, with and without `ext_qos`, at numbers that take one VLE byte and more.
    /// Turned red by a stop fragment whose head differs from its span's in any marker or flag.
    #[test]
    fn the_stop_fragment_is_the_fragment_of_the_stop_span() {
        for sn in [0, 1, 0x7f, 0x80, 0x3fff] {
            for reliable in [false, true] {
                for ext_qos in [None, Some(Priority::InteractiveHigh)] {
                    let mut stop = Vec::new();
                    crate::tx_buf::over_vec(&mut stop, |buf| {
                        write_stop_fragment(buf, sn, reliable, ext_qos)
                    })
                    .expect("a stop fragment encodes");
                    let mut want = Vec::new();
                    crate::tx_buf::over_vec(&mut want, |buf| {
                        write_fragment(
                            buf,
                            &FragmentSpan::stop(sn),
                            FragmentBody::Bytes(&[]),
                            reliable,
                            ext_qos,
                        )
                    })
                    .expect("the stop span encodes");
                    assert_eq!(stop, want, "sn {sn}, reliable {reliable}, {ext_qos:?}");
                }
            }
        }
    }

    /// `fragment_count` ceils the body over `mtu - FRAG_HEADER_BUDGET`
    /// (1 header byte + the 10-byte max-VLE SN budget = 11), so the count is
    /// known before the SN block is reserved.
    #[test]
    fn fragment_count_ceils_body_over_chunk_capacity() {
        // mtu 64 -> chunk = 64 - 11 = 53.
        assert_eq!(
            fragment_count(53, 64, false),
            1,
            "one full chunk = one fragment"
        );
        assert_eq!(
            fragment_count(54, 64, false),
            2,
            "one byte over = two fragments"
        );
        assert_eq!(fragment_count(200, 64, false), 4, "ceil(200 / 53) = 4");
    }

    /// A >MTU body fragments into `T_MID_FRAGMENT` frames that each fit the
    /// MTU, carry consecutive SNs from the base, set M (more) on every
    /// fragment but the last and R per the channel, and whose payloads
    /// concatenate back to the original body — verified through the real
    /// `parse_inbound` decode, not a hand-rolled split.
    #[test]
    fn fragment_body_round_trips_through_parse_inbound() {
        let body: Vec<u8> = (0..200u32).map(|i| (i * 7) as u8).collect();
        let mtu = 64usize;
        let base_sn: crate::sn::Sn = 7;

        let frames = fragment_body(
            &body,
            /*reliable=*/ true,
            mtu,
            base_sn,
            crate::sn::mask_from_res(0x02),
            None,
        );
        assert_eq!(frames.len(), fragment_count(body.len(), mtu, false));
        assert!(frames.len() > 1, "200 bytes at mtu 64 must fragment");

        let mut reassembled = Vec::new();
        for (i, frame) in frames.iter().enumerate() {
            assert!(
                frame.len() <= mtu,
                "fragment {i} is {} bytes, exceeds mtu {mtu}",
                frame.len()
            );
            assert_eq!(
                frame[0] & 0x1f,
                wire_const::T_MID_FRAGMENT,
                "fragment {i} header MID must be T_MID_FRAGMENT",
            );
            let InboundFrame::Fragment {
                reliable,
                sn,
                more,
                payload,
                ..
            } = parse_inbound(frame).expect("parse fragment")
            else {
                panic!("frame {i} did not decode as a Fragment");
            };
            assert!(reliable, "R flag must be set on a reliable chain");
            assert_eq!(
                sn,
                crate::sn::to_wire(base_sn) + i as u64,
                "fragment SNs must be consecutive from the base",
            );
            let is_last = i + 1 == frames.len();
            assert_eq!(
                more, !is_last,
                "M (more) is set on every fragment but the last"
            );
            reassembled.extend_from_slice(&payload);
        }
        assert_eq!(
            reassembled, body,
            "fragment payloads must concatenate back to the original body",
        );
    }

    /// R311y206 — the FIRST fragment of a chain carries the `FRAGMENT_FIRST`
    /// marker (header `Z` bit + a `0x02` ext byte after `VLE(sn)`, before the
    /// payload); no subsequent fragment does. zenoh-pico silently drops a
    /// marker-less chain on a protocol-patch >= 1 session (which wz always
    /// advertises), so this is the interop-load-bearing bit the binary-dep
    /// wz->pico e2e (`wz_fragment_tx_to_pico_zsub`) exercises over a real
    /// socket — pinned here on a host lane so a `first`-handling regression
    /// fails WITHOUT the pico CLI. Also asserts the marked first fragment
    /// stays `<= mtu` (the ext rides the VLE-reserve slack).
    #[test]
    fn fragment_body_marks_only_the_first_fragment() {
        let body: Vec<u8> = (0..200u32).map(|i| (i * 7) as u8).collect();
        let mtu = 64usize;
        let base_sn: crate::sn::Sn = 7; // VLE width 1 -> the ext byte lands at wire[2].
        let frames = fragment_body(
            &body,
            true,
            mtu,
            base_sn,
            crate::sn::mask_from_res(0x02),
            None,
        );
        assert!(
            frames.len() >= 2,
            "200B at mtu 64 must be a multi-fragment chain"
        );

        // First fragment: Z bit set + the 0x02 ext byte right after VLE(sn).
        let first = &frames[0];
        assert!(
            first.len() <= mtu,
            "the marked first fragment still fits mtu"
        );
        assert_ne!(
            first[0] & wire_const::FLAG_T_Z,
            0,
            "first fragment header must set Z (ext chain present)"
        );
        assert_eq!(
            first[2],
            super::FRAGMENT_FIRST_EXT_HEADER,
            "first fragment carries the 0x02 FRAGMENT_FIRST ext after VLE(sn)"
        );
        let InboundFrame::Fragment {
            has_ext,
            sn,
            payload,
            ..
        } = parse_inbound(first).expect("parse first fragment")
        else {
            panic!("first frame is not a Fragment");
        };
        assert!(has_ext, "first fragment decodes with the ext chain present");
        assert_eq!(sn, base_sn, "first fragment SN is the base");
        // chunk = mtu - FRAG_HEADER_BUDGET = 64 - 11 = 53; the decoded payload
        // (ext already stripped by parse_inbound) is the leading body chunk.
        assert_eq!(
            &payload[..],
            &body[..53],
            "first fragment payload is the leading chunk, ext stripped"
        );

        // Every subsequent fragment: no Z, no ext.
        for (i, frame) in frames.iter().enumerate().skip(1) {
            assert_eq!(
                frame[0] & wire_const::FLAG_T_Z,
                0,
                "fragment {i} (not first) must NOT set Z"
            );
            let InboundFrame::Fragment { has_ext, .. } =
                parse_inbound(frame).expect("parse fragment")
            else {
                panic!("frame {i} is not a Fragment");
            };
            assert!(!has_ext, "fragment {i} (not first) has no ext chain");
        }
    }

    /// R2238 (open-debt item 580) — the stop fragment is a payload-less
    /// `T_MID_FRAGMENT` carrying `0x3 Drop`, with M still SET, and wz's own
    /// RX projects the marker back out of it.
    ///
    /// The M bit is asserted rather than assumed: it is what makes a
    /// patch-0 peer — one that cannot read the marker at all — treat this as
    /// a continuation of the chain it is already staging instead of as a
    /// clean final fragment it should try to deliver.
    #[test]
    fn fragment_drop_wire_is_a_payloadless_marker_the_rx_reads() {
        let sn = 7u64; // VLE width 1 -> the ext byte lands at wire[2].
        let wire = build_fragment_drop_wire(sn, true, None);

        assert_eq!(
            wire.len(),
            3,
            "header + VLE(sn) + the one-byte 0x3 ext, and nothing else"
        );
        assert_ne!(
            wire[0] & wire_const::FLAG_T_FRAGMENT_R,
            0,
            "a reliable chain's stop fragment keeps R"
        );
        assert_ne!(
            wire[0] & wire_const::FLAG_T_FRAGMENT_M,
            0,
            "M stays SET: the chain did NOT complete"
        );
        assert_ne!(
            wire[0] & wire_const::FLAG_T_Z,
            0,
            "the ext chain is present, so Z is set"
        );
        assert_eq!(
            wire[2],
            super::FRAGMENT_DROP_EXT_HEADER,
            "the 0x3 Drop ext follows VLE(sn), unchained (it is last in id order)"
        );

        let InboundFrame::Fragment {
            sn: got_sn,
            payload,
            markers,
            ..
        } = parse_inbound(&wire).expect("parse the stop fragment")
        else {
            panic!("the stop fragment is not a Fragment");
        };
        assert_eq!(got_sn, sn, "the marker spends the SN it names");
        assert!(payload.is_empty(), "a stop fragment carries no chain bytes");
        assert!(markers.dropped, "RX projects the abandon marker");
        assert!(
            !markers.first,
            "and does NOT read it as a chain start (the ids are 0x3 vs 0x2)"
        );
    }

    /// R2238 — `First` and `Drop` on ONE fragment chain in id-ascending
    /// order, `0x2` carrying the continuation bit and `0x3` not.
    ///
    /// Production never emits this pair (a stop fragment is never a chain
    /// start), and that is exactly why it is worth pinning: zenoh's header
    /// codec writes `ext_first` and `ext_drop` from independent `Option`s
    /// (`zenoh-codec/src/transport/fragment.rs`), so upstream CAN put this
    /// shape on the wire, and a chain walk that assumed `0x2` was always the
    /// tail would stop reading before the `0x3`.
    #[test]
    fn fragment_markers_chain_in_id_order_when_both_ride_one_fragment() {
        let sn = 7u64;
        let wire = build_fragment_wire(sn, &[], true, true, true, true, None);

        assert_eq!(
            wire[2],
            super::FRAGMENT_FIRST_EXT_HEADER | wire_const::FLAG_T_Z,
            "0x2 First comes first and CHAINS to the 0x3 that follows"
        );
        assert_eq!(
            wire[3],
            super::FRAGMENT_DROP_EXT_HEADER,
            "0x3 Drop is last, so it carries no continuation bit"
        );

        let InboundFrame::Fragment { markers, .. } =
            parse_inbound(&wire).expect("parse the two-marker fragment")
        else {
            panic!("not a Fragment");
        };
        assert!(
            markers.first && markers.dropped,
            "the walk reaches BOTH entries, not just the first"
        );
    }

    /// R2238 — [`FragmentChain`] is the one producer: collected it is
    /// byte-for-byte [`fragment_body`], and stopped part-way its `next_sn`
    /// names the slot the stop fragment takes — the SN the chain would have
    /// used next, so the conduit's ring stays gapless across an abandon.
    #[test]
    fn fragment_chain_streams_fragment_body_and_names_the_marker_sn() {
        let body: Vec<u8> = (0..200u32).map(|i| (i * 7) as u8).collect();
        let mtu = 64usize;
        let mask = crate::sn::mask_from_res(0x02);
        let base_sn: crate::sn::Sn = 7;

        let whole = fragment_body(&body, true, mtu, base_sn, mask, None);
        let streamed: Vec<Vec<u8>> =
            FragmentChain::new(&body, true, mtu, base_sn, mask, None).collect();
        assert_eq!(
            streamed, whole,
            "the streaming walk and the whole-chain call share one wire SSOT"
        );
        assert!(whole.len() >= 3, "200B at mtu 64 is a multi-fragment chain");

        // Stop after TWO fragments: the marker's SN is the third fragment's.
        let mut chain = FragmentChain::new(&body, true, mtu, base_sn, mask, None);
        assert_eq!(
            chain.remaining_fragments(),
            whole.len(),
            "an unwalked chain still owes every fragment"
        );
        let _ = chain.next().expect("first fragment");
        let _ = chain.next().expect("second fragment");
        assert_eq!(
            chain.next_sn(),
            crate::sn::increment(mask, crate::sn::increment(mask, base_sn)),
            "next_sn is base + 2 after two emitted fragments"
        );
        assert_eq!(
            chain.remaining_fragments(),
            whole.len() - 2,
            "and the chain owes exactly the unwalked tail"
        );

        // Walked to the end, the SN has still advanced past the LAST
        // fragment — the value the next message on this conduit takes.
        let mut all = FragmentChain::new(&body, true, mtu, base_sn, mask, None);
        let n = all.by_ref().count();
        assert_eq!(n, whole.len());
        assert_eq!(all.remaining_fragments(), 0, "a finished chain owes none");
        let mut expect = base_sn;
        for _ in 0..n {
            expect = crate::sn::increment(mask, expect);
        }
        assert_eq!(
            all.next_sn(),
            expect,
            "the SN advances past every emitted fragment, the last included"
        );
    }

    /// R311kb — a chain whose reserved block crosses the ring seam walks
    /// `mask -> 0` (zenoh-pico `_z_sn_increment` parity); the prior
    /// unmasked `wrapping_add(1)` emitted `mask + 1` there, which the
    /// peer's ring-consecutive gate rejects. A raw (un-masked) reserved
    /// base projects onto the ring too.
    #[test]
    fn fragment_body_sn_walk_wraps_at_ring_seam() {
        use super::super::sn;
        let mask = sn::mask_from_res(0x00); // 7-bit ring, seam at 127
        let body = alloc::vec![0x5Au8; 200]; // 4 fragments at mtu 64
                                             // Raw counter base one whole ring above 126: projects to 126.
        let frames = fragment_body(&body, true, 64, 126 + (mask + 1), mask, None);
        assert_eq!(frames.len(), 4);
        let sns: Vec<u64> = frames
            .iter()
            .map(|f| {
                let InboundFrame::Fragment { sn, .. } = parse_inbound(f).expect("parse fragment")
                else {
                    panic!("not a Fragment");
                };
                sn
            })
            .collect();
        assert_eq!(
            sns,
            alloc::vec![126, 127, 0, 1],
            "the SN walk must wrap mask -> 0 on the ring"
        );
    }

    /// A best-effort chain clears the R bit on every fragment.
    #[test]
    fn fragment_body_best_effort_clears_r_flag() {
        let body = alloc::vec![0xABu8; 120];
        let frames = fragment_body(
            &body,
            /*reliable=*/ false,
            64,
            0,
            crate::sn::mask_from_res(0x02),
            None,
        );
        assert!(frames.len() > 1, "120 bytes at mtu 64 must fragment");
        for frame in &frames {
            assert_eq!(
                frame[0] & wire_const::FLAG_T_FRAGMENT_R,
                0,
                "best-effort fragment must clear the R bit",
            );
        }
    }

    /// R311ko — a frame that fits the budget passes through untouched and
    /// mints nothing beyond the frame SN the caller already drew.
    #[test]
    fn multicast_frame_passes_through_when_it_fits() {
        use crate::qos::Priority;
        let mut tx_sn = crate::sn::MulticastTxConduits::new(crate::sn::mask_from_res(0x02));
        let sn = tx_sn.mint(Priority::DEFAULT, true);
        let mut frame = Vec::new();
        crate::tx_buf::over_vec(&mut frame, |buf| {
            super::begin_frame(buf, crate::sn::to_wire(sn), super::frame_flags(true), None)
        })
        .expect("a Vec grows, so its sink is infallible");
        frame.extend_from_slice(&[0xCD; 16]);
        let after_mint = tx_sn.clone();
        // DEFAULT / non-qos re-frame: ext_qos = None, byte-identical to pre-qos.
        let out =
            super::multicast_frame_or_fragments(frame.clone(), sn, true, 64, &mut tx_sn, None);
        assert_eq!(out, alloc::vec![frame], "a fitting frame passes through");
        assert_eq!(tx_sn, after_mint, "no follow-on mint for a fitting frame");
    }

    /// R311ko — an oversize frame re-frames as a fragment chain whose
    /// first SN IS the frame's already-minted SN (zenoh-pico
    /// `_z_transport_tx_send_fragment` passes the frame `sn` through as
    /// `first_sn`), whose payloads concatenate back to the frame's
    /// network-message body (sliced past the 2-byte-VLE SN prefix), and
    /// whose follow-on mints advance the channel to one past the chain.
    #[test]
    fn multicast_oversize_chains_from_the_minted_frame_sn() {
        use crate::qos::Priority;
        let mtu = 64usize;
        let mut tx_sn = crate::sn::MulticastTxConduits::new(crate::sn::mask_from_res(0x02));
        tx_sn.default_conduit_mut().next_reliable = 200; // 2-byte VLE: pins the body-offset slice
        let sn = tx_sn.mint(Priority::DEFAULT, true);
        let body: Vec<u8> = (0..200u32).map(|i| (i * 3) as u8).collect();
        let mut frame = Vec::new();
        crate::tx_buf::over_vec(&mut frame, |buf| {
            super::begin_frame(buf, crate::sn::to_wire(sn), super::frame_flags(true), None)
        })
        .expect("a Vec grows, so its sink is infallible");
        frame.extend_from_slice(&body);

        let mask = tx_sn.mask();
        let frames = super::multicast_frame_or_fragments(frame, sn, true, mtu, &mut tx_sn, None);
        assert_eq!(frames.len(), fragment_count(body.len(), mtu, false));
        assert!(frames.len() > 1, "200 bytes at mtu 64 must fragment");
        assert_eq!(
            tx_sn.advertise_default().next_reliable,
            (sn + frames.len() as crate::sn::Sn) & mask,
            "the chain consumes count SNs total (frame mint + count-1 follow-ons)",
        );
        assert_eq!(
            tx_sn.advertise_default().next_best_effort,
            0,
            "a reliable chain leaves the other channel untouched",
        );

        let mut reassembled = Vec::new();
        let mut expect_sn = sn;
        for (i, frag) in frames.iter().enumerate() {
            assert!(frag.len() <= mtu, "fragment {i} exceeds mtu");
            let InboundFrame::Fragment {
                reliable,
                sn: frag_sn,
                more,
                payload,
                ..
            } = parse_inbound(frag).expect("parse fragment")
            else {
                panic!("frame {i} did not decode as a Fragment");
            };
            assert!(reliable, "R flag rides the channel");
            assert_eq!(frag_sn, expect_sn, "fragment {i} SN must walk the ring");
            assert_eq!(more, i + 1 < frames.len(), "M on every fragment but last");
            reassembled.extend_from_slice(&payload);
            expect_sn = crate::sn::increment(mask, expect_sn);
        }
        assert_eq!(reassembled, body, "payloads concatenate back to the body");
    }
}

// R311y215 — the ext_qos wire round-trip: the priority a QoS Frame/Fragment
// encodes is exactly the one `parse_inbound` recovers, and a DEFAULT frame is
// byte-identical to the pre-QoS wire. `transport-qos` pulls `codec-frame`, so
// `parse_inbound` (the real decoder) is in scope.
#[cfg(all(test, feature = "transport-qos"))]
mod qos_wire_tests {
    use super::*;
    use crate::inbound::{parse_inbound, InboundFrame};
    use crate::qos::Priority;
    // `write_bytes` is the sink trait's: only the fragmentation tests below write through it.
    #[cfg(feature = "transport-fragmentation")]
    use sce_forge_runtime::codec::SceSink;

    /// R311y227 — an oversize QoS MULTICAST frame re-frames as a fragment chain
    /// that carries the `ext_qos` on EVERY fragment AND mints its follow-on SNs on
    /// the frame's PRIORITY conduit (not DEFAULT) — the oversize *prioritized*
    /// multicast Push the R311y227 review flagged as untested at the multicast
    /// layer (it was covered only transitively via the unicast `fragment_body`).
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn multicast_qos_oversize_chains_carry_ext_qos_on_the_priority_conduit() {
        use crate::sn::{mask_from_res, MulticastTxConduits};
        let mtu = 64usize;
        let mut tx = MulticastTxConduits::new(mask_from_res(0x02));
        // Mint the head on the RealTime reliable conduit (SN 0).
        let sn = tx.mint(Priority::RealTime, true);
        let body: Vec<u8> = (0..200u32).map(|i| (i * 3) as u8).collect();
        let mut frame = Vec::new();
        crate::tx_buf::over_vec(&mut frame, |buf| {
            super::begin_frame(
                buf,
                crate::sn::to_wire(sn),
                super::frame_flags(true),
                Some(Priority::RealTime),
            )
        })
        .expect("a Vec grows, so its sink is infallible");
        frame.extend_from_slice(&body);
        let mask = tx.mask();
        let frames = super::multicast_frame_or_fragments(
            frame,
            sn,
            true,
            mtu,
            &mut tx,
            Some(Priority::RealTime),
        );
        assert!(frames.len() > 1, "200 bytes at mtu 64 must fragment");
        // Follow-on SNs minted on the RealTime conduit; DEFAULT conduit untouched.
        assert_eq!(
            tx.advertise_per_priority()[Priority::RealTime as usize].next_reliable,
            (sn + frames.len() as crate::sn::Sn) & mask,
            "the chain's follow-on mints ride the RealTime conduit"
        );
        assert_eq!(
            tx.advertise_default().next_reliable,
            0,
            "the DEFAULT conduit is untouched by a RealTime fragment chain"
        );
        // Every fragment decodes with the RealTime band (ext re-emitted per chunk).
        let mut reassembled = Vec::new();
        for frag in &frames {
            assert!(frag.len() <= mtu, "fragment fits mtu");
            let InboundFrame::Fragment {
                priority, payload, ..
            } = parse_inbound(frag).expect("fragment decodes")
            else {
                panic!("expected a Fragment");
            };
            assert_eq!(
                priority,
                Priority::RealTime,
                "each fragment carries the ext_qos band"
            );
            reassembled.extend_from_slice(&payload);
        }
        assert_eq!(
            reassembled, body,
            "the qos fragment payloads concatenate back to the body"
        );
    }

    /// A non-DEFAULT priority Frame sets the Z flag and carries a z64 ext_qos
    /// (`[0x31][VLE(priority)]`) after `VLE(sn)`; `parse_inbound` recovers the
    /// priority, reliability, sn, and has_ext. Empty payload keeps the assertion
    /// on the ext bytes.
    #[test]
    fn frame_ext_qos_round_trips_priority() {
        let wire =
            encode_frame_envelope(7, frame_flags(true), 0, Some(Priority::RealTime), |_sink| {
                Ok(())
            })
            .expect("an empty body is framed");
        assert_ne!(
            wire[0] & wire_const::FLAG_T_Z,
            0,
            "a QoS Frame sets the ext-chain Z flag"
        );
        assert_eq!(wire[1], 0x07, "VLE(sn=7) is one byte");
        assert_eq!(wire[2], 0x31, "ext_qos header = id0x1 | M | ENC_Z64");
        assert_eq!(
            wire[3],
            Priority::RealTime.wire_byte(),
            "z64 body = VLE(priority)"
        );
        let InboundFrame::Frame {
            priority,
            reliable,
            sn,
            has_ext,
            ..
        } = parse_inbound(&wire).expect("parse QoS Frame")
        else {
            panic!("not a Frame");
        };
        assert_eq!(priority, Priority::RealTime, "priority round-trips");
        assert!(reliable);
        assert_eq!(sn, 7);
        assert!(has_ext);
    }

    /// A body that refuses its message is framed into nothing: the envelope answers the body's
    /// own refusal, though the vector it writes into refuses no write.
    #[test]
    fn a_body_that_refuses_its_message_frames_nothing() {
        let framed = encode_frame_envelope(7, frame_flags(true), 0, None, |_sink| {
            Err(CodecError::LengthOutOfRange)
        });
        assert_eq!(framed, Err(CodecError::LengthOutOfRange));
    }

    /// A DEFAULT-priority frame (`ext_qos = None`) is byte-identical to the
    /// pre-QoS wire — no Z flag, no ext bytes — and decodes back to DEFAULT.
    #[test]
    fn default_priority_frame_is_byte_identical_and_decodes_default() {
        let wire = encode_frame_envelope(7, frame_flags(true), 0, None, |_sink| Ok(()))
            .expect("an empty body is framed");
        assert_eq!(
            wire,
            alloc::vec![wire_const::FLAG_T_FRAME_R | wire_const::T_MID_FRAME, 0x07],
            "DEFAULT frame = [R|FRAME][VLE(sn)] with NO ext (pre-QoS wire)"
        );
        let InboundFrame::Frame {
            priority, has_ext, ..
        } = parse_inbound(&wire).expect("parse DEFAULT Frame")
        else {
            panic!("not a Frame");
        };
        assert_eq!(priority, Priority::DEFAULT);
        assert!(!has_ext, "no ext chain on a DEFAULT frame");
    }

    /// R311y215 (SN-safety F3) — a QoS fragment chain carries the ext_qos on
    /// EVERY fragment: `parse_inbound` recovers the SAME priority off each one
    /// (frag 0 chains it ahead of the FRAGMENT_FIRST marker), every fragment
    /// still fits the MTU, and the decoded payloads concatenate back to the
    /// original body. Gated on `transport-fragmentation` (the `fragment_body`
    /// gate) — it implies `reassembly` (the `InboundFrame::Fragment` gate).
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn fragment_qos_chain_carries_priority_on_every_fragment() {
        let body: Vec<u8> = (0..200u32).map(|i| (i * 7) as u8).collect();
        let mtu = 64usize;
        let frames = fragment_body(
            &body,
            /*reliable=*/ true,
            mtu,
            /*base_sn=*/ 7,
            crate::sn::mask_from_res(0x02),
            Some(Priority::InteractiveHigh),
        );
        assert!(frames.len() > 1, "200B at mtu 64 must fragment");
        let mut reassembled = Vec::new();
        for (i, frame) in frames.iter().enumerate() {
            assert!(
                frame.len() <= mtu,
                "QoS fragment {i} still fits the mtu (ext_qos rides the budget)"
            );
            let InboundFrame::Fragment {
                priority,
                has_ext,
                more,
                sn,
                reliable,
                payload,
                ..
            } = parse_inbound(frame).expect("parse QoS fragment")
            else {
                panic!("frame {i} is not a Fragment");
            };
            assert_eq!(
                priority,
                Priority::InteractiveHigh,
                "every fragment carries the chain priority (F3)"
            );
            assert!(has_ext, "every QoS fragment has an ext chain");
            assert!(reliable, "R rides every fragment");
            assert_eq!(sn, 7 + i as u64, "SNs consecutive from the base");
            assert_eq!(
                more,
                i + 1 < frames.len(),
                "M on every fragment but the last"
            );
            reassembled.extend_from_slice(&payload);
        }
        assert_eq!(
            reassembled, body,
            "QoS fragment payloads (both exts stripped by the decoder) reassemble to the body"
        );
    }

    /// ARCHITECTURE section 9.1 -- a chain whose fragments are ENCODED straight
    /// into fixed buffers (the body encoder run once per fragment through its
    /// window) is the heap chain byte for byte, with and without `ext_qos`, at
    /// every body length across several chunks, and the stop fragment is the
    /// heap stop fragment. The encoder writes the body as several writes of
    /// different sizes, so a window boundary falls inside a write, on a write's
    /// edge and between writes.
    #[cfg(all(feature = "transport-fragmentation", feature = "transport-tx-lend"))]
    #[test]
    fn an_encoded_chain_written_into_fixed_buffers_is_the_heap_chain() {
        use crate::tx_buf::SliceTxBuf;
        let mtu = 40usize;
        let mask = crate::sn::mask_from_res(0x02);
        for ext_qos in [None, Some(Priority::InteractiveHigh)] {
            for len in 1..=150usize {
                let body: Vec<u8> = (0..len).map(|i| (i * 13 + 5) as u8).collect();
                // Writes of 1, 2, 3, ... bytes until the body is spent.
                let encode = |sink: &mut TxSink<'_>| {
                    let (mut at, mut step) = (0usize, 1usize);
                    while at < body.len() {
                        let end = core::cmp::min(at + step, body.len());
                        sink.write_bytes(&body[at..end])?;
                        at = end;
                        step += 1;
                    }
                    Ok(())
                };
                let encode: &BodyEncoder<'_> = &encode;
                assert_eq!(crate::tx_buf::try_encoded_len(encode), Ok(len));
                let heap: Vec<Vec<u8>> =
                    FragmentChain::new(&body, true, mtu, 9, mask, ext_qos).collect();
                let mut plan = FragmentPlan::new(len, mtu, 9, mask, ext_qos);
                let mut lent = Vec::new();
                while let Some(span) = plan.next_span() {
                    let mut storage = [0u8; 64];
                    let mut slot = SliceTxBuf::new(&mut storage);
                    write_fragment(
                        &mut crate::tx_buf::EncodeBuf::from(&mut slot),
                        &span,
                        FragmentBody::Encoded(encode),
                        true,
                        ext_qos,
                    )
                    .expect("a fragment fits its slot");
                    assert!(slot.len() <= span.wire_bound(), "the bound holds");
                    lent.push(slot.as_slice().to_vec());
                }
                assert_eq!(lent, heap, "body of {len} bytes, ext_qos {ext_qos:?}");
                let mut storage = [0u8; 64];
                let mut slot = SliceTxBuf::new(&mut storage);
                write_fragment(
                    &mut crate::tx_buf::EncodeBuf::from(&mut slot),
                    &FragmentSpan::stop(3),
                    FragmentBody::Encoded(encode),
                    true,
                    ext_qos,
                )
                .expect("the stop fragment fits");
                assert_eq!(
                    slot.as_slice(),
                    build_fragment_drop_wire(3, true, ext_qos).as_slice()
                );
            }
        }
    }

    /// An encoder that writes its body a byte at a time is cut by the window as one that writes
    /// it in runs: every byte inside a fragment's range reaches its slot and none outside it.
    #[cfg(all(feature = "transport-fragmentation", feature = "transport-tx-lend"))]
    #[test]
    fn an_encoded_chain_written_a_byte_at_a_time_is_the_heap_chain() {
        use crate::tx_buf::SliceTxBuf;
        let mtu = 40usize;
        let mask = crate::sn::mask_from_res(0x02);
        for len in 1..=120usize {
            let body: Vec<u8> = (0..len).map(|i| (i * 7 + 3) as u8).collect();
            let encode = |sink: &mut TxSink<'_>| {
                for byte in &body {
                    sink.write_u8(*byte)?;
                }
                Ok(())
            };
            let encode: &BodyEncoder<'_> = &encode;
            assert_eq!(crate::tx_buf::try_encoded_len(encode), Ok(len));
            let heap: Vec<Vec<u8>> = FragmentChain::new(&body, true, mtu, 9, mask, None).collect();
            let mut plan = FragmentPlan::new(len, mtu, 9, mask, None);
            let mut lent = Vec::new();
            while let Some(span) = plan.next_span() {
                let mut storage = [0u8; 64];
                let mut slot = SliceTxBuf::new(&mut storage);
                write_fragment(
                    &mut crate::tx_buf::EncodeBuf::from(&mut slot),
                    &span,
                    FragmentBody::Encoded(encode),
                    true,
                    None,
                )
                .expect("a fragment fits its slot");
                lent.push(slot.as_slice().to_vec());
            }
            assert_eq!(lent, heap, "body of {len} bytes");
        }
    }

    /// A fragment whose slot is one byte short is refused, not truncated: the
    /// caller gives the slot back and writes the fragment on the heap.
    #[cfg(all(feature = "transport-fragmentation", feature = "transport-tx-lend"))]
    #[test]
    fn an_encoded_fragment_one_byte_past_its_slot_is_refused() {
        use crate::tx_buf::SliceTxBuf;
        let body = [0xA5u8; 100];
        let encode = |sink: &mut TxSink<'_>| sink.write_bytes(&body);
        let encode: &BodyEncoder<'_> = &encode;
        let mut plan = FragmentPlan::new(body.len(), 40, 0, crate::sn::mask_from_res(0x02), None);
        let span = plan.next_span().expect("a first fragment");
        let want = FragmentChain::new(&body, true, 40, 0, crate::sn::mask_from_res(0x02), None)
            .next()
            .expect("a first fragment");
        let mut exact = alloc::vec![0u8; want.len()];
        let mut slot = SliceTxBuf::new(&mut exact);
        write_fragment(
            &mut crate::tx_buf::EncodeBuf::from(&mut slot),
            &span,
            FragmentBody::Encoded(encode),
            true,
            None,
        )
        .expect("a slot of exactly the fragment's length takes it");
        assert_eq!(slot.as_slice(), want.as_slice());
        let mut short = alloc::vec![0u8; want.len() - 1];
        let mut slot = SliceTxBuf::new(&mut short);
        assert_eq!(
            write_fragment(
                &mut crate::tx_buf::EncodeBuf::from(&mut slot),
                &span,
                FragmentBody::Encoded(encode),
                true,
                None,
            ),
            Err(CodecError::BufferOverflow)
        );
    }

    /// A plan told the message's length by its first fragment's write cuts the chain the plan of
    /// the known length cuts, for the message in either form, with and without `ext_qos`, at
    /// every length past one chunk: the write answers the whole message whatever it keeps. A
    /// message of one chunk or less is no chain, and its first fragment, which says more follow,
    /// is refused. Turned red by a measured first span cut otherwise than one chunk with more to
    /// follow, by `write_fragment` answering the bytes it kept rather than the message's length,
    /// by a fragment saying more follow written over a message that ends inside it, or by a first
    /// span that counts the fragments after it otherwise than the plan cuts them.
    #[cfg(all(feature = "transport-fragmentation", feature = "transport-tx-lend"))]
    #[test]
    fn a_plan_measured_by_its_first_fragment_is_the_plan_of_the_known_length() {
        use crate::tx_buf::SliceTxBuf;
        let mtu = 40usize;
        let mask = crate::sn::mask_from_res(0x02);
        for ext_qos in [None, Some(Priority::InteractiveHigh)] {
            for len in 1..=150usize {
                let body: Vec<u8> = (0..len).map(|i| (i * 11 + 1) as u8).collect();
                let encode = |sink: &mut TxSink<'_>| sink.write_bytes(&body);
                let encode: &BodyEncoder<'_> = &encode;
                for form in [FragmentBody::Bytes(&body), FragmentBody::Encoded(encode)] {
                    let mut known = FragmentPlan::new(len, mtu, 9, mask, ext_qos);
                    let mut measured = FragmentPlan::measured_by_first(mtu, 9, mask, ext_qos);
                    let first = measured.next_span().expect("a measured plan opens a span");
                    let known_first = known.next_span().expect("a known plan opens a span");
                    let mut storage = [0u8; 64];
                    let mut slot = SliceTxBuf::new(&mut storage);
                    let written = write_fragment(
                        &mut crate::tx_buf::EncodeBuf::from(&mut slot),
                        &first,
                        form,
                        true,
                        ext_qos,
                    );
                    if !known_first.more {
                        assert_eq!(
                            written,
                            Err(CodecError::BufferOverflow),
                            "a message of {len} bytes fits one chunk"
                        );
                        continue;
                    }
                    assert_eq!(written, Ok(len), "the write answers the whole message");
                    assert_eq!(first, known_first, "the first span of {len} bytes");
                    assert!(measured.awaits_measure(), "unmeasured past its first span");
                    assert!(
                        !known.awaits_measure(),
                        "a plan of a known length waits on none"
                    );
                    measured.measure(len);
                    assert!(!measured.awaits_measure(), "measured once told the length");
                    let rest: Vec<FragmentSpan> =
                        core::iter::from_fn(|| measured.next_span()).collect();
                    let want: Vec<FragmentSpan> =
                        core::iter::from_fn(|| known.next_span()).collect();
                    assert_eq!(rest, want, "the spans past the first of {len} bytes");
                    assert_eq!(
                        first.fragments_after(len),
                        want.len(),
                        "the fragments the first counts after it for {len} bytes"
                    );
                }
            }
        }
    }

    /// R311y215 regression (3-agent review finding) — re-fragmenting an OVERSIZE
    /// QoS Frame must strip the FRAME's own ext_qos from the body before
    /// fragmenting: each fragment re-frames its OWN ext_qos, so the reassembled
    /// payloads are the NetworkMessage batch ALONE, not `[0x31][priority] +
    /// batch`. Exercises the `frame_wire_body(Some(priority)) -> fragment_body`
    /// path the immediate / batch oversize emit takes
    /// (a send place's chain). Before the fix the frame's
    /// 2 stale ext bytes prepended to the reassembled batch and broke the peer's
    /// `parse_frame_payload` (`0x31 & 0x1F` is not a valid network MID).
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn oversize_qos_frame_refragment_strips_frame_ext_qos() {
        let batch: Vec<u8> = (0..200u32).map(|i| (i * 3 + 1) as u8).collect();
        let sn = 7u64;
        let priority = Priority::DataHigh;
        // Encode the WHOLE QoS Frame exactly as dispatch does:
        // [hdr|Z][VLE(sn)][ext_qos][batch].
        let mut frame = Vec::new();
        crate::tx_buf::over_vec(&mut frame, |buf| {
            begin_frame(buf, sn, frame_flags(true), Some(priority))
        })
        .expect("a Vec grows, so its sink is infallible");
        frame.extend_from_slice(&batch);
        assert_ne!(frame[0] & wire_const::FLAG_T_Z, 0, "the QoS Frame sets Z");
        assert_eq!(frame[2], 0x31, "ext_qos header rides the frame");
        // The re-frame body must be the BATCH alone — header + VLE(sn) + the
        // frame's ext_qos all stripped.
        let body = frame_wire_body(&frame, sn, Some(priority));
        assert_eq!(
            body,
            &batch[..],
            "frame_wire_body must strip the frame ext_qos, not just header+sn"
        );
        // Re-fragment at a small MTU and reassemble: payloads == batch, with NO
        // 0x31 contamination, and each fragment carries the priority.
        let mtu = 64usize;
        let frames = fragment_body(
            body,
            true,
            mtu,
            crate::sn::from_wire(sn),
            crate::sn::mask_from_res(0x02),
            Some(priority),
        );
        assert!(frames.len() > 1, "200B at mtu 64 must fragment");
        let mut reassembled = Vec::new();
        for f in &frames {
            let InboundFrame::Fragment {
                priority: p,
                payload,
                ..
            } = parse_inbound(f).expect("parse fragment")
            else {
                panic!("not a fragment");
            };
            assert_eq!(p, priority, "each fragment carries the priority");
            reassembled.extend_from_slice(&payload);
        }
        assert_eq!(
            reassembled, batch,
            "reassembled payloads are the batch ALONE, not [0x31,priority]+batch"
        );
    }
}

/// The heads written here by hand are the bytes the headers' documents
/// (`sources/codecs/transport_frame_header.scxml`, `transport_fragment_header.scxml`) write for
/// the same fields, across every flag, an SN of each VLE width and every priority or none.
#[cfg(all(test, feature = "alloc", feature = "transport-qos"))]
mod codec_oracle {
    use super::*;
    use sce_forge_runtime::codec::{Bounded, FrameSlice, VecSink};
    use std::vec::Vec;
    use wz_codecs::ext_entry::{ExtEntryParts, ExtEntryPartsBody};

    /// An SN of each width its VLE is written in, from one byte to the widest a wire SN takes.
    const SNS: [u64; 6] = [0, 1, 0x7f, 0x80, 0x0fff_ffff, u64::MAX >> 1];

    /// No QoS, then each of the eight priorities.
    fn priorities() -> impl Iterator<Item = Option<Priority>> {
        core::iter::once(None).chain((0..8u8).map(|b| Some(Priority::from_wire(b))))
    }

    /// The QoS entry as the codec's parts.
    fn qos_part(priority: Priority) -> ExtEntryParts<'static> {
        ExtEntryParts {
            header: QOS_EXT_HEADER,
            body: ExtEntryPartsBody::CodecZenohExtZint(wz_codecs::ext_zint::ExtZintParts {
                value: u64::from(priority.wire_byte()),
            }),
        }
    }

    /// Turned red by a header whose `Z` or `R` differs from the document's, an SN written at
    /// another width, or a QoS entry whose header or value does.
    #[test]
    fn a_frame_head_is_the_codecs_bytes_for_its_fields() {
        let mut compared = 0usize;
        for sn in SNS {
            for flags in [0, wire_const::FLAG_T_FRAME_R] {
                for qos in priorities() {
                    let mut ours = Vec::new();
                    let Ok(()) = write_frame_head(&mut VecSink::new(&mut ours), sn, flags, qos);
                    let chain: Vec<ExtEntryParts<'_>> = qos.into_iter().map(qos_part).collect();
                    let head = wz_codecs::transport_frame_header::TransportFrameHeaderParts {
                        header: flags | wire_const::T_MID_FRAME,
                        sn,
                        extensions: Bounded::new(FrameSlice::new(&chain[..])).into(),
                    };
                    let mut theirs = Vec::new();
                    let Ok(()) =
                        wz_codecs::transport_frame_header::TransportFrameHeaderWire::encode_form(
                            &head,
                            &mut VecSink::new(&mut theirs),
                        );
                    assert_eq!(ours, theirs, "sn {sn}, flags {flags:#x}, qos {qos:?}");
                    compared += 1;
                }
            }
        }
        assert_eq!(compared, 6 * 2 * 9);
    }

    /// Turned red by a header whose `R`, `M` or `Z` differs from the document's, or a chain
    /// whose order, entry headers or `Z` bits do: QoS, First and Drop in each combination.
    #[cfg(all(feature = "codec-fragment", feature = "reassembly"))]
    #[test]
    fn a_fragment_head_is_the_codecs_bytes_for_its_fields() {
        let unit = |header: u8| ExtEntryParts {
            header,
            body: ExtEntryPartsBody::CodecZenohExtUnit(wz_codecs::ext_unit::ExtUnitParts {}),
        };
        let mut compared = 0usize;
        for sn in SNS {
            for reliable in [false, true] {
                for more in [false, true] {
                    for first in [false, true] {
                        for drop_marker in [false, true] {
                            for qos in priorities() {
                                let mut ours = Vec::new();
                                let Ok(()) = write_fragment_head_to(
                                    &mut VecSink::new(&mut ours),
                                    sn,
                                    reliable,
                                    more,
                                    first,
                                    drop_marker,
                                    qos,
                                );
                                let mut chain: Vec<ExtEntryParts<'_>> =
                                    qos.into_iter().map(qos_part).collect();
                                if first {
                                    chain.push(unit(FRAGMENT_FIRST_EXT_HEADER));
                                }
                                if drop_marker {
                                    chain.push(unit(FRAGMENT_DROP_EXT_HEADER));
                                }
                                let mut header = wire_const::T_MID_FRAGMENT;
                                if reliable {
                                    header |= wire_const::FLAG_T_FRAGMENT_R;
                                }
                                if more {
                                    header |= wire_const::FLAG_T_FRAGMENT_M;
                                }
                                let head = wz_codecs::transport_fragment_header::TransportFragmentHeaderParts {
                                    header,
                                    sn,
                                    extensions: Bounded::new(FrameSlice::new(&chain[..])).into(),
                                };
                                let mut theirs = Vec::new();
                                let Ok(()) = wz_codecs::transport_fragment_header::TransportFragmentHeaderWire::encode_form(
                                    &head,
                                    &mut VecSink::new(&mut theirs),
                                );
                                assert_eq!(
                                    ours, theirs,
                                    "sn {sn}, r {reliable}, m {more}, first {first}, drop {drop_marker}, qos {qos:?}"
                                );
                                compared += 1;
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(compared, 6 * 2 * 2 * 2 * 2 * 9);
    }
}
