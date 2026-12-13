// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How a node conducts the transfers of its protocol, and whether it can: the options an endpoint
//! is made with, judged once against the protocol's plan before any endpoint is made. The endpoint
//! that runs by them, per message and per piece, is `wz-app-frame`'s (`transfer_endpoint`), which
//! re-exports these items.

use core::num::NonZeroUsize;

use crate::layout_table::written_max;
use crate::transfer_plan::{role_cell, Class, ClassPlan, PieceSize, Role, TransferPlan};

/// How an endpoint conducts its transfers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// The number this node is known by, as the `sender` and the `receiver` of a transfer.
    pub me: u64,
    /// The id its transfers have, its counting bits apart.
    pub id: u64,
    /// The count of its first transfer's id.
    pub first: u64,
    /// Whether `first` goes on from the ids an endpoint this node had before sent under, so that
    /// no word on a transfer of that one is taken for one of this one's: it sends at once. Where
    /// not, it puts nothing of what it sends for three times the lease since it is first told the
    /// time (its quiet time), by when every word on the former endpoint's transfers has come or
    /// never will.
    pub continues: bool,
    /// The most bytes of a message one piece carries. A sender offers it and cuts its pieces as long
    /// as the least its receivers answered; a receiver answers the smaller of it and what was
    /// offered, and takes no longer piece. 0: the most a piece can carry, which a sample of
    /// `put_bytes` and the protocol's own fields bound. More than that, or other than the size a
    /// protocol states, is refused.
    pub piece_bytes: usize,
    /// The most bytes one sample it puts may have, as the session that carries them takes them. 0:
    /// the session states no bound.
    pub put_bytes: usize,
    /// How long a receiver of a message sent may go with none of its puts taken by the session
    /// before it is given up, the other receivers going on. At least 1.
    pub stall_ms: u64,
    /// How long a receiver's answer to an offer is awaited, in milliseconds.
    pub answer_ms: u64,
    /// How often an offer is made in all before its receiver is given up.
    pub offers: u32,
    /// How often a busy receiver is asked again in one transfer.
    pub busy_retries: u32,
    /// The least time before a busy receiver is asked again, whatever it says.
    pub retry_min_ms: u64,
    /// The most time before a busy receiver is asked again, whatever it says.
    pub retry_max_ms: u64,
    /// How long a receiver's word on the end of a transfer is awaited.
    pub end_ms: u64,
    /// How often a receiver is asked for it in all: `end_ms` times `ends` is at most `lease_ms`
    /// where that is not 0, so a sender asks no longer than a receiver remembers.
    pub ends: u32,
    /// How long a transfer may be silent where its sender states no time; 0 for ever. It is what
    /// a message of the transfer is taken to arrive within, or never.
    pub lease_ms: u64,
    /// How long a place still names a transfer that is over, at least: it does for twice the
    /// transfer's lease since the last message of it heard, where that is longer.
    pub linger_ms: u64,
    /// Whether the program judges each transfer offered that there is room for: it is told
    /// `Event::Offered` and answers with `Endpoint::admit`. `false`: every one is taken.
    pub decides: bool,
    /// How long the program has to judge a transfer offered, when it judges them, before the
    /// sender is told the receiver is busy. At least 1 then.
    pub decide_ms: u64,
    /// Whether the program judges each message received whole before its sender is told it is
    /// there: it is told `Event::Received` that asks, and answers with `Endpoint::judge`.
    /// `false`: every message whole is kept.
    pub judges: bool,
    /// How long the program has to judge a message, when it judges them, before the message is
    /// given up and its sender told the reason `lease`. At least 1 then.
    pub judge_ms: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            me: 0,
            id: 0,
            first: 1,
            continues: false,
            piece_bytes: 0,
            put_bytes: 1400,
            stall_ms: 500,
            answer_ms: 1000,
            offers: 3,
            busy_retries: 3,
            retry_min_ms: 100,
            retry_max_ms: 1000,
            end_ms: 1000,
            ends: 3,
            lease_ms: 5000,
            linger_ms: 5000,
            decides: false,
            decide_ms: 500,
            judges: false,
            judge_ms: 500,
        }
    }
}

/// Why no endpoint is made of a plan and a storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewRefused {
    /// The plan has no piece.
    NoPiece,
    /// Nothing says how many bytes of a message a piece carries.
    NoPieceBytes,
    /// The options' `piece_bytes` is more than a piece can carry, or other than the size the
    /// protocol states.
    PieceBytes,
    /// A message of the protocol, or a piece's header, does not fit a sample of `put_bytes`.
    PutBytes,
    /// The options' `stall_ms` is 0.
    StallMs,
    /// The options' `decide_ms` is 0 where the program judges what is offered.
    DecideMs,
    /// The options' `judge_ms` is 0 where the program judges what is received.
    JudgeMs,
    /// The options ask the end of a transfer for longer than its lease: `end_ms` times `ends`
    /// past a `lease_ms` that is not 0.
    EndsPastLease,
    /// The program is given longer than the lease to judge: a `decide_ms` or a `judge_ms` it
    /// judges by past a `lease_ms` that is not 0.
    JudgingPastLease,
}

