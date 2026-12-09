// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311nt — transport-agnostic SERIAL-link framing, handshake, and
//! locator logic (the `Z_FEATURE_LINK_SERIAL` upper protocol).
//!
//! This is the link-level layer that sits between the byte-framing
//! codecs ([`wz_codecs::serial_envelope`] / [`wz_codecs::cobs_encode`]
//! / [`wz_codecs::cobs_decode`] / [`wz_codecs::crc32`], landed R311ns)
//! and the byte I/O transport. It mirrors zenoh-pico's
//! `src/link/transport/upper/serial_protocol.c` +
//! `src/protocol/codec/serial.c`, but holds NO I/O — it only transforms
//! bytes, so the SAME logic is reusable by both the AP (tty) and MCU
//! (UART HAL) link drivers. The current form takes `alloc` (owned `Vec`
//! frame buffers + a growable reader accumulator) — the AP staging,
//! matching `transport-fragmentation` / `session-reconnect`. R3239 — the
//! ENCODE side no longer needs it:
//! [`encode_frame_into`] writes a frame
//! into a buffer the caller owns (the codec's `encode` over a slice sink, which
//! this paragraph used to say the codec did not expose; it does), and
//! `encode_frame` is that over a vector. The decode side has the same
//! form: [`decode_frame_in`] destuffs into a buffer the caller keeps, and
//! [`next_frame_in`] reads frames out of an accumulator the caller keeps;
//! [`decode_frame`] and [`SerialFrameReader`] are those over vectors. The host tty backend
//! (`tokio-serial`) and the `LinkDriver` impl that drives this logic are
//! a separate concern (the runtime-tokio side), exactly as `TcpDriver` /
//! `UdpDriver` sit above the stream/datagram codecs.
//!
//! ## On-wire frame
//!
//! `_z_serial_msg_serialize` (vendor/zenoh-pico/src/protocol/codec/serial.c:28-68)
//! lays out the pre-COBS buffer
//!
//! ```text
//! [ header(1) | payload_len(2 LE) | payload(N) | crc32(4 LE) ]
//! ```
//!
//! (= N + 7 bytes; the `crc32` is `_z_crc32` of the payload only),
//! COBS-encodes it, then appends a single `0x00` end-of-packet (EOP)
//! delimiter. [`encode_frame`] reproduces that pipeline; [`decode_frame`]
//! is the inverse (`_z_serial_msg_deserialize`, serial.c:70-118): COBS
//! destuff, split the fields, and reject on a CRC mismatch.
//!
//! ## Header flags
//!
//! The header byte carries the link-handshake control flags
//! (`definitions/serial.h:53-55`); a steady-state data frame uses
//! `0x00` (no flag set) and the receiver ignores the header on the data
//! path (`_z_read_serial` discards it, serial_protocol.c:282-285).
//!
//! ## Handshake
//!
//! Serial has its OWN link-level handshake BEFORE the zenoh transport
//! INIT/OPEN. `_z_connect_serial` (serial_protocol.c:255-280) is the
//! initiator: it emits an INIT frame and waits for INIT|ACK, throttling
//! and retrying on RESET. [`SerialHandshake`] models both that
//! initiator and its responder dual (receive INIT, reply INIT|ACK) so a
//! wz peer can take either role over a point-to-point link.

use alloc::vec::Vec;

use sce_forge_runtime::codec::{Bounded, FrameSlice, SceBytes, SceCursor};
use wz_codecs::cobs_decode::cobs_decode;
use wz_codecs::cobs_encode::cobs_encode;
use wz_codecs::crc32::crc32;
use wz_codecs::serial_envelope::SerialEnvelope;

// ─── size constants (serial_protocol.h:31-34) ───

/// Largest serial payload (zenoh transport message bytes) a single
/// frame carries — `_Z_SERIAL_MTU_SIZE`.
pub const SERIAL_MTU: usize = 1500;
/// Maximum pre-COBS frame size — `_Z_SERIAL_MFS_SIZE`
/// (MTU + 1 header + 2 len + 4 crc32 = 1507). It is the `N` of the
/// destination `wz_codecs::cobs_decode` writes (`&mut SceBytes<1507>`), and
/// [`decode_frame`] names the destination by this constant, so a generated
/// bound that moves stops this crate compiling: a destuffed frame cannot
/// exceed it. The pico header and the R311ns byte-parity tests hold the
/// value itself.
pub const SERIAL_MFS: usize = SERIAL_MTU + 1 + 2 + 4;
/// Maximum on-the-wire (post-COBS, incl. EOP) buffer size —
/// `_Z_SERIAL_MAX_COBS_BUF_SIZE` (1516). Bounds the read accumulator.
/// It is the `N` of the destination `wz_codecs::cobs_encode` writes
/// (`&mut SceBytes<1516>`), named by this constant in `encode_frame`, so a
/// generated bound that moves stops this crate compiling (as [`SERIAL_MFS`]).
pub const SERIAL_MAX_COBS_BUF: usize = 1516;

// ─── header flags (definitions/serial.h:53-55) ───
//
// Link-layer handshake flags, NOT zenoh transport/network wire bytes.
// They live here with the handshake FSM that consumes them, deliberately
// NOT in `wz_codecs::wire_const` (the codec wire-shape SSOT): the
// `serial_envelope` codec treats `header` as an opaque `u8`, and these
// flags belong to the serial link protocol that runs BELOW and BEFORE
// the zenoh transport. Co-locating them with their FSM is the correct
// separation — a future "consolidate to wire_const" pass would be wrong.

/// `_Z_FLAG_SERIAL_INIT` — connection-initiate flag.
pub const SERIAL_FLAG_INIT: u8 = 0x01;
/// `_Z_FLAG_SERIAL_ACK` — handshake-acknowledge flag.
pub const SERIAL_FLAG_ACK: u8 = 0x02;
/// `_Z_FLAG_SERIAL_RESET` — peer-not-ready / back-off flag.
pub const SERIAL_FLAG_RESET: u8 = 0x04;

/// The single `0x00` end-of-packet delimiter appended after the COBS
/// body (serial.c:64). COBS guarantees the stuffed body is `0x00`-free,
/// so this byte is an unambiguous frame boundary.
pub const SERIAL_EOP: u8 = 0x00;

/// The INIT frame of no payload, as [`encode_frame`] writes it: the header, a
/// zero length and the CRC32 of nothing (zero), COBS-stuffed into one block of
/// seven bytes, then the EOP. Fixed bytes, so the handshake has no encode to
/// refuse; a test holds them to the encoder.
const INIT_FRAME: [u8; 9] = [
    0x02,
    SERIAL_FLAG_INIT,
    0x01,
    0x01,
    0x01,
    0x01,
    0x01,
    0x01,
    SERIAL_EOP,
];

/// The INIT|ACK frame of no payload, laid out as [`INIT_FRAME`] is.
const INIT_ACK_FRAME: [u8; 9] = [
    0x02,
    SERIAL_FLAG_INIT | SERIAL_FLAG_ACK,
    0x01,
    0x01,
    0x01,
    0x01,
    0x01,
    0x01,
    SERIAL_EOP,
];

// ─── frame encode / decode ───

/// A decoded serial frame: the control `header` byte and the recovered
/// `payload` (the bytes the peer passed to [`encode_frame`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedFrame {
    pub header: u8,
    pub payload: Vec<u8>,
}

/// Why a serial frame failed to encode or decode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SerialFrameError {
    /// The payload exceeds [`SERIAL_MTU`] (encode) or the destuffed
    /// frame exceeds [`SERIAL_MFS`] (decode).
    TooLarge,
    /// The COBS stuff/destuff step overran its capacity bound.
    Cobs,
    /// The destuffed buffer is too short to hold header + len + crc32,
    /// or the carried length disagrees with the available bytes.
    Malformed,
    /// The carried CRC32 does not match the CRC32 of the payload —
    /// `_z_serial_msg_deserialize` discards such a frame (serial.c:114).
    CrcMismatch,
}

/// Assemble a serial on-wire frame: `[header|len|payload|crc32]` ->
/// COBS-encode -> append `0x00` EOP (mirror of `_z_serial_msg_serialize`,
/// serial.c:28-68). The returned bytes are exactly what the link writes
/// to the wire.
pub fn encode_frame(header: u8, payload: &[u8]) -> Result<Vec<u8>, SerialFrameError> {
    let mut out = alloc::vec![0u8; SERIAL_MAX_COBS_BUF];
    let len = encode_frame_into(header, payload, &mut out)?;
    out.truncate(len);
    Ok(out)
}

