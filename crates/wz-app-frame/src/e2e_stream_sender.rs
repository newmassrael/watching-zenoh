// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The SENDING side of an end-to-end protected message, kept per stream: a
//! payload protected under a profile and the caller's header values, with the
//! counter the sender keeps for each stream it sends on.
//!
//! [`crate::e2e_frame::build`] builds one frame from values that include the
//! counter. A node that repeats a message, and sends it on several streams (the
//! instances of one message), keeps a counter per stream; a [`StreamSender`] is
//! that rule written once. Its header values are fixed when it is made, the
//! counter field excepted, and the parts of the profile's message cell, which a
//! frame may state for itself ([`CellValues`]).
//!
//! # A cell stated per frame
//!
//! A node that answers several peers on one message keeps ONE counter for all
//! of its answers, while each answer names its own peer, kind and result in the
//! message cell. Two senders made with two sets of values would keep two
//! counters, and the second peer's first answer would carry the first value of
//! its own counter rather than the next value of the message's. So the kind,
//! the result and the sender identity may be given with each frame
//! ([`StreamSender::protect_cell_into`]): the frame carries them in place of
//! the fixed values, and the stream's counter moves on as for any frame. A part
//! the profile derives from the node's address is the node's, and is refused,
//! as a value that does not fit its part or is above its `max` is; a refusal consumes no counter
//! value. A frame that states no part is the frame [`StreamSender::protect_into`]
//! builds.
//!
//! # The counter
//!
//! * Every stream starts at the same first value. A frame that is built
//!   carries its stream's next value, which then moves by one. A refusal of any
//!   kind builds no frame and consumes no value.
//! * After the largest value the counter field holds, the stream's next frame
//!   is refused under [`Rollover::Refuse`] and counts on from zero under
//!   [`Rollover::Wrap`].
//! * A first value, or a value [`StreamSender::set`] is given, that does not fit
//!   the counter field is refused there, by name.
//! * The values must not state the counter field: there would be no rule for
//!   which of the two wins.
//!
//! # The CRC cache
//!
//! A periodic message often sends the same payload again. With the cache on,
//! each stream keeps the frame it last built and the CRC register after the
//! covered pieces that come before the counter in the profile's feeding order:
//! those pieces cannot change while the payload does not, since every other
//! header value is fixed and the length follows the payload. A frame for an
//! unchanged payload is then the kept frame with the new counter written in,
//! and its CRC is the kept register fed only the pieces from the counter on. It
//! is the same CRC by construction, because feeding is associative
//! ([`crate::e2e_crc::Digest::resume`]); the tests compare it, byte for byte, with
//! the full computation of [`crate::e2e_frame::build`], which stays the
//! reference.

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use wz_session_core::text_out::{show, PieceOut, Pieces};
use wz_session_core::{put_pieces, sentence};

use crate::e2e_crc::Digest;
use crate::e2e_frame::{
    build_template, check_template, crc_over, feed, frame_size, lead_fits, read_be, write_be,
    BuildError, Values,
};
use crate::e2e_profile::{Cover, Profile};

/// What a stream does after the frame that carried the largest counter value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rollover {
    /// Refuse the next frame. The default.
    #[default]
    Refuse,
    /// Count on from zero.
    Wrap,
}

/// How a sender is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SenderOptions {
    /// How many streams the sender keeps a counter for, at least 1.
    pub streams: usize,
    /// The value the first frame of every stream carries.
    pub first_counter: u64,
    /// What a stream does after its largest value.
    pub rollover: Rollover,
    /// Whether a stream keeps its last frame to protect an unchanged payload
    /// again without the full CRC computation.
    pub crc_cache: bool,
}

impl Default for SenderOptions {
    fn default() -> Self {
        Self {
            streams: 1,
            first_counter: 0,
            rollover: Rollover::Refuse,
            crc_cache: false,
        }
    }
}

