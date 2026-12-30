// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The RECEIVING judge of end-to-end protected frames, as state: one judge per
//! stream, the rules the profile states, and a verdict beside every frame.
//!
//! [`crate::e2e_judge::Judge`] is one stream's counter and silence. A receiver
//! of a message keeps several: one per instance of the message, or one per
//! sender of it. This type keeps them, in storage sized once when it is made,
//! and is sans-I/O: the input is a stream, the frame's bytes and the instant
//! it arrived; the output is a [`Verdict`]. Nothing is dropped here: the
//! payload is always reported beside the verdict, and whether a sample whose
//! verdict is not [`Status::Ok`] reaches the application is the caller's
//! policy, not a side effect of the judgement.
//!
//! # One frame, in order
//!
//! 1. The frame is opened under the profile. A frame that ends before its
//!    header does fails integrity as [`FAILED_SHORT`], with an empty payload.
//! 2. **Integrity.** The CRC, then the rules of the profile's `judge` object:
//!    the identifier field must equal the expected one in the bits it owns
//!    ([`FAILED_IDENT`]), each field or part `judge.expect` lists must equal
//!    the expected one ([`FAILED_FIELD`]), the frame's size must lie in the
//!    profile's `frame` bounds ([`FAILED_SIZE`]) and, when the profile says so,
//!    the length field must agree with the frame ([`FAILED_LENGTH`]). A frame that fails any of them
//!    is [`Status::Integrity`] and moves no state of the stream it is judged in.
//! 3. **The stream.** Under [`Keying::Indexed`] it is the caller's index. Under
//!    [`Keying::Senders`] it is the slot of the sender identity the frame's
//!    message cell carries: the slot that holds it, even for a frame that is
//!    not intact; otherwise, in arrival order, a free slot, taken only by an
//!    intact frame. An intact frame of a sender no slot holds is
//!    [`Status::Unslotted`] and is counted: a sender a bound list does not name,
//!    or one more sender than the slots. A frame that is not intact and whose
//!    sender holds no slot is [`Status::Integrity`] with no stream: the number
//!    it carries may be the part that is damaged, so it accuses no sender.
//! 4. **The counter**, in that stream's judge: the first intact frame is
//!    [`Status::First`], the baseline; then the step, reported as the profile's
//!    `counter_errors` rule says. A stream given a baseline before its first
//!    frame, by the profile's `counter.baseline` or by
//!    [`Receiver::preset_counter`], judges its first frame as a step from it
//!    too, so it is never `First`. A counter the profile does not judge
//!    (`counter.judge` false) is reported and kept, and every intact frame is
//!    [`Status::Ok`], the first one and the same counter again included.
//!
//! # Expected values stated per frame
//!
//! A caller whose check of each frame is told what the frame's message cell
//! must carry (the kind, the result or the peer it waits for an answer from)
//! hands those parts to `Receiver::receive_expecting`: each takes the place of
//! the receiver's expected value for that frame alone, in the field of
//! `judge.expect` that judges it. The identifier and the length are judged as
//! the receiver was made, and a part no listed field judges is refused. It is
//! wz's own and behind `e2e-cell-expect`.
//!
//! # A cycle with no frame
//!
//! A caller that judges on a cycle of its own, and has no frame for a stream in
//! one, asks [`Receiver::no_data`]: [`Status::NoNewData`], with the stream's
//! timeout judged at that instant, and no state moved. It is not a frame, so
//! it is not an integrity error, as an empty frame would be.
//!
//! # Storage
//!
//! The streams are allocated once, by [`Receiver::new`], at the count the caller
//! gives, and never grow. A fixed-memory image will take them from the static
//! tables a generator writes from the deployment's catalogue.

use alloc::vec::Vec;
use core::ffi::CStr;

use wz_session_core::bounded::{heap_rows, CapacityFull};
use wz_session_core::kept::Shared;
use wz_session_core::put_pieces;
use wz_session_core::text_out::{show, PieceOut, Pieces};

use crate::e2e_frame::{open_view, BuildError, OpenedView, Values};
use crate::e2e_judge::{CounterReason, CounterWidthError, Judge, JudgeConfig, Judgment};
use crate::e2e_profile::{CounterErrors, ExpectedField, Profile};

/// The CRC did not match.
pub const FAILED_CRC: u8 = 1;
/// The identifier field is not the expected one.
pub const FAILED_IDENT: u8 = 2;
/// The length field does not agree with the frame.
pub const FAILED_LENGTH: u8 = 4;
/// The frame ends before its header does.
pub const FAILED_SHORT: u8 = 8;
/// A field or part the profile's `judge.expect` lists is not the expected one.
pub const FAILED_FIELD: u8 = 16;
/// The frame's size lies outside the profile's `frame` bounds.
pub const FAILED_SIZE: u8 = 32;

pub use wz_session_core::frame_verdict::{Status, Unslotted, Verdict};