/// R3239 — [`encode_frame`] into `out`, a buffer the caller owns, returning
/// how many bytes of it the frame took. The pre-COBS frame is encoded on the
/// stack by the codec's own encoder over a slice sink, and the COBS body is
/// written by the generated stuffer into a [`StuffBuffer`], which this makes
/// for the one frame: on a build without an allocator that is inline and the
/// call allocates nothing, and on one with an allocator the buffer grows as the
/// body is written, so a link that frames many takes
/// [`encode_frame_stuffing`] and keeps one. This is what lets a link write a
/// serial frame straight into a transmit slot.
///
/// A frame is at most [`SERIAL_MAX_COBS_BUF`] bytes; an `out` too short for the
/// one being encoded is refused as [`SerialFrameError::Cobs`] (the stuffed body
/// overran the room it was given) and nothing in `out` is to be read.
pub fn encode_frame_into(
    header: u8,
    payload: &[u8],
    out: &mut [u8],
) -> Result<usize, SerialFrameError> {
    encode_frame_stuffing(header, payload, out, &mut StuffBuffer::new())
}

/// The destination the generated COBS stuffer writes the stuffed body into
/// (`wz_codecs::cobs_encode`, SCE ADR 0082 step 2): the caller holds it, so
/// that is where the body lives. Its bound is [`SERIAL_MAX_COBS_BUF`], and on a
/// build with an allocator it is a list that grows as it is written and keeps
/// what it grew to when it is cleared; one a link keeps for every frame it
/// writes grows once.
pub type StuffBuffer = SceBytes<SERIAL_MAX_COBS_BUF, sce_portable_bytes::Heap>;

/// [`encode_frame_into`] with the stuffer's destination `stuffed` held by the
/// caller. It is emptied first and holds the stuffed body, without the EOP, when
/// this returns `Ok`. A link that writes many frames keeps one and so allocates
/// nothing for a frame after the first on a build with an allocator, where
/// [`encode_frame_into`] makes a destination of its own for each; on a build
/// without one the destination is inline and the two are the same.
pub fn encode_frame_stuffing(
    header: u8,
    payload: &[u8],
    out: &mut [u8],
    stuffed: &mut StuffBuffer,
) -> Result<usize, SerialFrameError> {
    stuff_frame(header, payload, stuffed)?;
    let body = stuffed.as_slice();
    // The stuffed body, then the EOP byte after it: an `out` too short for both is refused.
    let (frame, rest) = out
        .split_at_mut_checked(body.len())
        .ok_or(SerialFrameError::Cobs)?;
    let eop = rest.first_mut().ok_or(SerialFrameError::Cobs)?;
    frame.copy_from_slice(body);
    *eop = SERIAL_EOP;
    Ok(body.len().saturating_add(1))
}

/// The stuffed body of the frame of `payload` behind `header`, without its EOP, written into
/// `stuffed`, which is emptied first: [`encode_frame_stuffing`] before its copy out. A link that
/// writes the frame over the bytes `payload` was read from (its transmit slot) takes this, since
/// the body is out of `payload`'s way once it is in `stuffed`.
pub fn stuff_frame(
    header: u8,
    payload: &[u8],
    stuffed: &mut StuffBuffer,
) -> Result<(), SerialFrameError> {
    use sce_forge_runtime::codec::SliceSink;
    if payload.len() > SERIAL_MTU {
        return Err(SerialFrameError::TooLarge);
    }
    let env = SerialEnvelope {
        header,
        payload_len: payload.len() as u16,
        payload: Bounded::new(FrameSlice::new(payload)).ok_or(SerialFrameError::TooLarge)?,
        crc32: crc32(payload),
    };
    let mut pre_cobs = [0u8; SERIAL_MFS];
    let mut sink = SliceSink::new(&mut pre_cobs);
    env.encode(&mut sink)
        .map_err(|_| SerialFrameError::TooLarge)?;
    cobs_encode(sink.into_written(), stuffed).map_err(|_| SerialFrameError::Cobs)
}

/// Decode one serial on-wire frame (mirror of `_z_serial_msg_deserialize`,
/// serial.c:70-118). `wire` is the COBS body with an optional trailing
/// `0x00` EOP (`cobs_decode` stops on the `0x00` code byte, so the EOP is
/// tolerated). Verifies the carried CRC32 against the payload and rejects
/// on mismatch.
///
/// Total over every byte string. A COBS code byte promises that many bytes
/// follow it, and line noise or a half-written frame can promise more than the
/// frame holds. The generated `cobs_decode` handles that exactly like pico's
/// `_z_cobs_decode` (it bounds every read by the input end, so a truncated
/// group ends decoding with the bytes so far), and the length and CRC checks
/// below then reject the shortened frame the way pico's
/// `_z_serial_msg_deserialize` does -- there is no separate check for it here,
/// so there is one truth about what a damaged frame is. The comparison with
/// the compiled pico codec is `wz_decode_frame_verdict_equals_pico_on_damaged_frames`
/// in `wz-integration-tests`.
pub fn decode_frame(wire: &[u8]) -> Result<DecodedFrame, SerialFrameError> {
    let mut destuffed = DestuffBuffer::new();
    let (header, payload) = decode_frame_in(wire, &mut destuffed)?;
    Ok(DecodedFrame {
        header,
        payload: payload.to_vec(),
    })
}

/// The destination the generated COBS destuffer writes a frame's body into
/// (`wz_codecs::cobs_decode`), held by the caller as [`StuffBuffer`] is for the
/// encoder: a link that reads many frames keeps one, which on a build with an
/// allocator grows to the largest frame once and is reused after that.
pub type DestuffBuffer = SceBytes<SERIAL_MFS, sce_portable_bytes::Heap>;

/// [`decode_frame`] into `destuffed`, a buffer the caller keeps: the frame's
/// header and its payload, borrowed from `destuffed`. The verdict on every byte
/// string is [`decode_frame`]'s, which is this over a buffer of its own.
pub fn decode_frame_in<'d>(
    wire: &[u8],
    destuffed: &'d mut DestuffBuffer,
) -> Result<(u8, &'d [u8]), SerialFrameError> {
    cobs_decode(wire, &mut *destuffed).map_err(|_| SerialFrameError::Cobs)?;
    let destuffed: &'d DestuffBuffer = destuffed;
    let frame = destuffed.as_slice();
    if frame.len() > SERIAL_MFS {
        return Err(SerialFrameError::TooLarge);
    }
    let mut cursor = SceCursor::new(frame);
    let env = SerialEnvelope::decode(&mut cursor).map_err(|_| SerialFrameError::Malformed)?;
    // pico rejects a frame whose destuffed length disagrees with the
    // declared field sizes (`expected_size != decoded_size`, serial.c:92).
    // The codec consumes exactly [header|len|payload(len)|crc32]; any
    // leftover bytes after that are trailing garbage -> malformed. (The
    // codec already guarantees `payload.len() == payload_len`, so the
    // only residual divergence from pico's check is surplus bytes.)
    if cursor.remaining() != 0 {
        return Err(SerialFrameError::Malformed);
    }
    let payload = env.payload.into_inner().as_slice();
    if env.crc32 != crc32(payload) {
        return Err(SerialFrameError::CrcMismatch);
    }
    Ok((env.header, payload))
}

/// A frame read as its bytes arrive, by a link whose buffer is shorter than the frame: each byte
/// destuffed as it is read (as `cobs_decode` destuffs, the zero a block's stuffing took out
/// written once another block follows), the payload's bytes written where the caller reads them,
/// and the CRC32 counted over them as they pass, so the frame is checked as [`decode_frame_in`]
/// checks it with no buffer that holds it whole. A few numbers, kept by the link between its
/// reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameThrough {
    /// The bytes of the COBS block being read still to come; none at a code byte.
    block: u8,
    /// Whether the block read last ends with a zero its stuffing took out.
    zero: bool,
    /// The end marker was read and the frame checked whole.
    ended: bool,
    /// How many bytes of the destuffed frame were read: its header, length, payload and CRC.
    at: u16,
    /// The payload's length, once read.
    len: u16,
    /// The CRC32 of the payload read so far, then, once the payload is read, its value, which
    /// the CRC the frame carries must equal.
    crc: u32,
}

/// The bytes of the destuffed frame in front of its payload: the header and the length.
const FRAME_HEAD_BYTES: u16 = 3;

/// The bytes of the CRC32 behind a frame's payload.
const FRAME_CRC_BYTES: u16 = 4;

/// The bytes of the destuffed frame besides its payload.
const FRAME_FIELD_BYTES: u16 = FRAME_HEAD_BYTES + FRAME_CRC_BYTES;

impl Default for FrameThrough {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameThrough {
    /// A frame of which nothing is read yet.
    pub const fn new() -> Self {
        Self {
            block: 0,
            zero: false,
            ended: false,
            at: 0,
            len: 0,
            crc: CRC32_START,
        }
    }

    /// Whether the frame was read to its end marker and checked whole.
    pub const fn ended(&self) -> bool {
        self.ended
    }

    /// The fewest bytes of the frame still to come: the rest of the COBS block being read and the
    /// byte behind it, the next code byte or the end marker; none once the frame ended. A read
    /// of these never passes the frame's end.
    pub const fn rest(&self) -> usize {
        if self.ended {
            0
        } else {
            (self.block as usize).saturating_add(1)
        }
    }