/// Why a sender, or a frame, was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendError {
    /// The header values, or the payload, are refused as a build refuses them.
    Build(BuildError),
    /// The values state the counter field, which is the sender's.
    CounterStated {
        /// The counter field.
        field: String,
    },
    /// A counter value that does not fit the counter field.
    CounterDoesNotFit {
        /// The value given.
        value: u64,
        /// The largest the field holds.
        max: u64,
    },
    /// A sender of no stream.
    NoStreams,
    /// A stream the sender does not have.
    NoSuchStream {
        /// The stream asked for.
        stream: usize,
        /// How many the sender has.
        streams: usize,
    },
    /// The buffer a frame is written into is shorter than the frame.
    Capacity {
        /// The frame's bytes.
        need: usize,
        /// The buffer's.
        have: usize,
    },
    /// The stream sent its largest value and does not wrap.
    Spent {
        /// The stream.
        stream: usize,
        /// The value it last sent.
        max: u64,
    },
    /// A frame states a part of the message cell the profile's cell does not name, or the
    /// profile names no cell.
    NoCellPart {
        /// `kind`, `result` or `sender`.
        part: &'static str,
    },
    /// A frame states a part of the message cell the profile derives from the node's address.
    CellPartDerived {
        /// `kind`, `result` or `sender`.
        part: &'static str,
    },
    /// A frame states a value of the message cell that does not fit its part, or is above the
    /// part's `max`.
    CellValueDoesNotFit {
        /// `kind`, `result` or `sender`.
        part: &'static str,
        /// The value given.
        value: u64,
        /// The largest value a node states in the part: its `max`, or what its bits hold.
        max: u64,
    },
}

impl Pieces for SendError {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::Build(e) => put_pieces!(out, e),
            Self::CounterStated { field } => put_pieces!(
                out,
                "/",
                field,
                ": the sender keeps the counter field `",
                field,
                "`, so the values must \
                 not state it"
            ),
            Self::CounterDoesNotFit { value, max } => put_pieces!(
                out,
                "the counter value ",
                value,
                " does not fit the counter field (largest ",
                max,
                ")"
            ),
            Self::NoStreams => out.put("a sender keeps at least one stream"),
            Self::NoSuchStream { stream, streams } => put_pieces!(
                out,
                "stream ",
                stream,
                " is not one of the sender's ",
                streams,
                " streams"
            ),
            Self::Capacity { need, have } => put_pieces!(
                out,
                "the frame is ",
                need,
                " bytes and the buffer it is written into holds ",
                have
            ),
            Self::Spent { stream, max } => put_pieces!(
                out,
                "stream ",
                stream,
                " has sent its largest counter value, ",
                max,
                ", and this sender \
                 does not wrap: no frame is built"
            ),
            Self::NoCellPart { part } => put_pieces!(
                out,
                "the profile's message cell names no ",
                part,
                " part, so a frame cannot state one"
            ),
            Self::CellPartDerived { part } => put_pieces!(
                out,
                "the ",
                part,
                " part of the message cell is derived from the node's address, so a \
                 frame cannot state it"
            ),
            Self::CellValueDoesNotFit { part, value, max } => put_pieces!(
                out,
                "the ",
                part,
                " value ",
                value,
                " does not fit its part of the message cell (largest ",
                max,
                ")"
            ),
        }
    }
}

impl core::fmt::Display for SendError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        show(self, f)
    }
}

/// What one stream keeps.
#[derive(Debug, Clone)]
struct Stream {
    /// The value its next frame carries; `None` once spent.
    next: Option<u64>,
    /// The frame it last built and the CRC register before the counter, when
    /// the cache is on and a frame was built.
    cached: Option<Cached>,
}

#[derive(Debug, Clone)]
struct Cached {
    frame: Vec<u8>,
    register: u64,
}

/// A frame the sender wrote into a buffer the caller holds: how many of its bytes the frame is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Written {
    /// The frame's bytes, from the start of the buffer.
    pub len: usize,
    /// The counter it carries.
    pub counter: u64,
    /// Whether it was built from the stream's cache.
    pub from_cache: bool,
}