/// What the judging of the options settles for the endpoint's whole life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fit {
    /// The most bytes of a message a piece carries; `usize::MAX` when nothing bounds it.
    pub piece_bytes: NonZeroUsize,
    /// How many bytes a sample the endpoint puts has at most.
    pub sample_bytes: usize,
}

/// Judge `options` against `plan`'s protocol, for an endpoint that `sends` messages or only
/// receives them.
// Out of line: its one caller is the door that makes an endpoint, built for speed.
#[inline(never)]
pub fn fit(plan: &TransferPlan<'_>, options: &Options, sends: bool) -> Result<Fit, NewRefused> {
    let piece = plan.class(Class::Piece).ok_or(NewRefused::NoPiece)?;
    let piece_bytes = piece_bytes(plan, piece, options)?;
    if options.stall_ms == 0 {
        return Err(NewRefused::StallMs);
    }
    if options.decides && options.decide_ms == 0 {
        return Err(NewRefused::DecideMs);
    }
    if options.judges && options.judge_ms == 0 {
        return Err(NewRefused::JudgeMs);
    }
    let asks_ms = options.end_ms.saturating_mul(u64::from(options.ends));
    if options.lease_ms != 0 && asks_ms > options.lease_ms {
        return Err(NewRefused::EndsPastLease);
    }
    // A word held back for the program goes out within the lease, as the quiet time counts.
    let past = |judges: bool, ms: u64| judges && ms > options.lease_ms;
    if options.lease_ms != 0
        && (past(options.decides, options.decide_ms) || past(options.judges, options.judge_ms))
    {
        return Err(NewRefused::JudgingPastLease);
    }
    if sends && piece_bytes.get() == usize::MAX {
        return Err(NewRefused::NoPieceBytes);
    }
    Ok(Fit {
        piece_bytes,
        sample_bytes: sample_bytes(plan, sends.then_some(piece_bytes)),
    })
}

/// How many bytes a sample has at most of an endpoint whose pieces carry `sent` bytes, or that
/// sends nothing and so puts no piece.
fn sample_bytes(plan: &TransferPlan<'_>, sent: Option<NonZeroUsize>) -> usize {
    let mut most = 0;
    for (class, row) in Class::ALL.into_iter().zip(&plan.classes) {
        let chunk = match (class, sent) {
            (Class::Piece, None) => continue,
            (Class::Piece, Some(sent)) => sent.get(),
            _ => 0,
        };
        if let Some(row) = row {
            most = most.max(written_max(row.layout).saturating_add(chunk));
        }
    }
    most
}

/// The most bytes of a message one piece of `plan`'s protocol carries, `piece` its row, as
/// `options` asks; `usize::MAX` when nothing bounds it. A piece that carries no byte is refused
/// here, so every count of pieces after it divides by a size that is not zero.
fn piece_bytes(
    plan: &TransferPlan<'_>,
    piece: &ClassPlan<'_>,
    options: &Options,
) -> Result<NonZeroUsize, NewRefused> {
    piece_bytes_asked(plan, piece, options)
        .and_then(|bytes| NonZeroUsize::new(bytes).ok_or(NewRefused::PieceBytes))
}

/// [`piece_bytes`], before a size of no bytes is refused.
fn piece_bytes_asked(
    plan: &TransferPlan<'_>,
    piece: &ClassPlan<'_>,
    options: &Options,
) -> Result<usize, NewRefused> {
    // Every sample is one put: a message said whole, or a piece's header and its chunk.
    let header = written_max(piece.layout);
    let said = |class: Class| plan.class(class).map_or(0, |row| written_max(row.layout));
    let mut others = Class::ALL
        .into_iter()
        .filter(|class| *class != Class::Piece);
    let room = match options.put_bytes {
        0 => usize::MAX,
        put if header < put && others.all(|class| said(class) <= put) => put - header,
        _ => return Err(NewRefused::PutBytes),
    };
    // A piece is no longer than its chunk's length can say, nor than an offer or an answer can.
    let cell = |class: Class, role: Role| {
        let row = plan.class(class).map(|row| row.roles);
        let cell = row.and_then(|roles| role_cell(roles, role));
        usize::try_from(cell.map_or(u64::MAX, |cell| cell.max_value())).unwrap_or(usize::MAX)
    };
    let most = room
        .min(cell(Class::Piece, Role::ChunkBytes))
        .min(cell(Class::Offer, Role::PieceBytes))
        .min(cell(Class::Answer, Role::PieceBytes));
    match (plan.piece_size, options.piece_bytes) {
        (Some(PieceSize::Bytes(stated)), asked) => {
            let stated = usize::try_from(stated.get()).unwrap_or(usize::MAX);
            match stated <= most && (asked == 0 || asked == stated) {
                true => Ok(stated),
                false => Err(NewRefused::PieceBytes),
            }
        }
        (_, 0) => Ok(most),
        (_, asked) if asked <= most => Ok(asked),
        _ => Err(NewRefused::PieceBytes),
    }
}
