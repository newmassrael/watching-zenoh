// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The verdict an end-to-end receiving judge gives one frame, as a value.
//!
//! The judge is the application frame's (`wz-app-frame`'s `e2e_receiver`, which names these types
//! at its own paths); the value lies here, below it, so a session's record of a received sample
//! can carry the verdict its judge gave (`crate::sink::SampleRef::verdict`, the `sample-verdict`
//! feature) by its own type, to every subscriber the sample is handed to; and why the same judge
//! refused to protect a put the session makes.

/// What a frame was judged to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Intact, and the next frame of its stream.
    Ok,
    /// Intact, and the first of its stream: the baseline.
    First,
    /// Intact, and the same counter again.
    Repeated,
    /// Intact, and a step above the largest gap.
    OutOfRange,
    /// Intact, and a repetition or a step out of range, under a profile that
    /// reports the two as one.
    CounterError,
    /// Not intact: see [`Verdict::failed`].
    Integrity,
    /// Intact or not, of a sender no slot holds, so judged in no stream.
    Unslotted,
    /// No frame: a cycle in which the stream received nothing (the receiver's
    /// `no_data`). It moves nothing; [`Verdict::timeout`] says whether the
    /// silence exceeds the limit.
    NoNewData,
}

/// Why a frame of a sender was judged in no slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unslotted {
    /// The bound list does not name the sender.
    NotListed,
    /// Every slot is taken by another sender.
    Full,
}

/// The verdict on one frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// What the frame was judged to be.
    pub status: Status,
    /// The integrity checks it failed, as `FAILED_*` bits; 0 when intact.
    pub failed: u8,
    /// Why it was judged in no slot, for [`Status::Unslotted`].
    pub unslotted: Option<Unslotted>,
    /// The stream it was judged in; `None` when it was judged in none.
    pub stream: Option<usize>,
    /// The counter it carries; `None` for a frame shorter than the header.
    pub counter: Option<u64>,
    /// The step from the stream's baseline, for an intact frame judged from one.
    pub step: Option<u64>,
    /// The kind, result and sender identity of its message cell, when the
    /// profile names them and the frame has a header.
    pub kind: Option<u64>,
    /// See [`Verdict::kind`].
    pub result: Option<u64>,
    /// See [`Verdict::kind`].
    pub sender: Option<u64>,
    /// The stream is silent past the profile's timeout once the frame is judged
    /// (the judge's): false for the frame that ends a silence, however long it
    /// was, for a frame judged in no stream, and always under a profile that
    /// states no timeout (`timeout_ms` 0).
    pub timeout: bool,
    /// The silence before the frame, when the stream has an instant to measure
    /// it from.
    pub silence_ms: Option<u64>,
    /// Where the payload after the header starts in the frame. The bytes before
    /// the header, when the profile places it after an offset, are payload too
    /// and lie at the frame's start (the frame's reader joins the two).
    pub payload_offset: usize,
    /// How long the payload after the header is.
    pub payload_bytes: usize,
}

/// Why a session's judge refused to protect a put (`crate::sink::SampleJudge::protect`):
/// nothing was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtectRefused {
    /// The frame was refused: a payload its message's profile does not admit, or a stream whose
    /// counter is spent and does not wrap. No counter value was consumed.
    Frame,
    /// A put on the message from inside the delivery of a put on the same message, on the same
    /// thread: the frame of that put is still being sent from the room this one would be
    /// written in.
    Reentered,
}