/// The parts of the profile's message cell one frame states for itself, in place of the values
/// the sender was made with: `None` keeps the made value. The default states none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CellValues {
    /// The value of the cell's kind part.
    pub kind: Option<u64>,
    /// The value of the cell's result part.
    pub result: Option<u64>,
    /// The value of the cell's sender identity part.
    pub sender: Option<u64>,
}

/// The words of the cell's parts, in the order [`CellValues`] holds them, as a refusal names them.
const CELL_PARTS: [&str; 3] = ["kind", "result", "sender"];

/// A frame the sender built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Protected {
    /// The frame: the payload with the header placed where the profile places
    /// it, in front unless the profile states a `frame.header_offset`.
    pub bytes: Vec<u8>,
    /// The counter it carries.
    pub counter: u64,
    /// Whether it was built from the stream's cache.
    pub from_cache: bool,
}

/// What a sender refuses of its options and of the counter in its values before its header is
/// judged, and what the header is written from: the counter's field, the counter's largest value,
/// and the values with the counter at 0.
fn header_values(
    profile: &Profile,
    values: Values,
    options: &SenderOptions,
) -> Result<(usize, u64, Values), SendError> {
    if options.streams == 0 {
        return Err(SendError::NoStreams);
    }
    let counter_field = profile.counter().field;
    let field = &profile.fields()[counter_field];
    if values.states(&field.name) {
        return Err(SendError::CounterStated {
            field: field.name.clone(),
        });
    }
    let max = field.max_value();
    if options.first_counter > max {
        return Err(SendError::CounterDoesNotFit {
            value: options.first_counter,
            max,
        });
    }
    Ok((counter_field, max, values.whole(&field.name, 0)))
}

/// The sender of one message under one profile.
#[derive(Debug, Clone)]
pub struct StreamSender {
    /// Shared, not copied: a profile does not change once read, and a catalog
    /// hands one to every sender and receiver of its message.
    profile: Arc<Profile>,
    /// The header every frame is stamped from, made when the sender is, up to the header's end:
    /// each field written from the values, the counter, the length and the CRC written again for
    /// each frame, and the message cell for a frame that states its own. The bytes before the
    /// header, when the profile places some there, are each frame's payload's.
    header: Vec<u8>,
    counter_field: usize,
    max: u64,
    rollover: Rollover,
    crc_cache: bool,
    /// How many covered pieces come before the counter in the feeding order:
    /// the part of the CRC the cache keeps.
    prefix: usize,
    streams: Vec<Stream>,
}

impl StreamSender {
    /// A sender of `profile`'s frames whose fixed header values are `values`.
    ///
    /// The values are checked here by building a frame with an empty payload,
    /// so a value missing, of the wrong shape, or that does not fit, and a
    /// derived field with no address, are refused now and not at the first
    /// send.
    pub fn new(
        profile: impl Into<Arc<Profile>>,
        values: Values,
        options: SenderOptions,
    ) -> Result<Self, SendError> {
        Self::with_profile(profile.into(), values, options)
    }

    /// What [`Self::new`] refuses of `values` and `options` under `profile`, judged without
    /// making the sender: a catalog judges every publishing node's sender this way, and links
    /// neither the header writer nor the CRC unless it makes one.
    pub(crate) fn check(
        profile: &Profile,
        values: Values,
        options: &SenderOptions,
    ) -> Result<(), SendError> {
        let (_, _, header_values) = header_values(profile, values, options)?;
        check_template(profile, &header_values).map_err(SendError::Build)
    }

    /// [`Self::new`] for a profile already shared: one body, whichever form
    /// the caller held the profile in.
    fn with_profile(
        profile: Arc<Profile>,
        values: Values,
        options: SenderOptions,
    ) -> Result<Self, SendError> {
        let (counter_field, max, header_values) = header_values(&profile, values, &options)?;
        let header = build_template(&profile, &header_values)
            .map_err(SendError::Build)?
            .bytes;
        let prefix = profile
            .crc()
            .cover
            .iter()
            .position(|&c| c == Cover::Field(counter_field))
            .unwrap_or(profile.crc().cover.len());
        let streams = (0..options.streams)
            .map(|_| Stream {
                next: Some(options.first_counter),
                cached: None,
            })
            .collect();
        Ok(Self {
            profile,
            header,
            counter_field,
            max,
            rollover: options.rollover,
            crc_cache: options.crc_cache,
            prefix,
            streams,
        })
    }