/// How a receiver's streams are chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Keying {
    /// The caller names the stream of every frame, `0..streams`: one per
    /// message, or per instance of it.
    Indexed {
        /// How many streams.
        streams: usize,
    },
    /// One stream per sender, chosen by the sender identity of the profile's
    /// message cell, in at most `slots` slots.
    Senders {
        /// How many slots.
        slots: usize,
        /// The senders the slots are bound to, in slot order; `None` for slots
        /// taken in arrival order.
        bound: Option<Vec<u64>>,
    },
}

/// Why a receiver was not made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewError {
    /// The expected values do not give the identifier field the profile judges,
    /// or a field or part its `judge.expect` lists.
    Expected(BuildError),
    /// A receiver of no stream or no slot.
    NoStreams,
    /// The `max_gap` given is 0 or above what the profile allows.
    MaxGap {
        /// The value given.
        given: u64,
        /// The largest the profile allows.
        limit: u64,
    },
    /// Sender keying under a profile whose message cell names no sender.
    NoSenderInCell,
    /// More slots than the build allows.
    TooManySlots {
        /// The slots asked for.
        slots: usize,
        /// The most the build allows.
        limit: usize,
    },
    /// A bound list that does not fit the slots, or names a sender twice, or
    /// names one the cell's sender part cannot hold.
    BadBoundList,
    /// A `max_gap` given for a profile whose counter is not judged.
    GapOfUnjudgedCounter {
        /// The value given.
        given: u64,
    },
}

impl<T> From<CapacityFull<T>> for NewError {
    fn from(full: CapacityFull<T>) -> Self {
        Self::Expected(full.into())
    }
}

impl NewError {
    /// Whether it is the heap's refusal, which says nothing of what the receiver was asked for.
    pub fn is_no_room(&self) -> bool {
        matches!(self, Self::Expected(why) if why.is_no_room())
    }

    /// The rule that refuses, in words of the program's image: no value of the call is in it, so a
    /// door tells it and takes no memory for it.
    pub fn sentence(&self) -> &'static CStr {
        match self {
            Self::Expected(why) => why.sentence(),
            Self::NoStreams => c"a receiver keeps at least one stream",
            Self::MaxGap { .. } => c"max_gap is outside what the profile allows",
            Self::NoSenderInCell => c"the profile's message cell names no sender to key by",
            Self::TooManySlots { .. } => c"more sender slots than the build allows",
            Self::BadBoundList => c"the senders do not fit the slots, each once",
            Self::GapOfUnjudgedCounter { .. } => {
                c"max_gap is given, and the profile's counter is not judged"
            }
        }
    }
}

wz_session_core::nested_pieces!(NewError);

impl Pieces for NewError {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::Expected(e) => put_pieces!(out, "expected: ", e),
            Self::NoStreams => out.put("a receiver keeps at least one stream"),
            Self::MaxGap { given, limit } => put_pieces!(
                out,
                "max_gap is 1 to ",
                limit,
                " under this profile, this one is ",
                given
            ),
            Self::NoSenderInCell => {
                out.put("keying by sender needs the profile's `cell` to name a `sender` part")
            }
            Self::TooManySlots { slots, limit } => put_pieces!(
                out,
                slots,
                " sender slots asked for, and the build allows at most ",
                limit
            ),
            Self::BadBoundList => out.put(
                "the bound list must name at most one sender per slot, each once, each a value \
                 the cell's sender part holds",
            ),
            Self::GapOfUnjudgedCounter { given } => put_pieces!(
                out,
                "max_gap ",
                given,
                " is given, and the profile's counter is not judged"
            ),
        }
    }
}

impl core::fmt::Display for NewError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        show(self, f)
    }
}

/// Why a frame was not judged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceiveError {
    /// A stream the receiver does not have.
    NoSuchStream {
        /// The stream given.
        stream: usize,
        /// How many the receiver has (1 under sender keying, whose stream the
        /// receiver chooses).
        streams: usize,
    },
    /// The counter did not fit the judge's width: a frame of another profile.
    Counter(CounterWidthError),
    /// A part of the message cell stated as expected that the receiver cannot take.
    #[cfg(feature = "e2e-cell-expect")]
    Cell(CellRefused),
}

wz_session_core::nested_pieces!(ReceiveError);

impl Pieces for ReceiveError {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::NoSuchStream { stream, streams } => put_pieces!(
                out,
                "stream ",
                stream,
                " is not one of the receiver's ",
                streams,
                " streams"
            ),
            Self::Counter(e) => put_pieces!(out, e),
            #[cfg(feature = "e2e-cell-expect")]
            Self::Cell(e) => put_pieces!(out, e),
        }
    }
}

impl core::fmt::Display for ReceiveError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        show(self, f)
    }
}

/// How many frames were judged in no slot, by reason. Each saturates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Intact frames of a sender the bound list does not name.
    pub not_listed: u64,
    /// Intact frames of a sender for whom no slot was free.
    pub full: u64,
}