    /// Read the frame's bytes from `region[*raw]` on, the payload's written from `region[*out]` on,
    /// which lies before `*raw`: a frame's destuffed bytes are never more than its stuffed ones,
    /// so the payload is written over bytes already read. Both places move on as the bytes are
    /// read and written. The read stops behind the payload's length, which it tells, for the
    /// caller to count before it reads on; at the frame's end marker; and at the end of
    /// `region`. A frame that destuffs to more than its fields, whose payload is past
    /// [`SERIAL_MTU`], that ends before its fields, or whose CRC is not its payload's, is refused
    /// as [`decode_frame_in`] refuses it, `*raw` behind the byte that refused it.
    pub fn read(
        &mut self,
        region: &mut [u8],
        out: &mut usize,
        raw: &mut usize,
    ) -> Result<Option<usize>, SerialFrameError> {
        while !self.ended {
            let Some(&byte) = region.get(*raw) else {
                break;
            };
            *raw = raw.saturating_add(1);
            if byte == SERIAL_EOP {
                // The end marker, at a code byte or inside a block cut short as `cobs_decode`
                // ends one: the frame holds its fields and no more.
                let whole = self
                    .len
                    .checked_add(FRAME_FIELD_BYTES)
                    .is_some_and(|whole| whole == self.at);
                if !whole {
                    return Err(SerialFrameError::Malformed);
                }
                self.ended = true;
                break;
            }
            let destuffed = if self.block == 0 {
                self.block = byte.saturating_sub(1);
                core::mem::replace(&mut self.zero, byte != 0xFF).then_some(0)
            } else {
                self.block = self.block.saturating_sub(1);
                Some(byte)
            };
            if let Some(byte) = destuffed {
                if let Some(len) = self.destuffed(byte, region, out)? {
                    return Ok(Some(len));
                }
            }
        }
        Ok(None)
    }

    /// Take the frame's next destuffed `byte`: the payload's length once its two bytes are in,
    /// which the read tells.
    fn destuffed(
        &mut self,
        byte: u8,
        region: &mut [u8],
        out: &mut usize,
    ) -> Result<Option<usize>, SerialFrameError> {
        let at = self.at;
        self.at = at.saturating_add(1);
        let payload_end = self.len.saturating_add(FRAME_HEAD_BYTES);
        match at {
            // The header: the receiver reads none on the data path.
            0 => {}
            1 => self.len = u16::from(byte),
            2 => {
                let [low, _] = self.len.to_le_bytes();
                self.len = u16::from_le_bytes([low, byte]);
                let len = usize::from(self.len);
                if len > SERIAL_MTU {
                    return Err(SerialFrameError::TooLarge);
                }
                return Ok(Some(len));
            }
            _ if at < payload_end => {
                self.crc = crc32_step(self.crc, byte);
                *region.get_mut(*out).ok_or(SerialFrameError::Cobs)? = byte;
                *out = out.saturating_add(1);
            }
            _ if at < payload_end.saturating_add(FRAME_CRC_BYTES) => {
                if at == payload_end {
                    self.crc ^= CRC32_START;
                }
                let carried = usize::from(at.saturating_sub(payload_end));
                if self.crc.to_le_bytes().get(carried) != Some(&byte) {
                    return Err(SerialFrameError::CrcMismatch);
                }
            }
            _ => return Err(SerialFrameError::Malformed),
        }
        Ok(None)
    }
}

/// The register [`crc32`] starts from and is turned by at its end.
const CRC32_START: u32 = 0xFFFF_FFFF;

/// One byte of [`crc32`]: its register `crc` turned by `byte`, as zenoh-pico's turns it
/// (`vendor/zenoh-pico/src/utils/checksum.c` @
/// `uint32_t _z_crc32(const uint8_t *message, size_t len) {`).
fn crc32_step(crc: u32, byte: u8) -> u32 {
    let mut crc = crc ^ u32::from(byte);
    for _ in 0..8 {
        crc = if crc & 1 != 0 {
            (crc >> 1) ^ 0x04C1_1DB7
        } else {
            crc >> 1
        };
    }
    crc
}

/// The next frame of the bytes a link has read, `acc[..*filled]`, decoded into
/// `destuffed`: the first span an EOP closes is read as [`decode_frame_in`] reads
/// it and taken out of the accumulator with its EOP, what follows it moved to the
/// front, so the link reads on into `acc[*filled..]`. `None` while no EOP is held.
///
/// A span that fails to decode is taken out too and answered with its error; the
/// frames after it are read by the next call. An accumulator full with no EOP in
/// it holds no frame (one of [`SERIAL_MAX_COBS_BUF`] bytes holds every frame and
/// its EOP): it is emptied and answered as [`SerialFrameError::TooLarge`], and
/// the reader resynchronises on the next EOP, as [`SerialFrameReader`] does. So a
/// link reads without allocating: the accumulator and the destuffing buffer are
/// the caller's, and nothing else is held between calls.
pub fn next_frame_in<'d>(
    acc: &mut [u8],
    filled: &mut usize,
    destuffed: &'d mut DestuffBuffer,
) -> Option<Result<(u8, &'d [u8]), SerialFrameError>> {
    let held_len = (*filled).min(acc.len());
    let held = acc.get(..held_len).unwrap_or_default();
    let Some(eop_at) = held.iter().position(|&byte| byte == SERIAL_EOP) else {
        if held_len >= acc.len() {
            *filled = 0;
            return Some(Err(SerialFrameError::TooLarge));
        }
        *filled = held_len;
        return None;
    };
    let decoded = decode_frame_in(held.get(..eop_at).unwrap_or_default(), destuffed);
    // The EOP is held, so what follows it ends within what is held.
    let after = eop_at.saturating_add(1);
    acc.copy_within(after..held_len, 0);
    *filled = held_len.saturating_sub(after);
    Some(decoded)
}

/// Streaming frame boundary detector — the wz analogue of
/// `_z_read_serial_internal`'s byte-by-byte read-until-`0x00` loop
/// (serial_protocol.c:145-177). The link driver pushes received bytes
/// one at a time (or in chunks via [`SerialFrameReader::feed`]); a
/// complete frame is yielded when the `0x00` EOP arrives.
#[derive(Debug, Default)]
pub struct SerialFrameReader {
    buf: Vec<u8>,
}

impl SerialFrameReader {
    /// A fresh reader with an empty accumulator.
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    /// Push one received byte. Returns `Ok(Some(frame))` when the byte
    /// is the `0x00` EOP and the accumulated frame decodes; `Ok(None)`
    /// while still mid-frame; `Err` on a framing error (CRC mismatch,
    /// malformed, or accumulator overrun). The accumulator is always
    /// cleared at a frame boundary, so the reader resynchronises on the
    /// next EOP regardless of the outcome.
    pub fn push(&mut self, byte: u8) -> Result<Option<DecodedFrame>, SerialFrameError> {
        if byte == SERIAL_EOP {
            let result = decode_frame(&self.buf);
            self.buf.clear();
            return result.map(Some);
        }
        if self.buf.len() >= SERIAL_MAX_COBS_BUF {
            // The COBS body did not terminate within the on-wire bound.
            // `buf` excludes the 0x00 EOP, so this caps the body at
            // SERIAL_MAX_COBS_BUF; pico's `rb` counts the EOP too, one
            // byte tighter — both reject well past any valid frame (max
            // on-wire ~1514). Desync: drop the partial accumulation.
            self.buf.clear();
            return Err(SerialFrameError::TooLarge);
        }
        self.buf.push(byte);
        Ok(None)
    }

    /// Whether a frame has begun and not ended: bytes are held that the
    /// next `0x00` EOP closes into a frame. A reader of a tapped line reads
    /// it before a chunk to know whether the first frame the chunk completes
    /// began in an earlier one.
    pub fn mid_frame(&self) -> bool {
        !self.buf.is_empty()
    }

    /// Push a chunk of received bytes, collecting every complete frame
    /// they contain. A framing error on any single frame is returned
    /// immediately (the reader has already resynchronised past it).
    pub fn feed(&mut self, bytes: &[u8]) -> Result<Vec<DecodedFrame>, SerialFrameError> {
        let mut frames = Vec::new();
        for &b in bytes {
            if let Some(frame) = self.push(b)? {
                frames.push(frame);
            }
        }
        Ok(frames)
    }
}

// ─── handshake ───