    /// The profile the sender builds under.
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// How many streams it keeps.
    pub fn streams(&self) -> usize {
        self.streams.len()
    }

    fn stream(&self, stream: usize) -> Result<&Stream, SendError> {
        self.streams.get(stream).ok_or(SendError::NoSuchStream {
            stream,
            streams: self.streams.len(),
        })
    }

    /// The value the stream's next frame carries; `None` when it is spent.
    pub fn next(&self, stream: usize) -> Result<Option<u64>, SendError> {
        self.stream(stream).map(|s| s.next)
    }

    /// How many frames the stream may still protect: `None` when it wraps and
    /// so has no end, and `Some(0)` once it is spent. A sender that must not
    /// stop part way through a run of frames asks before it starts.
    pub fn frames_left(&self, stream: usize) -> Result<Option<u64>, SendError> {
        let next = self.stream(stream)?.next;
        Ok(match (next, self.rollover) {
            (None, _) => Some(0),
            (Some(_), Rollover::Wrap) => None,
            (Some(next), Rollover::Refuse) => Some((self.max - next).saturating_add(1)),
        })
    }

    /// Make `value` the one the stream's next frame carries.
    pub fn set(&mut self, stream: usize, value: u64) -> Result<(), SendError> {
        if value > self.max {
            return Err(SendError::CounterDoesNotFit {
                value,
                max: self.max,
            });
        }
        self.stream(stream)?;
        self.streams[stream].next = Some(value);
        Ok(())
    }

    /// The size of the frame that protects a payload of `payload_bytes`.
    pub fn frame_bytes(&self, payload_bytes: usize) -> usize {
        self.profile.header_bytes() + payload_bytes
    }

    /// Protect `payload` on `stream`: the frame, with the stream's counter, and
    /// the counter moved on. A refusal consumes no counter value. [`Self::protect_into`] into a
    /// buffer made here.
    pub fn protect(&mut self, stream: usize, payload: &[u8]) -> Result<Protected, SendError> {
        self.protect_cell(stream, &CellValues::default(), payload)
    }

    /// [`Self::protect`] of a frame that states the parts of the message cell `cell` gives, on
    /// the stream's one counter: [`Self::protect_cell_into`] into a buffer made here.
    pub fn protect_cell(
        &mut self,
        stream: usize,
        cell: &CellValues,
        payload: &[u8],
    ) -> Result<Protected, SendError> {
        let mut bytes = alloc::vec![0u8; self.frame_bytes(payload.len())];
        let written = self.protect_cell_into(stream, cell, payload, &mut bytes)?;
        Ok(Protected {
            bytes,
            counter: written.counter,
            from_cache: written.from_cache,
        })
    }

    /// Protect `payload` on `stream` into `out`, from its start: the frame, with the stream's
    /// counter, and the counter moved on. Nothing is allocated: the header is the one the sender
    /// made when it was made, and a frame the cache keeps is kept in the buffer it was kept in
    /// before. A buffer shorter than the frame is refused, and a refusal of any kind consumes no
    /// counter value.
    pub fn protect_into(
        &mut self,
        stream: usize,
        payload: &[u8],
        out: &mut [u8],
    ) -> Result<Written, SendError> {
        self.protect_cell_into(stream, &CellValues::default(), payload, out)
    }