#[derive(Debug, Clone)]
struct Stream {
    judge: Judge,
    /// The sender that holds the slot, under sender keying.
    sender: Option<u64>,
    /// The CRC of the frame that became the baseline, which the replay admission compares a
    /// reply carrying the baseline's counter with (`crate::replay_admission`); `None` while the
    /// baseline is one no frame brought (none, or a preset one).
    #[cfg(feature = "replay")]
    baseline_crc: Option<u64>,
}

/// A field the profile's `judge.expect` lists, or its identifier, as the receiver judges it:
/// the bits of its logical value judged and the value they must hold.
#[derive(Debug, Clone, Copy)]
struct ExpectedBits {
    field: usize,
    mask: u64,
    value: u64,
}

/// The parts of the message cell a frame is expected to carry in place of the receiver's own
/// expected values (`Receiver::receive_expecting`, `e2e-cell-expect`): the bits they clear in
/// the field `expected_fields[entry]` judges, and the value they put there. A profile lists a
/// field in `judge.expect` once, so every part of the cell is judged by one entry. Without the
/// feature it holds nothing: every frame is judged as the receiver was made.
#[derive(Debug, Clone, Copy)]
struct Expecting {
    #[cfg(feature = "e2e-cell-expect")]
    entry: usize,
    #[cfg(feature = "e2e-cell-expect")]
    clear: u64,
    #[cfg(feature = "e2e-cell-expect")]
    value: u64,
}

impl Expecting {
    /// The receiver's own expected values, no part in their place.
    const MADE: Self = Self {
        #[cfg(feature = "e2e-cell-expect")]
        entry: usize::MAX,
        #[cfg(feature = "e2e-cell-expect")]
        clear: 0,
        #[cfg(feature = "e2e-cell-expect")]
        value: 0,
    };

    /// What the entry `entry` of `judge.expect`, whose bits the receiver was made to expect
    /// are `made`, must carry in this frame.
    #[inline]
    fn want(&self, entry: usize, made: u64) -> u64 {
        #[cfg(feature = "e2e-cell-expect")]
        if entry == self.entry {
            return (made & !self.clear) | self.value;
        }
        let _ = entry;
        made
    }
}

/// The parts of the message cell a caller states expected of one frame
/// ([`Receiver::receive_expecting`]), wz's own and behind `e2e-cell-expect`: without it a
/// frame is judged as the receiver was made, and none of this is linked.
#[cfg(feature = "e2e-cell-expect")]
mod cell_expect {
    use wz_session_core::put_pieces;
    use wz_session_core::text_out::{show, PieceOut, Pieces};

    use super::{Expecting, ReceiveError, Receiver, Verdict};
    use crate::e2e_profile::Field;
    use crate::e2e_stream_sender::CellValues;