/// The INIT an accepting side must carry across a flush, found in the bytes the
/// device had received when the flush was taken (open-debt 795).
///
/// A flush exists to discard what an EARLIER peer left on the wire, but an
/// initiator writes its INIT once and re-sends only after a RESET, which a
/// responder never sends: an INIT discarded with the stale bytes is a link that
/// never comes up. So the flush is split by frame. The returned header is the last
/// complete frame the responder handshake would take as its opener
/// ([`SerialHandshake::on_header`] answering [`HandshakeStep::EmitAndConnect`]);
/// every other byte in `received` -- data frames, a frame that fails its CRC, the
/// unterminated tail of a frame cut in half -- is stale and is not reported.
///
/// ## Frames have no leading delimiter
///
/// A frame on the wire is `COBS(body) 0x00`: only its END is marked. pico reads up
/// to and including the first `0x00` and deserialises that whole span as one frame
/// (`_z_read_serial_internal`, serial_protocol.c:145-177), and z-serial 0.3.1, the
/// crate upstream zenoh links, does the same (`internal_read` reads to the sentinel
/// and then `deserialize_into`s the span). Neither resynchronises inside a span:
/// stale bytes that no `0x00` closed, followed by a frame, are ONE span whose CRC
/// fails, so the frame is dropped. [`SerialFrameReader`] keeps exactly that
/// behaviour for the steady state. It is the wrong answer only for an `INIT`,
/// which the peer writes once.
///
/// ## What this adds
///
/// For this flush alone, each span (the bytes between two `0x00`, or from the start
/// of `received`) is searched for the frame that ENDS at its `0x00` from every start
/// offset instead of only the first. An offset is accepted only when
///
/// 1. the bytes from it are a well-formed COBS block sequence that lands exactly on
///    the span end (one backward pass; the span's first offset is tried without
///    this filter, as the reader would have), and
/// 2. [`decode_frame`] accepts them (the decoder is total; the declared length and
///    the CRC32 must agree), and
/// 3. the header is one the responder handshake takes as an opener.
///
/// So stale bytes are mistaken for an `INIT` only by passing the length check, an
/// INIT-without-ACK header and a 32-bit CRC together: below 2^-32 per candidate
/// offset, and a span offers at most [`SERIAL_MAX_COBS_BUF`] candidates (a frame
/// cannot be longer). The wire is not changed and nothing is sent: this only finds
/// the `INIT` the peer already wrote.
///
/// Not recovered, by design: the unterminated tail of `received` (no `0x00` yet, so
/// its end is unknown and what arrives after the flush completes it), so an `INIT`
/// whose body reached the device but whose `0x00` has not is not kept; and an `INIT`
/// that the line corrupted (its CRC fails at every offset).
///
/// Work is `O(n * SERIAL_MAX_COBS_BUF)` at the very worst (every offset of every
/// span lands and every decode runs to the span end) and `O(n)` for ordinary stale
/// bytes, `n` being `received.len()`. The caller bounds `n`: the accept's flush
/// reads at most `SERIAL_FLUSH_LIMIT` (1 MiB) and fails by name past it.
pub fn pending_init_header(received: &[u8]) -> Option<u8> {
    let responder = SerialHandshake::responder();
    let mut init = None;
    let mut span_start = 0usize;
    for (eop_at, _) in received
        .iter()
        .enumerate()
        .filter(|&(_, &byte)| byte == SERIAL_EOP)
    {
        // A span starts past the EOP before it, so it never starts past its own end.
        let span = received.get(span_start..eop_at).unwrap_or_default();
        if let Some(header) = init_header_ending_at(span, &responder) {
            init = Some(header);
        }
        span_start = eop_at.saturating_add(1);
    }
    init
}

/// The header of the first responder `INIT` whose frame ENDS at the end of `span`
/// (the bytes before one `0x00` EOP), trying every start offset a frame could have.
/// See [`pending_init_header`] for what is accepted and why.
fn init_header_ending_at(span: &[u8], responder: &SerialHandshake) -> Option<u8> {
    // No frame is longer than SERIAL_MAX_COBS_BUF, so earlier offsets cannot start one.
    let window_start = span.len().saturating_sub(SERIAL_MAX_COBS_BUF);
    let window = span.get(window_start..).unwrap_or_default();
    // `lands[i]`: the COBS blocks from `window[i]` end exactly at the window end.
    // A span holds no 0x00, so every code byte steps forward by at least one.
    let mut lands = alloc::vec![false; window.len().saturating_add(1)];
    if let Some(end) = lands.last_mut() {
        *end = true;
    }
    for (at, &code) in window.iter().enumerate().rev() {
        let next = at.saturating_add(usize::from(code));
        let landed = lands.get(next).copied().unwrap_or(false);
        if let Some(slot) = lands.get_mut(at) {
            *slot = landed;
        }
    }
    (0..window.len())
        .filter(|&at| (window_start == 0 && at == 0) || lands.get(at).copied().unwrap_or(false))
        .find_map(|at| {
            let frame = decode_frame(window.get(at..)?).ok()?;
            matches!(
                responder.on_header(frame.header),
                HandshakeStep::EmitAndConnect(_)
            )
            .then_some(frame.header)
        })
}

/// Which side of the point-to-point serial handshake a peer plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SerialRole {
    /// Sends INIT, waits for INIT|ACK (`_z_connect_serial`,
    /// serial_protocol.c:255-280).
    Initiator,
    /// Waits for INIT, replies INIT|ACK (the logical dual; in pico the
    /// responder is the remote peer, e.g. a zenoh router serial link).
    Responder,
}

/// The next action the handshake driver should take after feeding a
/// received header (or starting the handshake).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandshakeStep {
    /// Write these on-wire bytes (the responder's INIT|ACK reply) and
    /// treat the link as established in the same step — after
    /// acknowledging the peer's INIT the responder has nothing further to
    /// exchange. The connected transition is explicit (not implied by a
    /// bare `Emit`), so the driver does not infer link state from role.
    EmitAndConnect(Vec<u8>),
    /// The link handshake completed; the transport layer may proceed.
    Connected,
    /// The peer sent RESET — back off (`SERIAL_CONNECT_THROTTLE_TIME_MS`
    /// in pico) and re-drive via [`SerialHandshake::open`].
    Throttle,
    /// An unexpected header arrived; abort the link
    /// (`_z_connect_serial` returns `_Z_ERR_TRANSPORT_RX_FAILED`).
    Failed,
}

/// Pure serial-link handshake state machine (no I/O). The driver calls
/// [`open`](SerialHandshake::open) to obtain the first frame to send (if
/// any), then feeds each received frame's header to
/// [`on_header`](SerialHandshake::on_header) and acts on the returned
/// [`HandshakeStep`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SerialHandshake {
    role: SerialRole,
}

impl SerialHandshake {
    /// Initiator-side handshake.
    pub fn initiator() -> Self {
        Self {
            role: SerialRole::Initiator,
        }
    }

    /// Responder-side handshake.
    pub fn responder() -> Self {
        Self {
            role: SerialRole::Responder,
        }
    }

    /// The role this handshake plays.
    pub fn role(&self) -> SerialRole {
        self.role
    }

    /// The opening frame to emit, if any. The initiator emits a bare
    /// INIT frame (`_z_connect_serial` line 257-259); the responder
    /// emits nothing until it observes the peer's INIT. Also the
    /// re-drive entry point after a [`HandshakeStep::Throttle`]. The
    /// `Option` expresses ONLY that role asymmetry: the INIT is a frame of
    /// fixed bytes (`INIT_FRAME`), so there is no encode failure to alias
    /// with "responder is silent".
    pub fn open(&self) -> Option<Vec<u8>> {
        match self.role {
            SerialRole::Initiator => Some(INIT_FRAME.to_vec()),
            SerialRole::Responder => None,
        }
    }

    /// Feed a received frame's `header` byte and obtain the next step.
    ///
    /// - Initiator: INIT|ACK -> [`Connected`](HandshakeStep::Connected);
    ///   RESET -> [`Throttle`](HandshakeStep::Throttle); else
    ///   [`Failed`](HandshakeStep::Failed) (serial_protocol.c:266-276).
    /// - Responder: INIT (without ACK) ->
    ///   [`EmitAndConnect`](HandshakeStep::EmitAndConnect) carrying the
    ///   INIT|ACK reply (the connected transition is explicit); any other
    ///   header -> [`Failed`](HandshakeStep::Failed).
    pub fn on_header(&self, header: u8) -> HandshakeStep {
        match self.role {
            SerialRole::Initiator => {
                if has_flag(header, SERIAL_FLAG_INIT) && has_flag(header, SERIAL_FLAG_ACK) {
                    HandshakeStep::Connected
                } else if has_flag(header, SERIAL_FLAG_RESET) {
                    HandshakeStep::Throttle
                } else {
                    HandshakeStep::Failed
                }
            }
            SerialRole::Responder => {
                if has_flag(header, SERIAL_FLAG_INIT) && !has_flag(header, SERIAL_FLAG_ACK) {
                    // INIT|ACK of no payload is a frame of fixed bytes, as the
                    // initiator's INIT in `open` is.
                    HandshakeStep::EmitAndConnect(INIT_ACK_FRAME.to_vec())
                } else {
                    HandshakeStep::Failed
                }
            }
        }
    }
}

#[inline]
fn has_flag(header: u8, flag: u8) -> bool {
    header & flag != 0
}