    /// [`Self::protect_into`] of a frame that states the parts of the message cell `cell` gives,
    /// in place of the values the sender was made with. The frame takes the stream's next counter
    /// value, as every frame of the stream does, whichever cell it carries. A part the profile's
    /// cell does not name, a part derived from the node's address and a value that does not fit
    /// its part or is above its `max` are refused, and consume no counter value.
    ///
    /// Out of line: [`Self::protect_into`], which the transfer sender calls, and the door that
    /// states a cell per frame protect through this one body, and no caller is given a copy of it.
    #[inline(never)]
    pub fn protect_cell_into(
        &mut self,
        stream: usize,
        cell: &CellValues,
        payload: &[u8],
        out: &mut [u8],
    ) -> Result<Written, SendError> {
        let Some(counter) = self.stream(stream)?.next else {
            return Err(SendError::Spent {
                stream,
                max: self.max,
            });
        };
        let cell = self.cell_raw(cell)?;
        let len = self.frame_bytes(payload.len());
        let have = out.len();
        let Some(out) = out.get_mut(..len) else {
            return Err(SendError::Capacity { need: len, have });
        };
        lead_fits(&self.profile, payload.len()).map_err(SendError::Build)?;
        frame_size(&self.profile, len).map_err(SendError::Build)?;
        // A kept frame serves only a frame of the same payload and the same cell: the cell may be
        // covered before the counter, where the kept register holds it.
        let hit = self.streams[stream]
            .cached
            .as_ref()
            .filter(|c| self.holds(&c.frame, payload) && self.carries(&c.frame, cell));
        let from_cache = match hit {
            Some(cached) => {
                out.copy_from_slice(&cached.frame);
                self.finish_cached(out, cached.register, counter);
                true
            }
            None => {
                self.full(stream, counter, cell, payload, out)?;
                false
            }
        };
        self.streams[stream].next = self.after(counter);
        Ok(Written {
            len,
            counter,
            from_cache,
        })
    }

    /// The frame for `payload` with `counter` by the full computation, written into `out` (the
    /// frame's length) and kept in the stream's cache when the cache is on. The same frame
    /// [`crate::e2e_frame::build`] makes: every field but the counter, the length and the CRC is the
    /// header's.
    fn full(
        &mut self,
        stream: usize,
        counter: u64,
        cell: Option<(usize, u64)>,
        payload: &[u8],
        out: &mut [u8],
    ) -> Result<(), SendError> {
        let fields = self.profile.fields();
        let length_field = &fields[self.profile.length().field];
        let length = self.profile.length_for(payload.len());
        if length > length_field.max_value() {
            return Err(SendError::Build(BuildError::PayloadTooLong {
                payload_bytes: payload.len(),
                length,
                field: length_field.name.clone(),
                field_bytes: length_field.bytes,
                max: length_field.max_value(),
            }));
        }
        let (lead, body) = (self.profile.header_offset(), self.header.len());
        out[..lead].copy_from_slice(&payload[..lead]);
        out[lead..body].copy_from_slice(&self.header[lead..]);
        out[body..].copy_from_slice(&payload[lead..]);
        let write = |out: &mut [u8], index: usize, raw: u64| {
            let field = &fields[index];
            write_be(&mut out[field.offset..field.offset + field.bytes], raw);
        };
        write(out, self.profile.length().field, length ^ length_field.xor);
        if let Some((index, raw)) = cell {
            write(out, index, raw);
        }
        let counter_field = &fields[self.counter_field];
        write(out, self.counter_field, counter ^ counter_field.xor);
        // As `build` writes it: the CRC field holds its `xor` while the CRC is computed.
        let crc_at = self.profile.crc().field;
        write(out, crc_at, fields[crc_at].xor);
        let crc = crc_over(&self.profile, out);
        write(out, crc_at, crc);
        if self.crc_cache {
            let mut digest = Digest::start(&self.profile.crc().engine);
            for &item in &self.profile.crc().cover[..self.prefix] {
                feed(&self.profile, &mut digest, item, out);
            }
            let register = digest.register();
            let kept = &mut self.streams[stream].cached;
            if let Some(cached) = kept {
                // The buffer the stream kept is written again, so a payload of the size it held
                // before takes no allocation.
                cached.frame.clear();
                cached.frame.extend_from_slice(out);
                cached.register = register;
            } else {
                *kept = Some(Cached {
                    frame: out.to_vec(),
                    register,
                });
            }
        }
        Ok(())
    }