    /// Why a part of the message cell stated as expected for one frame was refused.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum CellRefused {
        /// The profile's message cell names no such part, or the profile names no
        /// cell.
        NoPart {
            /// `kind`, `result` or `sender`.
            part: &'static str,
        },
        /// The part is derived from the node's address, which gives its expected
        /// value.
        Derived {
            /// `kind`, `result` or `sender`.
            part: &'static str,
        },
        /// No field of the profile's `judge.expect` judges the part.
        NotJudged {
            /// `kind`, `result` or `sender`.
            part: &'static str,
        },
        /// The value does not fit the part, or is above its `max`.
        DoesNotFit {
            /// `kind`, `result` or `sender`.
            part: &'static str,
            /// The value given.
            value: u64,
            /// The largest value a node states in the part.
            max: u64,
        },
    }

    wz_session_core::nested_pieces!(CellRefused);

    impl Pieces for CellRefused {
        fn put_to(&self, out: &mut dyn PieceOut) {
            match self {
                Self::NoPart { part } => put_pieces!(
                    out,
                    "the profile's message cell names no ",
                    part,
                    " part, so no value of one is expected"
                ),
                Self::Derived { part } => put_pieces!(
                    out,
                    "the ",
                    part,
                    " part of the message cell is derived from the node's address, which gives \
                     the value expected of it"
                ),
                Self::NotJudged { part } => put_pieces!(
                    out,
                    "no field of the profile's judge.expect judges the ",
                    part,
                    " part of the message cell"
                ),
                Self::DoesNotFit { part, value, max } => put_pieces!(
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

    impl core::fmt::Display for CellRefused {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            show(self, f)
        }
    }

    /// The names of the cell's parts, in the order [`CellValues`] holds them, as a refusal names
    /// them.
    const CELL_PARTS: [&str; 3] = ["kind", "result", "sender"];

    /// Where one part of the message cell lies in the field `judge.expect` judges, for a frame that
    /// states the part expected ([`Receiver::receive_expecting`]): one row, the same for each part,
    /// so the parts a frame states are one walk.
    #[derive(Debug, Clone, Copy)]
    struct CellPlace {
        /// Why no value of the part can be expected, when none can.
        refused: Option<NoPlace>,
        /// The part's bits in the field's logical value.
        clear: u64,
        /// The part's lowest bit.
        lsb: u8,
        /// The most a node states in the part.
        largest: u64,
    }

    /// Why a part of the message cell takes no expected value.
    #[derive(Debug, Clone, Copy)]
    enum NoPlace {
        /// The cell names no such part.
        Unnamed,
        /// The part is derived from the node's address.
        Derived,
        /// The entry of `judge.expect` for the cell's field does not judge the part's bits.
        NotJudged,
    }

    impl CellPlace {
        /// A part the profile's cell does not name.
        const UNNAMED: Self = Self {
            refused: Some(NoPlace::Unnamed),
            clear: 0,
            lsb: 0,
            largest: 0,
        };
    }

    /// The row of the part `at` of the cell's `field`, whose judged bits are `mask`.
    // Out of line: one body for the three parts, not one copy for each.
    #[inline(never)]
    fn cell_place(field: &Field, mask: u64, at: Option<usize>) -> CellPlace {
        let Some(part) = at.and_then(|at| field.parts.get(at)) else {
            return CellPlace::UNNAMED;
        };
        let clear = part.max_value() << part.lsb;
        let refused = if part.derive.is_some() {
            Some(NoPlace::Derived)
        } else if mask & clear != clear {
            Some(NoPlace::NotJudged)
        } else {
            None
        };
        CellPlace {
            refused,
            clear,
            lsb: part.lsb,
            largest: part.largest(),
        }
    }

    impl Receiver {
        /// [`Self::receive`] with each part of the message cell `expected` states expected of this
        /// frame in place of the receiver's expected value: a caller whose check of each frame is
        /// told the kind, the result or the peer it waits for, on one stream for every answer. A
        /// stated part replaces its bits in the field of `judge.expect` that judges it, for this
        /// frame alone; the identifier, the length and every other listed field or part are judged
        /// as the receiver was made.
        ///
        /// Fails, and moves nothing, for a stream the receiver does not have, and for a stated
        /// part the profile's cell does not name, one it derives from the node's address, one no
        /// field of `judge.expect` judges, or a value above the most a node states in the part.
        pub fn receive_expecting(
            &mut self,
            stream: usize,
            expected: &CellValues,
            frame: &[u8],
            now_ms: u64,
        ) -> Result<Verdict, ReceiveError> {
            let stated = self.expecting(expected).map_err(ReceiveError::Cell)?;
            self.judge_frame(stream, &stated, frame, now_ms)
        }

        /// What the parts `expected` states put in place of the receiver's expected values, or why
        /// one of them cannot be.
        // Out of line: one walk of the cell's rows, not a copy of it for each part in each caller.
        #[inline(never)]
        fn expecting(&self, expected: &CellValues) -> Result<Expecting, CellRefused> {
            let cell = self.profile.cell();
            let field = cell.and_then(|cell| self.profile.fields().get(cell.field));
            let named = cell.map_or([None; 3], |cell| [cell.kind, cell.result, cell.sender]);
            // A profile lists a field in `judge.expect` once, so one entry judges every part of the
            // cell.
            let entry = cell.and_then(|cell| {
                self.expected_fields
                    .iter()
                    .position(|judged| judged.field == cell.field)
            });
            let mask = entry.map_or(0, |entry| self.expected_fields[entry].mask);
            let given = [expected.kind, expected.result, expected.sender];
            let mut stated = Expecting {
                entry: entry.unwrap_or(Expecting::MADE.entry),
                ..Expecting::MADE
            };
            // The stated parts as bits, walked by a loop as long as the data: a walk of a length
            // the compiler sees would be unrolled into one copy of its body for each part.
            let mut stating = given.iter().enumerate().fold(0u8, |bits, (at, value)| {
                bits | (u8::from(value.is_some()) << at)
            });
            while stating != 0 {
                let at = stating.trailing_zeros() as usize;
                stating &= stating - 1;
                let (Some(&part), Some(&Some(value)), Some(&named)) =
                    (CELL_PARTS.get(at), given.get(at), named.get(at))
                else {
                    continue;
                };
                let place =
                    field.map_or(CellPlace::UNNAMED, |field| cell_place(field, mask, named));
                match place.refused {
                    Some(NoPlace::Unnamed) => return Err(CellRefused::NoPart { part }),
                    Some(NoPlace::Derived) => return Err(CellRefused::Derived { part }),
                    Some(NoPlace::NotJudged) => return Err(CellRefused::NotJudged { part }),
                    None if value > place.largest => {
                        return Err(CellRefused::DoesNotFit {
                            part,
                            value,
                            max: place.largest,
                        })
                    }
                    None => {}
                }
                stated.clear |= place.clear;
                stated.value |= value << place.lsb;
            }
            Ok(stated)
        }
    }
}

#[cfg(feature = "e2e-cell-expect")]
pub use cell_expect::CellRefused;

/// The streams a receiver keeps, as its keying asks and its build allows.
enum Table {
    /// Streams the caller names by index.
    Indexed(usize),
    /// Slots senders take in arrival order.
    Free(usize),
    /// One slot per listed sender identity, in the list's order.
    Bound(Vec<u64>),
}

/// What a receiver is made from, read and refused before any judge is built.
struct Plan {
    expected_ident: Option<ExpectedBits>,
    expected_fields: Vec<ExpectedBits>,
    /// The `max_gap` given in place of the profile's, within its limit.
    max_gap: Option<u64>,
    table: Table,
}

/// Read what a receiver of `profile` expects and keeps, refused in the order [`Receiver::new`]
/// refuses: the identifier, the listed fields, the `max_gap`, then the keying.
// Out of line: a receiver made and one only judged are read by one body.
#[inline(never)]
fn plan(
    profile: &Profile,
    expected: &Values,
    keying: Keying,
    max_gap: Option<u64>,
    slot_limit: usize,
) -> Result<Plan, NewError> {
    let expected_ident = match profile.rules().ident {
        Some(field) => {
            let whole = ExpectedField {
                field,
                parts: Vec::new(),
            };
            Some(expected_bits(profile, &whole, expected)?)
        }
        None => None,
    };
    let mut expected_fields = heap_rows(profile.expected_fields().len())?;
    for judged in profile.expected_fields() {
        expected_fields.push(expected_bits(profile, judged, expected)?);
    }
    let limit = profile.max_gap_limit();
    if let Some(given) = max_gap {
        if !profile.counter().judged {
            return Err(NewError::GapOfUnjudgedCounter { given });
        }
        if given == 0 || given > limit {
            return Err(NewError::MaxGap { given, limit });
        }
    }
    let table = match keying {
        Keying::Indexed { streams } => {
            if streams == 0 {
                return Err(NewError::NoStreams);
            }
            Table::Indexed(streams)
        }
        Keying::Senders { slots, bound } => {
            if slots == 0 {
                return Err(NewError::NoStreams);
            }
            if slots > slot_limit {
                return Err(NewError::TooManySlots {
                    slots,
                    limit: slot_limit,
                });
            }
            let sender = profile.cell().and_then(|cell| {
                let part = cell.sender?;
                profile.fields().get(cell.field)?.parts.get(part)
            });
            let Some(sender) = sender else {
                return Err(NewError::NoSenderInCell);
            };
            let largest = sender.largest();
            match bound {
                Some(list) => {
                    let fits = !list.is_empty() && list.len() <= slots;
                    let each_once = list
                        .iter()
                        .enumerate()
                        .all(|(i, identity)| !list[..i].contains(identity));
                    if !fits || !each_once || list.iter().any(|&identity| identity > largest) {
                        return Err(NewError::BadBoundList);
                    }
                    Table::Bound(list)
                }
                None => Table::Free(slots),
            }
        }
    };
    Ok(Plan {
        expected_ident,
        expected_fields,
        max_gap,
        table,
    })
}

/// The bytes a receiver keeps for each of its sender slots: the slot's judge and the sender it is
/// bound to. A report of memory counts it for each slot `E2E_SENDER_SLOTS` lends a receiver.
pub const SLOT_BYTES: usize = core::mem::size_of::<Stream>();

/// The receiving judge of one message.
#[derive(Debug, Clone)]
pub struct Receiver {
    /// Shared, not copied, as a sender's is.
    profile: Shared<Profile>,
    /// The bits the identifier field owns and the logical value they must carry, when it is
    /// judged.
    expected_ident: Option<ExpectedBits>,
    /// The fields and parts `judge.expect` lists, in its order.
    expected_fields: Vec<ExpectedBits>,
    /// Whether the slots are bound by a list (else taken in arrival order).
    bound: bool,
    by_sender: bool,
    streams: Vec<Stream>,
    counts: Counts,
}

impl Receiver {
    /// A receiver of `profile`'s frames.
    ///
    /// `expected` gives the identifier field the profile's `judge.ident` names,
    /// as a sender's values give it (a split field by its parts, a derived one
    /// from `@address`); other fields it states are not read, so a node may
    /// hand both ends the same values text. `max_gap` replaces the profile's
    /// own, up to its `max_gap_ceiling`. `slot_limit` is the most sender slots
    /// the build allows.
    pub fn new(
        profile: Profile,
        expected: &Values,
        keying: Keying,
        max_gap: Option<u64>,
        slot_limit: usize,
    ) -> Result<Self, NewError> {
        let profile = Shared::try_boxed(profile).map_err(CapacityFull)?;
        Self::sharing(profile, expected, keying, max_gap, slot_limit)
    }

    /// [`Self::new`] for a profile already shared, which the receiver holds beside its other
    /// holders.
    pub fn sharing(
        profile: Shared<Profile>,
        expected: &Values,
        keying: Keying,
        max_gap: Option<u64>,
        slot_limit: usize,
    ) -> Result<Self, NewError> {
        let plan = plan(&profile, expected, keying, max_gap, slot_limit)?;
        let config = match plan.max_gap {
            None => profile.judge_config(),
            Some(max_gap) => JudgeConfig {
                max_gap,
                ..profile.judge_config()
            },
        };
        // One walk for every keying, so the judge each stream is made with is built by one body
        // rather than one copy for each keying.
        let (slots, bound_list, by_sender): (usize, &[u64], bool) = match &plan.table {
            Table::Indexed(streams) => (*streams, &[], false),
            Table::Free(slots) => (*slots, &[], true),
            Table::Bound(list) => (list.len(), list.as_slice(), true),
        };
        let bound = matches!(plan.table, Table::Bound(_));
        let mut streams: Vec<Stream> = heap_rows(slots)?;
        for slot in 0..slots {
            streams.push(Stream {
                judge: Judge::for_profile_with(&profile, config),
                sender: bound_list.get(slot).copied(),
                #[cfg(feature = "replay")]
                baseline_crc: None,
            });
        }
        Ok(Self {
            profile,
            expected_ident: plan.expected_ident,
            expected_fields: plan.expected_fields,
            bound,
            by_sender,
            streams,
            counts: Counts::default(),
        })
    }

    /// What [`Self::new`] refuses, judged without making the receiver: a catalog judges every
    /// subscribing node's receiver this way, and builds no judge.
    pub(crate) fn check(
        profile: &Profile,
        expected: &Values,
        keying: Keying,
        max_gap: Option<u64>,
        slot_limit: usize,
    ) -> Result<(), NewError> {
        plan(profile, expected, keying, max_gap, slot_limit).map(|_| ())
    }

    /// The profile the receiver judges under.
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// How many streams (or slots) it keeps.
    pub fn streams(&self) -> usize {
        self.streams.len()
    }

    /// Whether it chooses each frame's stream by the sender identity
    /// ([`Keying::Senders`]) rather than taking the caller's.
    pub fn keyed_by_sender(&self) -> bool {
        self.by_sender
    }

    /// The sender that holds a slot, under sender keying; `None` for a free
    /// slot, a slot the receiver does not have, or indexed keying.
    pub fn slot_sender(&self, slot: usize) -> Option<u64> {
        self.streams.get(slot).and_then(|s| s.sender)
    }

    /// The frames judged in no slot so far.
    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// Where `frame`, arriving on `stream`, would be judged and the baseline it would be judged
    /// against, read without judging it; `None` when it is not intact, would be judged in no
    /// stream that holds a baseline, or names a stream the receiver does not have.
    #[cfg(feature = "replay")]
    pub(crate) fn standing(
        &self,
        stream: usize,
        frame: &[u8],
    ) -> Option<crate::replay_admission::Standing> {
        let addressable = if self.by_sender {
            1
        } else {
            self.streams.len()
        };
        if stream >= addressable {
            return None;
        }
        let opened = open_view(&self.profile, frame).ok()?;
        if self.integrity(&opened, &Expecting::MADE) != 0 {
            return None;
        }
        let slot = if self.by_sender {
            let (_, _, sender) = self.cell_values(&opened);
            let sender = sender?;
            self.streams
                .iter()
                .position(|held| held.sender == Some(sender))?
        } else {
            stream
        };
        let held = self.streams.get(slot)?;
        // A preset baseline is no frame of the publisher's, so nothing it sent can be stale
        // against it or its duplicate.
        held.baseline_crc?;
        let baseline = held.judge.baseline()?;
        let bits = held.judge.config().counter_bytes * 8;
        Some(crate::replay_admission::Standing {
            counter: opened.counter(&self.profile),
            crc: opened.crc_found,
            baseline,
            baseline_crc: held.baseline_crc,
            // A counter field is 1 to 8 bytes, so its width fits a byte.
            mask: crate::e2e_crc::width_mask(bits as u8),
        })
    }

    /// Hold `counter` as the last counter `stream` accepted, so its next intact
    /// frame is judged as a step from it rather than becoming the baseline
    /// unjudged; it replaces any baseline the stream holds, and moves no
    /// instant. Under sender keying `stream` is a slot, `0..streams()`,
    /// whichever sender holds it or takes it later.
    ///
    /// Fails, and changes nothing, for a stream the receiver does not have or a
    /// counter the profile's counter field cannot hold.
    pub fn preset_counter(&mut self, stream: usize, counter: u64) -> Result<(), ReceiveError> {
        let streams = self.streams.len();
        let Some(held) = self.streams.get_mut(stream) else {
            return Err(ReceiveError::NoSuchStream { stream, streams });
        };
        held.judge.preset(counter).map_err(ReceiveError::Counter)?;
        #[cfg(feature = "replay")]
        {
            held.baseline_crc = None;
        }
        Ok(())
    }

    /// The verdict on a cycle in which `stream` received no frame, at `now_ms`:
    /// [`Status::NoNewData`], its timeout and silence judged as
    /// [`Judge::poll`] judges them. It moves nothing: no baseline, no instant,
    /// no slot. Under sender keying `stream` is a slot, `0..streams()`.
    ///
    /// Fails for a stream the receiver does not have.
    pub fn no_data(&self, stream: usize, now_ms: u64) -> Result<Verdict, ReceiveError> {
        let Some(held) = self.streams.get(stream) else {
            return Err(ReceiveError::NoSuchStream {
                stream,
                streams: self.streams.len(),
            });
        };
        let judgment = held.judge.poll(now_ms);
        Ok(Verdict {
            status: Status::NoNewData,
            failed: 0,
            unslotted: None,
            stream: Some(stream),
            counter: None,
            step: None,
            kind: None,
            result: None,
            sender: None,
            timeout: judgment.timeout_error,
            silence_ms: judgment.silence_ms,
            payload_offset: 0,
            payload_bytes: 0,
        })
    }

    /// Judge `frame`, which arrived at `now_ms` on `stream`. Under sender
    /// keying the receiver chooses the stream, and `stream` must be 0.
    pub fn receive(
        &mut self,
        stream: usize,
        frame: &[u8],
        now_ms: u64,
    ) -> Result<Verdict, ReceiveError> {
        self.judge_frame(stream, &Expecting::MADE, frame, now_ms)
    }

    /// The judgment of [`Self::receive`] and, with `e2e-cell-expect`, of
    /// `Self::receive_expecting`, with the parts of the message cell `stated` puts in place of
    /// the receiver's expected values.
    // Out of line where two doors share it, so each holds no copy of it.
    #[cfg_attr(feature = "e2e-cell-expect", inline(never))]
    fn judge_frame(
        &mut self,
        stream: usize,
        stated: &Expecting,
        frame: &[u8],
        now_ms: u64,
    ) -> Result<Verdict, ReceiveError> {
        let addressable = if self.by_sender {
            1
        } else {
            self.streams.len()
        };
        if stream >= addressable {
            return Err(ReceiveError::NoSuchStream {
                stream,
                streams: addressable,
            });
        }
        let Ok(opened) = open_view(&self.profile, frame) else {
            return self.short(stream, frame.len(), now_ms);
        };
        let failed = self.integrity(&opened, stated);
        let intact = failed == 0;
        let counter = opened.counter(&self.profile);
        let (kind, result, sender) = self.cell_values(&opened);
        let mut verdict = Verdict {
            status: Status::Integrity,
            failed,
            unslotted: None,
            stream: None,
            counter: Some(counter),
            step: None,
            kind,
            result,
            sender,
            timeout: false,
            silence_ms: None,
            payload_offset: opened.payload_offset,
            payload_bytes: opened.payload_bytes,
        };
        let slot = if self.by_sender {
            match self.slot_for(sender, intact) {
                Ok(Some(slot)) => slot,
                Ok(None) => return Ok(verdict),
                Err(why) => {
                    self.count(why);
                    verdict.status = Status::Unslotted;
                    verdict.unslotted = Some(why);
                    return Ok(verdict);
                }
            }
        } else {
            stream
        };
        verdict.stream = Some(slot);
        let streams = self.streams.len();
        let Some(held) = self.streams.get_mut(slot) else {
            return Err(ReceiveError::NoSuchStream { stream, streams });
        };
        let judge = &mut held.judge;
        let before = judge.baseline();
        let first = before.is_none();
        if intact {
            verdict.step = judge.step_from_baseline(counter);
        }
        let judgment = judge
            .receive(intact, counter, now_ms)
            .map_err(ReceiveError::Counter)?;
        #[cfg(feature = "replay")]
        if intact && held.judge.baseline() != before {
            held.baseline_crc = Some(opened.crc_found);
        }
        verdict.timeout = judgment.timeout_error;
        verdict.silence_ms = judgment.silence_ms;
        verdict.status = self.status(intact, first, &judgment);
        Ok(verdict)
    }

    /// The verdict on a frame that ends before its header does. Under indexed keying it
    /// is judged in its stream as a frame that is not intact, which moves
    /// nothing; under sender keying it names no sender and so no stream.
    fn short(&mut self, stream: usize, len: usize, now_ms: u64) -> Result<Verdict, ReceiveError> {
        // Every bound is at least the header's end, so a frame short of it is below any floor.
        let size = if self.profile.frame().admits(len) {
            0
        } else {
            FAILED_SIZE
        };
        let mut verdict = Verdict {
            status: Status::Integrity,
            failed: FAILED_SHORT | size,
            unslotted: None,
            stream: None,
            counter: None,
            step: None,
            kind: None,
            result: None,
            sender: None,
            timeout: false,
            silence_ms: None,
            payload_offset: len,
            payload_bytes: 0,
        };
        if !self.by_sender {
            let streams = self.streams.len();
            let Some(held) = self.streams.get_mut(stream) else {
                return Err(ReceiveError::NoSuchStream { stream, streams });
            };
            let judgment = held
                .judge
                .receive(false, 0, now_ms)
                .map_err(ReceiveError::Counter)?;
            verdict.stream = Some(stream);
            verdict.timeout = judgment.timeout_error;
            verdict.silence_ms = judgment.silence_ms;
        }
        Ok(verdict)
    }

    /// The `FAILED_*` bits of an opened frame, the parts of the message cell `stated` gives
    /// expected in place of the receiver's own.
    fn integrity(&self, opened: &OpenedView<'_>, stated: &Expecting) -> u8 {
        let rules = self.profile.rules();
        let mut failed = 0;
        if !opened.crc_ok {
            failed |= FAILED_CRC;
        }
        if let Some(ident) = self.expected_ident {
            if opened.value(&self.profile, ident.field) & ident.mask != ident.value {
                failed |= FAILED_IDENT;
            }
        }
        if self
            .expected_fields
            .iter()
            .enumerate()
            .any(|(entry, judged)| {
                opened.value(&self.profile, judged.field) & judged.mask
                    != stated.want(entry, judged.value)
            })
        {
            failed |= FAILED_FIELD;
        }
        if !self.profile.frame().admits(opened.frame_bytes()) {
            failed |= FAILED_SIZE;
        }
        if rules.length && !opened.length_matches_frame {
            failed |= FAILED_LENGTH;
        }
        failed
    }

    /// The kind, result and sender of the frame's message cell.
    fn cell_values(&self, opened: &OpenedView<'_>) -> (Option<u64>, Option<u64>, Option<u64>) {
        let Some(cell) = self.profile.cell() else {
            return (None, None, None);
        };
        // The field is read once and each part cut from it, not read again for each part.
        let field = self.profile.fields().get(cell.field);
        let logical = opened.value(&self.profile, cell.field);
        let read = |at: Option<usize>| {
            at.map(|at| {
                field
                    .and_then(|field| field.parts.get(at))
                    .map_or(0, |part| (logical >> part.lsb) & part.max_value())
            })
        };
        (read(cell.kind), read(cell.result), read(cell.sender))
    }

    /// The slot a frame of `sender` is judged in: the one that holds it, or a
    /// free one taken in arrival order by an intact frame. `Ok(None)` for a
    /// frame that is not intact and whose sender holds no slot.
    fn slot_for(&mut self, sender: Option<u64>, intact: bool) -> Result<Option<usize>, Unslotted> {
        // Sender keying was refused at `new` for a cell with no sender part,
        // so an opened frame always carries one here.
        let Some(sender) = sender else {
            return Ok(None);
        };
        if let Some(slot) = self.streams.iter().position(|s| s.sender == Some(sender)) {
            return Ok(Some(slot));
        }
        if !intact {
            return Ok(None);
        }
        if self.bound {
            return Err(Unslotted::NotListed);
        }
        match self.streams.iter().position(|s| s.sender.is_none()) {
            Some(slot) => {
                self.streams[slot].sender = Some(sender);
                Ok(Some(slot))
            }
            None => Err(Unslotted::Full),
        }
    }

    fn count(&mut self, why: Unslotted) {
        let counter = match why {
            Unslotted::NotListed => &mut self.counts.not_listed,
            Unslotted::Full => &mut self.counts.full,
        };
        *counter = counter.saturating_add(1);
    }

    fn status(&self, intact: bool, first: bool, judgment: &Judgment) -> Status {
        if !intact {
            return Status::Integrity;
        }
        // A counter that is not judged has no baseline to report: every intact frame is fine.
        if first && self.profile.counter().judged {
            return Status::First;
        }
        let joined = self.profile.rules().counter_errors == CounterErrors::Joined;
        match judgment.counter_reason {
            CounterReason::None => Status::Ok,
            _ if joined => Status::CounterError,
            CounterReason::Repeat => Status::Repeated,
            CounterReason::OutOfRange => Status::OutOfRange,
        }
    }
}

/// The bits of `judged`'s field a frame must carry under `expected` ([`Values::expected`]).
fn expected_bits(
    profile: &Profile,
    judged: &ExpectedField,
    expected: &Values,
) -> Result<ExpectedBits, NewError> {
    let bits = expected.expected(profile, judged);
    let (mask, value) = bits.map_err(|refused| NewError::Expected(refused.into()))?;
    Ok(ExpectedBits {
        field: judged.field,
        mask,
        value,
    })
}