// R311ny — the serial LOCATOR leaf (SerialEndpoint / SerialTarget /
// SerialLocatorError / parse_serial_locator) moved to the ungated
// `crate::locator` module so `AnyLocator::Serial` is an always-present
// variant (eliminating the cross-crate match-exhaustiveness skew). Only
// the FRAMING + HANDSHAKE below stays behind `transport-link-serial`.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixed_handshake_frames_are_what_the_encoder_writes() {
        assert_eq!(encode_frame(SERIAL_FLAG_INIT, &[]), Ok(INIT_FRAME.to_vec()));
        assert_eq!(
            encode_frame(SERIAL_FLAG_INIT | SERIAL_FLAG_ACK, &[]),
            Ok(INIT_ACK_FRAME.to_vec())
        );
    }
    use alloc::vec;

    // ─── frame byte-parity ───

    #[test]
    fn encode_frame_data_matches_pico_pre_cobs_plus_eop() {
        // header 0x00, payload ABCDEF, crc32 0xFBA72077 LE.
        // Pre-COBS frame [00 03 00 AB CD EF 77 20 A7 FB] (serial_envelope
        // byte-parity test), COBS [01 02 03 08 AB CD EF 77 20 A7 FB],
        // + EOP 0x00.
        let wire = encode_frame(0x00, &[0xAB, 0xCD, 0xEF]).expect("encode");
        assert_eq!(
            wire,
            vec![0x01, 0x02, 0x03, 0x08, 0xAB, 0xCD, 0xEF, 0x77, 0x20, 0xA7, 0xFB, 0x00]
        );
    }

    /// R3239 — the frame written into a caller's buffer is the pico frame, the
    /// same bytes for the byte-parity payload above, for an empty INIT, and for
    /// a full MTU payload of zeroes (the COBS worst case: every byte stuffed);
    /// the largest one fills no more than `SERIAL_MAX_COBS_BUF`.
    #[test]
    fn encode_frame_into_writes_the_pico_frame_in_place() {
        let mut out = [0u8; SERIAL_MAX_COBS_BUF];
        let n = encode_frame_into(0x00, &[0xAB, 0xCD, 0xEF], &mut out).expect("encode");
        assert_eq!(
            &out[..n],
            [0x01, 0x02, 0x03, 0x08, 0xAB, 0xCD, 0xEF, 0x77, 0x20, 0xA7, 0xFB, 0x00]
        );
        let zeroes = vec![0u8; SERIAL_MTU];
        let n = encode_frame_into(0x00, &zeroes, &mut out).expect("the largest frame fits");
        assert!(n <= SERIAL_MAX_COBS_BUF);
        let decoded = decode_frame(&out[..n]).expect("round trips");
        assert_eq!(decoded.payload, zeroes);
        let n = encode_frame_into(SERIAL_FLAG_INIT, &[], &mut out).expect("INIT");
        assert_eq!(
            &out[..n],
            &encode_frame(SERIAL_FLAG_INIT, &[]).expect("INIT")[..]
        );
    }

    /// R3239 — a buffer too short for the frame is refused, and a payload past
    /// the MTU is refused as it is by `encode_frame`.
    #[test]
    fn encode_frame_into_refuses_a_short_buffer_and_an_oversize_payload() {
        let mut short = [0u8; 11];
        assert_eq!(
            encode_frame_into(0x00, &[0xAB, 0xCD, 0xEF], &mut short),
            Err(SerialFrameError::Cobs),
            "the frame is 12 bytes"
        );
        let mut out = [0u8; SERIAL_MAX_COBS_BUF];
        assert_eq!(
            encode_frame_into(0x00, &vec![1u8; SERIAL_MTU + 1], &mut out),
            Err(SerialFrameError::TooLarge)
        );
    }

    /// The stuffed body alone is the frame without its EOP, and a payload past
    /// the MTU is refused before anything is stuffed. Turned red by a body that
    /// differs from the one `encode_frame` writes, or by one stuffed past the MTU.
    #[test]
    fn a_stuffed_body_is_the_frame_without_its_eop() {
        let mut stuffed = StuffBuffer::new();
        for payload in [&[0xAB, 0xCD, 0xEF][..], &[], &[0x11, 0x00, 0x22]] {
            stuff_frame(0x00, payload, &mut stuffed).expect("a frame of at most the MTU");
            let frame = encode_frame(0x00, payload).expect("a frame of at most the MTU");
            assert_eq!(Some(&frame[..frame.len() - 1]), Some(stuffed.as_slice()));
        }
        assert_eq!(
            stuff_frame(0x00, &vec![1u8; SERIAL_MTU + 1], &mut stuffed),
            Err(SerialFrameError::TooLarge)
        );
    }

    /// A destination the caller keeps frames every frame the same as one made
    /// for it, the longest frame after the shortest and the shortest after the
    /// longest: the stuffer empties it before it writes, so what an earlier
    /// frame left in it is not read.
    #[test]
    fn a_kept_stuffer_destination_frames_as_a_fresh_one_does() {
        let zeroes = [0u8; SERIAL_MTU];
        let frames: [(u8, &[u8]); 4] = [
            (0x00, &[0xAB, 0xCD, 0xEF]),
            (0x00, &zeroes),
            (SERIAL_FLAG_INIT, &[]),
            (0x00, &[0x11, 0x00, 0x22]),
        ];
        let mut kept = StuffBuffer::new();
        for (header, payload) in frames {
            let mut fresh = [0u8; SERIAL_MAX_COBS_BUF];
            let mut reused = [0u8; SERIAL_MAX_COBS_BUF];
            let n = encode_frame_into(header, payload, &mut fresh).expect("fresh");
            let m = encode_frame_stuffing(header, payload, &mut reused, &mut kept).expect("kept");
            assert_eq!(&fresh[..n], &reused[..m]);
        }
    }

    #[test]
    fn encode_frame_init_matches_pico() {
        // INIT frame: header 0x01, empty payload, crc 0x00000000.
        // Pre-COBS [01 00 00 00 00 00 00], COBS [02 01 01 01 01 01 01 01],
        // + EOP.
        let wire = encode_frame(SERIAL_FLAG_INIT, &[]).expect("encode INIT");
        assert_eq!(
            wire,
            vec![0x02, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x00]
        );
    }

    #[test]
    fn encode_frame_init_ack_matches_pico() {
        // INIT|ACK frame: header 0x03, empty payload.
        // Pre-COBS [03 00 00 00 00 00 00], COBS [02 03 01 01 01 01 01 01],
        // + EOP.
        let wire = encode_frame(SERIAL_FLAG_INIT | SERIAL_FLAG_ACK, &[]).expect("encode ACK");
        assert_eq!(
            wire,
            vec![0x02, 0x03, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x00]
        );
    }

    /// A frame read through as its bytes arrive, cut anywhere, gives the payload [`decode_frame`]
    /// gives, told its length before any byte of it, and ends at its end marker; a payload that
    /// stuffs into a block of 254 bytes and one of zeros are read alike. Turned red by a zero a
    /// block's stuffing took out written where it was not, or a CRC counted over other bytes.
    #[test]
    fn a_frame_read_through_gives_the_payload_its_decoding_gives() {
        for payload in [
            alloc::vec![0xAB, 0xCD, 0xEF],
            alloc::vec![],
            alloc::vec![0, 7, 0, 0, 9],
            alloc::vec![0x55; 600],
        ] {
            let wire = encode_frame(0x00, &payload).expect("encode");
            for piece in [1, 5, wire.len()] {
                let mut region = alloc::vec![0u8; wire.len()];
                let mut through = FrameThrough::new();
                let (mut out, mut raw, mut held) = (0, 0, 0);
                let mut told = None;
                for part in wire.chunks(piece) {
                    region[held..held + part.len()].copy_from_slice(part);
                    held += part.len();
                    while let Some(len) = through
                        .read(&mut region[..held], &mut out, &mut raw)
                        .expect("a frame the encoder wrote")
                    {
                        assert_eq!(out, 0, "the length comes before the payload");
                        told = Some(len);
                    }
                }
                assert!(through.ended(), "pieces of {piece}");
                assert_eq!(raw, wire.len(), "read to the end marker");
                assert_eq!(told, Some(payload.len()));
                assert_eq!(&region[..out], payload.as_slice(), "pieces of {piece}");
                assert_eq!(through.rest(), 0);
            }
        }
    }

    /// A frame whose payload a byte was changed in is refused at its CRC, one that destuffs to
    /// more than its fields as malformed, and one cut short by its end marker as well: each as
    /// [`decode_frame`] refuses it. Turned red by a reading that hands on a frame the decoder
    /// drops.
    #[test]
    fn a_frame_read_through_is_refused_where_its_decoding_is() {
        let read = |wire: &[u8]| -> Result<bool, SerialFrameError> {
            let mut region = wire.to_vec();
            let mut through = FrameThrough::new();
            let (mut out, mut raw) = (0, 0);
            while through.read(&mut region, &mut out, &mut raw)?.is_some() {}
            Ok(through.ended())
        };
        let good = encode_frame(0x00, &[0xAB, 0xCD, 0xEF]).expect("encode");
        assert_eq!(read(&good), Ok(true), "CONTROL");
        let mut damaged = good.clone();
        damaged[4] ^= 0xFF;
        assert_eq!(decode_frame(&damaged), Err(SerialFrameError::CrcMismatch));
        assert_eq!(read(&damaged), Err(SerialFrameError::CrcMismatch));
        let short = [&good[..good.len() - 3], &[SERIAL_EOP][..]].concat();
        assert_eq!(read(&short), Err(SerialFrameError::Malformed));
        let mut long = good[..good.len() - 1].to_vec();
        long.extend_from_slice(&[0x02, 0x99, SERIAL_EOP]);
        assert_eq!(read(&long), Err(SerialFrameError::Malformed));
    }

    #[test]
    fn decode_frame_inverts_encode() {
        for &(header, payload) in &[
            (0x00u8, &[0xAB, 0xCD, 0xEF][..]),
            (0x01u8, &[][..]),
            (0x00u8, &[0x00, 0x00, 0x11][..]),
            (0x00u8, &[0x42; 257][..]),
        ] {
            let wire = encode_frame(header, payload).expect("encode");
            let decoded = decode_frame(&wire).expect("decode");
            assert_eq!(decoded.header, header);
            assert_eq!(decoded.payload, payload);
        }
    }

    #[test]
    fn decode_frame_tolerates_missing_eop() {
        // cobs_decode stops on the 0x00 code byte, so a frame body
        // without the trailing EOP still decodes.
        let wire = encode_frame(0x00, &[0xAB, 0xCD, 0xEF]).expect("encode");
        let no_eop = &wire[..wire.len() - 1];
        let decoded = decode_frame(no_eop).expect("decode without EOP");
        assert_eq!(decoded.payload, vec![0xAB, 0xCD, 0xEF]);
    }

    #[test]
    fn decode_frame_rejects_crc_mismatch() {
        // Flip a payload byte inside the COBS body so the carried CRC no
        // longer matches; the envelope still decodes but the CRC check
        // fails (pico discards: serial.c:114).
        let mut wire = encode_frame(0x00, &[0xAB, 0xCD, 0xEF]).expect("encode");
        // byte index 4 is the first payload byte (0xAB) inside COBS.
        wire[4] ^= 0xFF;
        assert_eq!(decode_frame(&wire), Err(SerialFrameError::CrcMismatch));
    }

    #[test]
    fn decode_frame_rejects_trailing_bytes() {
        // pico rejects a destuffed frame longer than its declared fields
        // (`expected_size != decoded_size`, serial.c:92). Build a valid
        // frame's pre-COBS bytes, append one extra byte, re-COBS: the
        // envelope still decodes but the leftover byte must be rejected.
        let env = SerialEnvelope {
            header: 0x00,
            payload_len: 3,
            payload: wz_codecs::Bounded::new(FrameSlice::new(&[0xABu8, 0xCD, 0xEF])).unwrap(),
            crc32: crc32(&[0xAB, 0xCD, 0xEF]),
        };
        let mut pre_cobs = env.encode_to_vec();
        pre_cobs.push(0x99); // trailing garbage after crc32
        let mut cobs = StuffBuffer::new();
        cobs_encode(&pre_cobs, &mut cobs).expect("cobs");
        let mut wire = cobs.as_slice().to_vec();
        wire.push(SERIAL_EOP);
        assert_eq!(decode_frame(&wire), Err(SerialFrameError::Malformed));
    }

    #[test]
    fn encode_frame_rejects_oversize_payload() {
        let too_big = vec![0u8; SERIAL_MTU + 1];
        assert_eq!(
            encode_frame(0x00, &too_big),
            Err(SerialFrameError::TooLarge)
        );
    }

    #[test]
    fn encode_frame_accepts_mtu_payload() {
        let max = vec![0x55u8; SERIAL_MTU];
        let wire = encode_frame(0x00, &max).expect("MTU payload encodes");
        let decoded = decode_frame(&wire).expect("MTU payload decodes");
        assert_eq!(decoded.payload.len(), SERIAL_MTU);
    }

    // ─── streaming reader ───

    #[test]
    fn reader_yields_frame_at_eop() {
        let wire = encode_frame(0x00, &[0xAB, 0xCD, 0xEF]).expect("encode");
        let mut reader = SerialFrameReader::new();
        let mut got = None;
        for &b in &wire {
            if let Some(frame) = reader.push(b).expect("push") {
                got = Some(frame);
            }
        }
        let frame = got.expect("one frame at EOP");
        assert_eq!(frame.header, 0x00);
        assert_eq!(frame.payload, vec![0xAB, 0xCD, 0xEF]);
    }

    #[test]
    fn reader_feed_splits_multiple_frames() {
        let mut stream = encode_frame(0x00, &[0x11, 0x22]).expect("f1");
        stream.extend(encode_frame(0x00, &[0x00, 0x33]).expect("f2"));
        stream.extend(encode_frame(0x01, &[]).expect("f3"));

        let mut reader = SerialFrameReader::new();
        let frames = reader.feed(&stream).expect("feed");
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0].payload, vec![0x11, 0x22]);
        assert_eq!(frames[1].payload, vec![0x00, 0x33]);
        assert_eq!(frames[2].header, 0x01);
        assert_eq!(frames[2].payload, Vec::<u8>::new());
    }

    #[test]
    fn reader_propagates_crc_error_and_resyncs() {
        let mut bad = encode_frame(0x00, &[0xAB, 0xCD, 0xEF]).expect("encode");
        bad[4] ^= 0xFF;
        let good = encode_frame(0x00, &[0x11]).expect("encode");

        let mut reader = SerialFrameReader::new();
        assert_eq!(reader.feed(&bad), Err(SerialFrameError::CrcMismatch));
        // The reader cleared its accumulator at the bad EOP, so the next
        // well-formed frame still decodes.
        let frames = reader.feed(&good).expect("resync");
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].payload, vec![0x11]);
    }

    /// A COBS code byte promises that many bytes follow it; line noise can promise
    /// more than the frame holds. The decoder is total (it ends the group at the
    /// input end like pico's), so the shortened frame reaches the length check and
    /// is rejected there: this is the byte string the open-debt 795 accept flush
    /// meets on a wire with a stale, mangled frame on it.
    #[test]
    fn a_cobs_block_that_overruns_the_frame_is_rejected_and_the_reader_resyncs() {
        let mut reader = SerialFrameReader::new();
        assert_eq!(
            reader.feed(b"\x11\x22\x33-mangled\x00"),
            Err(SerialFrameError::Malformed)
        );
        let good = encode_frame(0x00, &[0x11]).expect("encode");
        let frames = reader.feed(&good).expect("resync");
        assert_eq!(frames[0].payload, vec![0x11]);
    }

    /// Cutting a valid frame at any byte, with or without the EOP put back,
    /// never panics and is never accepted: the shortened frame fails the length
    /// or CRC check. (The same sweep against the real pico codec, and against
    /// overwritten code bytes, is in `wz-integration-tests`.)
    #[test]
    fn every_strict_prefix_of_a_frame_is_rejected_without_panicking() {
        for payload in [&[][..], &[0x00, 0x11, 0x00][..], &[0xAB; 600][..]] {
            let wire = encode_frame(0x00, payload).expect("encode");
            for cut in 0..wire.len() - 1 {
                assert!(decode_frame(&wire[..cut]).is_err(), "cut {cut}");
                let mut with_eop = wire[..cut].to_vec();
                with_eop.push(SERIAL_EOP);
                assert!(decode_frame(&with_eop).is_err(), "cut {cut} + EOP");
            }
        }
    }

    #[test]
    fn a_cobs_block_that_ends_exactly_at_the_frame_end_is_not_an_overrun() {
        // Code 0x03 promises two data bytes and there are exactly two.
        assert_eq!(
            decode_frame(&[0x03, 0xAA, 0xBB, 0x00]),
            Err(SerialFrameError::Malformed),
            "well-formed COBS, too short to be a frame: rejected by the envelope, \
             not by the COBS check"
        );
    }

    // ─── reading into kept buffers ───

    /// A frame and the reader's verdict, owned, so that two reads can be compared.
    type Read = Option<Result<(u8, Vec<u8>), SerialFrameError>>;

    fn next_owned(acc: &mut [u8], filled: &mut usize, kept: &mut DestuffBuffer) -> Read {
        next_frame_in(acc, filled, kept).map(|read| read.map(|(h, p)| (h, p.to_vec())))
    }

    /// Turned red by a `decode_frame_in` whose checks drift from `decode_frame`'s,
    /// or one that hands back the wrong part of the destuffed frame.
    #[test]
    fn a_frame_decoded_into_a_kept_buffer_reads_as_one_decoded_into_its_own() {
        let mut kept = DestuffBuffer::new();
        let mtu = vec![0x5A; SERIAL_MTU];
        let long = vec![0xAB; 600];
        let cases: [(u8, &[u8]); 4] = [
            (0x00, b""),
            (SERIAL_FLAG_INIT, &[0x00, 0x11, 0x00]),
            (0x00, &long),
            (0x00, &mtu),
        ];
        for (header, payload) in cases {
            let wire = encode_frame(header, payload).expect("encode");
            let own = decode_frame(&wire).expect("decode");
            let (read_header, read_payload) =
                decode_frame_in(&wire, &mut kept).expect("decode into the kept buffer");
            assert_eq!(read_header, header);
            assert_eq!(read_payload, payload);
            assert_eq!(own.payload.as_slice(), payload);
        }
        let mut damaged = encode_frame(0x00, b"payload").expect("encode");
        let at = damaged
            .iter()
            .position(|&b| b == b'y')
            .expect("payload byte");
        damaged[at] ^= 0x01;
        assert_eq!(decode_frame(&damaged), Err(SerialFrameError::CrcMismatch));
        assert_eq!(
            decode_frame_in(&damaged, &mut kept).map(|(h, p)| (h, p.to_vec())),
            Err(SerialFrameError::CrcMismatch)
        );
    }

    /// Two frames and the head of a third in one read: each frame is taken in turn,
    /// the third's head stays at the front until its EOP arrives. Turned red by a
    /// reader that does not move the tail to the front (`copy_within`) or miscounts
    /// what is left (`*filled`).
    #[test]
    fn the_kept_reader_takes_frames_one_at_a_time_and_keeps_the_tail() {
        let first = encode_frame(0x00, b"first").expect("encode");
        let second = encode_frame(SERIAL_FLAG_INIT, &[]).expect("encode");
        let third = encode_frame(0x00, b"third").expect("encode");
        let head = &third[..third.len() - 1];
        let mut wire = first.clone();
        wire.extend_from_slice(&second);
        wire.extend_from_slice(head);
        let mut acc = [0u8; SERIAL_MAX_COBS_BUF];
        acc[..wire.len()].copy_from_slice(&wire);
        let mut filled = wire.len();
        let mut kept = DestuffBuffer::new();
        assert_eq!(
            next_owned(&mut acc, &mut filled, &mut kept),
            Some(Ok((0x00, b"first".to_vec())))
        );
        assert_eq!(
            next_owned(&mut acc, &mut filled, &mut kept),
            Some(Ok((SERIAL_FLAG_INIT, Vec::new())))
        );
        assert_eq!(next_owned(&mut acc, &mut filled, &mut kept), None);
        assert_eq!(
            &acc[..filled],
            head,
            "the third frame's head waits at the front"
        );
        acc[filled] = SERIAL_EOP;
        filled += 1;
        assert_eq!(
            next_owned(&mut acc, &mut filled, &mut kept),
            Some(Ok((0x00, b"third".to_vec())))
        );
        assert_eq!(filled, 0);
        assert_eq!(next_owned(&mut acc, &mut filled, &mut kept), None);
    }

    /// A span that fails its CRC is taken out with its error and the frame after it
    /// is read by the next call, as the streaming reader resynchronises.
    #[test]
    fn a_damaged_span_is_answered_and_the_frame_after_it_is_read() {
        let mut damaged = encode_frame(0x00, b"payload").expect("encode");
        let at = damaged
            .iter()
            .position(|&b| b == b'y')
            .expect("payload byte");
        damaged[at] ^= 0x01;
        let good = encode_frame(0x00, b"good").expect("encode");
        let mut wire = damaged;
        wire.extend_from_slice(&good);
        let mut acc = [0u8; SERIAL_MAX_COBS_BUF];
        acc[..wire.len()].copy_from_slice(&wire);
        let mut filled = wire.len();
        let mut kept = DestuffBuffer::new();
        assert_eq!(
            next_owned(&mut acc, &mut filled, &mut kept),
            Some(Err(SerialFrameError::CrcMismatch))
        );
        assert_eq!(
            next_owned(&mut acc, &mut filled, &mut kept),
            Some(Ok((0x00, b"good".to_vec())))
        );
        assert_eq!(filled, 0);
    }

    /// An accumulator with room left and no EOP waits for more; one that is full
    /// with no EOP is emptied and answered as too large, and the reader goes on to
    /// the next frame. Turned red by a reader that keeps the full accumulator
    /// (`*filled = 0`), which would never read again.
    #[test]
    fn a_full_accumulator_with_no_end_marker_is_emptied_as_too_large() {
        let mut acc = [0x55u8; SERIAL_MAX_COBS_BUF];
        let mut kept = DestuffBuffer::new();
        let mut filled = SERIAL_MAX_COBS_BUF - 1;
        assert_eq!(next_owned(&mut acc, &mut filled, &mut kept), None);
        assert_eq!(filled, SERIAL_MAX_COBS_BUF - 1, "room left: it waits");
        filled = SERIAL_MAX_COBS_BUF;
        assert_eq!(
            next_owned(&mut acc, &mut filled, &mut kept),
            Some(Err(SerialFrameError::TooLarge))
        );
        assert_eq!(filled, 0);
        let good = encode_frame(0x00, b"after").expect("encode");
        acc[..good.len()].copy_from_slice(&good);
        filled = good.len();
        assert_eq!(
            next_owned(&mut acc, &mut filled, &mut kept),
            Some(Ok((0x00, b"after".to_vec())))
        );
    }

    /// The kept reader and the streaming one give the same frames and verdicts for
    /// one wire, frame by frame.
    #[test]
    fn the_kept_reader_reads_what_the_streaming_reader_reads() {
        let mut wire = encode_frame(0x00, b"one").expect("encode");
        wire.extend_from_slice(b"\x11\x22\x33\x00");
        wire.extend_from_slice(
            &encode_frame(SERIAL_FLAG_INIT | SERIAL_FLAG_ACK, &[]).expect("encode"),
        );
        wire.extend_from_slice(&encode_frame(0x00, &[0x00; 40]).expect("encode"));
        let mut streaming = SerialFrameReader::new();
        let mut expected: Vec<Result<(u8, Vec<u8>), SerialFrameError>> = Vec::new();
        for &byte in &wire {
            match streaming.push(byte) {
                Ok(None) => {}
                Ok(Some(frame)) => expected.push(Ok((frame.header, frame.payload))),
                Err(why) => expected.push(Err(why)),
            }
        }
        let mut acc = [0u8; SERIAL_MAX_COBS_BUF];
        acc[..wire.len()].copy_from_slice(&wire);
        let mut filled = wire.len();
        let mut kept = DestuffBuffer::new();
        let mut read = Vec::new();
        while let Some(verdict) = next_owned(&mut acc, &mut filled, &mut kept) {
            read.push(verdict);
        }
        assert_eq!(read, expected);
        assert_eq!(read.len(), 4);
    }

    // ─── handshake ───

    #[test]
    fn initiator_opens_with_init_frame() {
        let hs = SerialHandshake::initiator();
        let init = hs.open().expect("initiator emits INIT");
        // INIT frame on the wire.
        assert_eq!(init, encode_frame(SERIAL_FLAG_INIT, &[]).unwrap());
        // And it decodes back to a bare INIT header.
        assert_eq!(decode_frame(&init).unwrap().header, SERIAL_FLAG_INIT);
    }

    #[test]
    fn responder_is_silent_until_init() {
        assert_eq!(SerialHandshake::responder().open(), None);
    }

    #[test]
    fn initiator_connects_on_init_ack() {
        let hs = SerialHandshake::initiator();
        assert_eq!(
            hs.on_header(SERIAL_FLAG_INIT | SERIAL_FLAG_ACK),
            HandshakeStep::Connected
        );
    }

    #[test]
    fn initiator_throttles_on_reset() {
        let hs = SerialHandshake::initiator();
        assert_eq!(hs.on_header(SERIAL_FLAG_RESET), HandshakeStep::Throttle);
    }

    #[test]
    fn initiator_fails_on_unexpected_header() {
        let hs = SerialHandshake::initiator();
        // A bare INIT (no ACK) is not a valid initiator response.
        assert_eq!(hs.on_header(SERIAL_FLAG_INIT), HandshakeStep::Failed);
    }

    #[test]
    fn responder_acks_init() {
        let hs = SerialHandshake::responder();
        match hs.on_header(SERIAL_FLAG_INIT) {
            HandshakeStep::EmitAndConnect(ack) => {
                assert_eq!(
                    ack,
                    encode_frame(SERIAL_FLAG_INIT | SERIAL_FLAG_ACK, &[]).unwrap()
                );
            }
            other => panic!("responder must emit INIT|ACK and connect, got {other:?}"),
        }
    }

    #[test]
    fn handshake_roles_drive_each_other() {
        // End-to-end over the frame codec: initiator INIT -> responder
        // decodes -> emits INIT|ACK -> initiator decodes -> Connected.
        let initiator = SerialHandshake::initiator();
        let responder = SerialHandshake::responder();

        let init_wire = initiator.open().expect("INIT");
        let init_hdr = decode_frame(&init_wire).expect("decode INIT").header;

        let ack_wire = match responder.on_header(init_hdr) {
            HandshakeStep::EmitAndConnect(bytes) => bytes,
            other => panic!("expected ACK emit + connect, got {other:?}"),
        };
        let ack_hdr = decode_frame(&ack_wire).expect("decode ACK").header;

        assert_eq!(initiator.on_header(ack_hdr), HandshakeStep::Connected);
    }

    // ─── pending_init_header (open-debt 795) ───

    fn init_wire() -> Vec<u8> {
        encode_frame(SERIAL_FLAG_INIT, &[]).unwrap()
    }

    #[test]
    fn a_wire_with_no_bytes_holds_no_init() {
        assert_eq!(pending_init_header(&[]), None);
    }

    #[test]
    fn a_lone_init_frame_is_kept() {
        assert_eq!(pending_init_header(&init_wire()), Some(SERIAL_FLAG_INIT));
    }

    #[test]
    fn frames_a_responder_would_not_take_as_its_opener_are_not_kept() {
        for header in [0x00, SERIAL_FLAG_INIT | SERIAL_FLAG_ACK, SERIAL_FLAG_RESET] {
            let wire = encode_frame(header, b"x").unwrap();
            assert_eq!(
                pending_init_header(&wire),
                None,
                "header {header:#04x} is stale to a responder"
            );
        }
    }

    #[test]
    fn stale_frames_before_and_after_an_init_are_dropped_and_the_init_is_kept() {
        let mut wire = encode_frame(0x00, b"left behind").unwrap();
        wire.extend_from_slice(b"\x11\x22\x33-mangled\x00");
        wire.extend_from_slice(&init_wire());
        wire.extend_from_slice(&encode_frame(0x00, b"after").unwrap());
        assert_eq!(pending_init_header(&wire), Some(SERIAL_FLAG_INIT));
    }

    #[test]
    fn an_init_cut_off_before_its_end_marker_is_not_a_frame_yet() {
        let wire = init_wire();
        assert_eq!(pending_init_header(&wire[..wire.len() - 1]), None);
    }

    /// Stale bytes that no EOP closed: truncated frame bodies of every length, runs
    /// that look like COBS codes, and one longer than any frame.
    fn stale_fragments() -> Vec<Vec<u8>> {
        let mut fragments = Vec::new();
        let body = encode_frame(0x00, b"a frame the dead peer was sending").unwrap();
        for cut in 1..body.len() - 1 {
            fragments.push(body[..cut].to_vec());
        }
        for len in 1..=64usize {
            fragments.push(alloc::vec![0x01; len]);
            fragments.push(alloc::vec![0xFF; len]);
            fragments.push((0..len).map(|i| (i % 254) as u8 + 1).collect());
        }
        fragments.push(alloc::vec![0x55; 3 * SERIAL_MAX_COBS_BUF + 7]);
        fragments
    }

    /// With no EOP between them a stale fragment and the INIT that follows are one
    /// span on the wire, and pico (and upstream) drop that span on its CRC. The
    /// accept's flush searches the span for the frame that ends at its EOP, so the
    /// INIT, which its peer wrote once, is not lost behind the fragment.
    #[test]
    fn an_unterminated_fragment_glued_to_an_init_does_not_hide_it() {
        for fragment in stale_fragments() {
            let mut wire = fragment.clone();
            wire.extend_from_slice(&init_wire());
            assert_eq!(
                pending_init_header(&wire),
                Some(SERIAL_FLAG_INIT),
                "fragment of {} byte(s) {:02X?}",
                fragment.len(),
                &fragment[..fragment.len().min(8)]
            );
        }
    }

    /// Fragment, data frame, fragment, INIT, fragment, INIT: the LAST INIT wins, as
    /// it did when only whole frames were looked at, and the stale data frame and
    /// the fragments around it are not reported.
    #[test]
    fn the_last_init_wins_among_fragments_and_data_frames() {
        let first = encode_frame(SERIAL_FLAG_INIT, &[]).unwrap();
        let second = encode_frame(SERIAL_FLAG_INIT | SERIAL_FLAG_RESET, &[]).unwrap();
        let data = encode_frame(0x00, b"stale data").unwrap();
        let fragment = b"\x07\x22\x33".to_vec();

        let mut wire = fragment.clone();
        wire.extend_from_slice(&data);
        wire.extend_from_slice(&fragment);
        wire.extend_from_slice(&first);
        wire.extend_from_slice(&fragment);
        wire.extend_from_slice(&second);
        assert_eq!(
            pending_init_header(&wire),
            Some(SERIAL_FLAG_INIT | SERIAL_FLAG_RESET)
        );

        // The same bytes with the two INITs swapped: the answer follows the order
        // on the wire, not the header value.
        let mut swapped = fragment.clone();
        swapped.extend_from_slice(&data);
        swapped.extend_from_slice(&fragment);
        swapped.extend_from_slice(&second);
        swapped.extend_from_slice(&fragment);
        swapped.extend_from_slice(&first);
        assert_eq!(pending_init_header(&swapped), Some(SERIAL_FLAG_INIT));

        // A fragment glued to a data frame, with nothing after it, holds no INIT.
        let mut stale = fragment;
        stale.extend_from_slice(&data);
        assert_eq!(pending_init_header(&stale), None);
    }

    /// Bytes that are no INIT keep nothing, however the search is aimed at them:
    /// every nonzero byte pair and triple-with-codes, runs of valid-looking codes,
    /// and frames a responder does not take as its opener, all closed by an EOP.
    #[test]
    fn garbage_holds_no_init() {
        for first in 1..=255u8 {
            for second in 1..=255u8 {
                assert_eq!(
                    pending_init_header(&[first, second, SERIAL_EOP]),
                    None,
                    "{first:02X} {second:02X}"
                );
            }
        }
        for fragment in stale_fragments() {
            let mut closed = fragment.clone();
            closed.push(SERIAL_EOP);
            assert_eq!(pending_init_header(&closed), None);
            let mut with_data = fragment;
            with_data.extend_from_slice(&encode_frame(0x00, b"x").unwrap());
            assert_eq!(pending_init_header(&with_data), None);
        }
        for header in [0x00, SERIAL_FLAG_INIT | SERIAL_FLAG_ACK, SERIAL_FLAG_RESET] {
            let mut wire = b"\x05\x11".to_vec();
            wire.extend_from_slice(&encode_frame(header, &[]).unwrap());
            assert_eq!(pending_init_header(&wire), None, "header {header:#04x}");
        }
    }

    /// The limits of the search, stated and held so nobody mistakes the recovery
    /// for a guarantee. An INIT whose body reached the device but whose EOP has not
    /// is the unterminated tail: its end is unknown, so it is not kept (what arrives
    /// after the flush completes it). An INIT the line corrupted fails its CRC at
    /// every offset, however it is placed.
    #[test]
    fn what_the_search_does_not_recover() {
        let init = init_wire();
        let mut cut = b"\x11\x22\x33".to_vec();
        cut.extend_from_slice(&init[..init.len() - 1]);
        assert_eq!(pending_init_header(&cut), None, "no EOP yet");

        // The control: the same frame, intact, is found behind the same fragment.
        let intact = encode_frame(SERIAL_FLAG_INIT, b"abc").unwrap();
        let mut found = b"\x11\x22\x33".to_vec();
        found.extend_from_slice(&intact);
        assert_eq!(pending_init_header(&found), Some(SERIAL_FLAG_INIT));

        let mut corrupt = intact.clone();
        let payload_at = corrupt.iter().position(|&b| b == b'a').expect("payload");
        corrupt[payload_at] ^= 0x01;
        let mut glued = b"\x11\x22\x33".to_vec();
        glued.extend_from_slice(&corrupt);
        assert_eq!(pending_init_header(&glued), None, "corrupted INIT");
        assert_eq!(pending_init_header(&corrupt), None, "corrupted INIT alone");
    }

    /// The search is bounded by the frame limit per span, not by the span: an INIT
    /// behind more stale bytes than a frame can hold is found, and many long spans
    /// of the most search-friendly bytes (every offset lands) stay cheap.
    #[test]
    fn the_search_is_bounded_by_the_frame_limit() {
        let mut wire = Vec::new();
        for _ in 0..8 {
            wire.extend_from_slice(&alloc::vec![0x01; SERIAL_MAX_COBS_BUF + 400]);
            wire.push(SERIAL_EOP);
        }
        wire.extend_from_slice(&alloc::vec![0x01; 10 * SERIAL_MAX_COBS_BUF]);
        wire.extend_from_slice(&init_wire());
        assert_eq!(pending_init_header(&wire), Some(SERIAL_FLAG_INIT));
    }

    // R311ny — serial-locator parse tests moved with their leaf to
    // `crate::locator` (the framing / handshake tests above stay here).
}