    /// The kept frame, already in `out`, with `counter` written in and its CRC: the kept register
    /// fed the covered pieces from the counter on.
    fn finish_cached(&self, out: &mut [u8], register: u64, counter: u64) {
        let fields = self.profile.fields();
        let field = &fields[self.counter_field];
        write_be(
            &mut out[field.offset..field.offset + field.bytes],
            counter ^ field.xor,
        );
        let crc = self.profile.crc();
        let mut digest = Digest::resume(&crc.engine, register);
        for &item in &crc.cover[self.prefix..] {
            feed(&self.profile, &mut digest, item, out);
        }
        let value = digest.finish();
        let crc_field = &fields[crc.field];
        write_be(
            &mut out[crc_field.offset..crc_field.offset + crc_field.bytes],
            value,
        );
    }

    /// The message cell this frame carries, as its field index and its integer on the wire: the
    /// made header's, with each part `cell` states written in; `None` when the profile names no
    /// cell. Refused for a part the cell does not name or derives, and a value that does not fit.
    fn cell_raw(&self, cell: &CellValues) -> Result<Option<(usize, u64)>, SendError> {
        let given = [cell.kind, cell.result, cell.sender];
        let Some(spec) = self.profile.cell() else {
            return match CELL_PARTS.into_iter().zip(given).find(|(_, v)| v.is_some()) {
                Some((part, _)) => Err(SendError::NoCellPart { part }),
                None => Ok(None),
            };
        };
        let field = &self.profile.fields()[spec.field];
        let mut logical =
            read_be(&self.header[field.offset..field.offset + field.bytes]) ^ field.xor;
        let named = [spec.kind, spec.result, spec.sender];
        for ((part, value), at) in CELL_PARTS.into_iter().zip(given).zip(named) {
            let Some(value) = value else {
                continue;
            };
            let Some(at) = at else {
                return Err(SendError::NoCellPart { part });
            };
            let rule = &field.parts[at];
            if rule.derive.is_some() {
                return Err(SendError::CellPartDerived { part });
            }
            let max = rule.largest();
            if value > max {
                return Err(SendError::CellValueDoesNotFit { part, value, max });
            }
            logical = (logical & !(rule.max_value() << rule.lsb)) | (value << rule.lsb);
        }
        Ok(Some((spec.field, logical ^ field.xor)))
    }

    /// Whether `frame`, a frame the stream kept, carries `payload`: the bytes before the header
    /// and the ones after it.
    fn holds(&self, frame: &[u8], payload: &[u8]) -> bool {
        let (lead, body) = (self.profile.header_offset(), self.header.len());
        frame.len() - body + lead == payload.len()
            && frame[..lead] == payload[..lead]
            && frame[body..] == payload[lead..]
    }

    /// Whether `frame`, a frame the stream kept, carries the message cell `cell` gives.
    fn carries(&self, frame: &[u8], cell: Option<(usize, u64)>) -> bool {
        cell.is_none_or(|(index, raw)| {
            let field = &self.profile.fields()[index];
            read_be(&frame[field.offset..field.offset + field.bytes]) == raw
        })
    }

    /// The value after `sent`, which a frame has just carried: the next one below the field's
    /// largest, and past it 0 under [`Rollover::Wrap`] or none under [`Rollover::Refuse`]. The
    /// rule is the generated `counter_after`, which the segment sender shares; 0 is where the
    /// receiving judge's step ring starts, so the largest value then 0 is a step of one there.
    fn after(&self, sent: u64) -> Option<u64> {
        crate::sending_counter::counter_after(sent, self.max, self.rollover == Rollover::Wrap, 0)
    }
}

/// The refusal text of a sender that was not made, beginning with what was
/// refused, for a door that reports it as a string.
pub fn describe(error: &SendError) -> String {
    match error {
        SendError::Build(e) => sentence!["values: ", e],
        stated @ SendError::CounterStated { .. } => sentence!["values: ", stated],
        other => sentence![other],
    }
}
