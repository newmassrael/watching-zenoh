// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The node's event log, written and read from C (the event ring of the observation plane).
//!
//! An event is a level, a source and up to `EVENT_RECORD_ARGS` integers. It carries no text: the
//! format it is read with is a constant the reader holds, keyed by the source, so a record costs a
//! few words and nothing is formatted on the node. The log is one ring for the process, which the
//! process's instruments hold (`crate::instruments`): open once an ABI's first object opened them,
//! and every door is refused by name before that and after they are released
//! ([`LogRefusal::NotOpen`], [`LogRefusal::Released`]). What a full log gives up is the build's
//! `event-ring-full` policy.
//!
//! A reader keeps its own cursor, a sequence number, so any number of programs read the same log
//! and none of them takes an event from another. The cursor starts at 0: a log that has wrapped
//! tells the reader how many events it missed before it hands it the oldest one left. Under
//! `drop-newest` nothing is freed by reading; the program says how far it is done with
//! ([`release`]), and that is what makes room.

use crate::event_log::{library, process_clock, stamp_from, LogRead};
use crate::instruments::{with_log, Closed};
use wz_session_core::event_ring::Pushed;

/// Why a door of the log refused: its own, apart from the other instruments' `Refusal`, as the
/// log is the one instrument that lies in the block an ABI's first object opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogRefusal {
    /// A full log under `drop-newest` refused the event; it was counted.
    Full,
    /// No first object of an ABI has opened the process's instruments.
    NotOpen,
    /// The process's instruments were let go with the block they lay in, and no first object has
    /// opened them since.
    Released,
}

impl From<Closed> for LogRefusal {
    fn from(closed: Closed) -> Self {
        match closed {
            Closed::NotOpen => Self::NotOpen,
            Closed::Released => Self::Released,
        }
    }
}

/// The level of every event the library writes (a program's own levels are its own).
pub const LEVEL_LIBRARY: u8 = library::LIBRARY_LEVEL;
/// The first source number the library uses; a program's sources are below it.
pub const SOURCE_LIBRARY: u16 = library::LIBRARY_SOURCE_BASE;
/// A supervised checkpoint missed its deadline. One integer: the checkpoint's number.
pub const SOURCE_SUPERVISION_EXPIRED: u16 = library::SUPERVISION_EXPIRED;
/// A host's secure-channel listener ended a connection without a stream. Two integers: why
/// ([`TLS_DROP_STALLED`], [`TLS_DROP_NO_ROOM`] or [`TLS_DROP_OTHER`]) and the channel's own code.
pub const SOURCE_TLS_HANDSHAKE_DROPPED: u16 = library::TLS_HANDSHAKE_DROPPED;
/// Samples of a message whose payload is no instance of its instance key were dropped. Three
/// integers: why the one that carries the report was ([`INSTANCE_KEY_UNDECODABLE`],
/// [`INSTANCE_KEY_ABSENT`] or [`INSTANCE_KEY_NOT_LISTED`]), which key field, and how many were
/// dropped since the last report.
pub const SOURCE_INSTANCE_KEY_DROPPED: u16 = library::INSTANCE_KEY_DROPPED;
/// The payload is not a message of the schema.
pub const INSTANCE_KEY_UNDECODABLE: u64 = 0;
/// A key field that has presence is not in the payload.
pub const INSTANCE_KEY_ABSENT: u64 = 1;
/// A key value is in no list.
pub const INSTANCE_KEY_NOT_LISTED: u64 = 2;
/// A peer that stalled past the accept budget.
pub const TLS_DROP_STALLED: u64 = 0;
/// The arena or the key store had no room for the handshake.
pub const TLS_DROP_NO_ROOM: u64 = 1;
/// Any other failure of the handshake, or a peer the policy did not accept.
pub const TLS_DROP_OTHER: u64 = 2;

/// What a read found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Read {
    /// An event.
    Record {
        /// How serious it is, in the program's own scale.
        level: u8,
        /// How many integers the event carries; the ones written into the program's buffer are
        /// the smaller of this and the buffer's size.
        arg_count: u8,
        /// What said it, in the program's own numbering.
        source: u16,
        /// The event's number in the log.
        sequence: u64,
        /// When, as an NTP64 word, or `0` where the clock did not know the date.
        timestamp: u64,
    },
    /// Nothing newer than the cursor.
    Empty,
    /// Events were overwritten before they were read: how many.
    Lost {
        /// The number of events that are gone.
        missed: u64,
    },
}

/// Write an event: `args` is its integers, of which the log keeps as many as the build's
/// `EVENT_RECORD_ARGS`. The time is the clock's now: the clocks the program registered when
/// `clock-source` is on, the system clock otherwise. [`LogRefusal::Full`] when a full log under
/// `drop-newest` refused the event (it was counted); [`LogRefusal::NotOpen`] or
/// [`LogRefusal::Released`] when there is no log to write.
pub fn emit(level: u8, source: u16, args: &[u64]) -> Result<(), LogRefusal> {
    let timestamp = now();
    match with_log(|log| log.emit_at(level, source, timestamp, args))? {
        Pushed::Stored(_) => Ok(()),
        Pushed::Dropped => Err(LogRefusal::Full),
    }
}

/// Read the event at `*cursor`, or say there is none. `*cursor` is the number the program reads
/// next, 0 at the start; it moves past the event read, or past the events that were lost. The
/// event's integers go to `args`, as many as fit. [`LogRefusal::NotOpen`] or [`LogRefusal::Released`]
/// when there is no log to read, the cursor where it was.
pub fn read(cursor: &mut u64, args: &mut [u64]) -> Result<Read, LogRefusal> {
    let (read, next) = with_log(|log| {
        let mut reader = log.observer().reader_at(*cursor);
        (reader.poll(), reader.cursor())
    })?;
    if let Some(next) = next {
        *cursor = next;
    }
    Ok(match read {
        LogRead::Record(record) => {
            let written = usize::from(record.arg_count).min(args.len());
            for (slot, value) in args.iter_mut().zip(record.args.iter()).take(written) {
                *slot = *value;
            }
            Read::Record {
                level: record.level,
                arg_count: record.arg_count,
                source: record.source,
                sequence: record.sequence,
                timestamp: record.timestamp,
            }
        }
        LogRead::Empty => Read::Empty,
        LogRead::Lost { missed } => Read::Lost { missed },
    })
}

/// Say that every event before sequence number `upto` has been read and may be overwritten. Only
/// forward; a number past the last event frees what there is. Under `overwrite-oldest` nothing
/// waits for it, and it changes nothing a reader sees. [`LogRefusal::NotOpen`] or
/// [`LogRefusal::Released`] when there is no log.
pub fn release(upto: u64) -> Result<(), LogRefusal> {
    with_log(|log| log.release_to(upto)).map_err(LogRefusal::from)
}

/// How many events a full log refused under `drop-newest`. `0` under `overwrite-oldest`.
/// [`LogRefusal::NotOpen`] or [`LogRefusal::Released`] when there is no log, which is no count.
pub fn dropped() -> Result<u32, LogRefusal> {
    with_log(|log| log.dropped()).map_err(LogRefusal::from)
}

/// Write the event the library writes when a secure-channel listener ends a connection without a
/// stream: `why` is one of the `TLS_DROP_*` words and `code` the channel's own, `0` where it has
/// none. A full log under `drop-newest` refuses it and counts it, as for any event; with no log
/// open it is written nowhere.
pub fn emit_tls_handshake_dropped(why: u64, code: u32) {
    library_event(SOURCE_TLS_HANDSHAKE_DROPPED, &[why, u64::from(code)]);
}

/// Write the event the library writes when an instance key reports its drops: `why` is one of the
/// `INSTANCE_KEY_*` words, `field` the key field and `dropped` how many since the last report. A
/// full log under `drop-newest` refuses it and counts it, as for any event; with no log open it
/// is written nowhere.
pub fn emit_instance_key_dropped(why: u64, field: u64, dropped: u64) {
    library_event(SOURCE_INSTANCE_KEY_DROPPED, &[why, field, dropped]);
}

/// Write the event the library writes when a supervised checkpoint expires. A build without the
/// log has no such door, and the supervisor's caller writes nothing.
#[cfg(feature = "supervision")]
pub(crate) fn emit_supervision_expired(checkpoint: usize) {
    library_event(SOURCE_SUPERVISION_EXPIRED, &[checkpoint as u64]);
}

/// Write an event of the library's own, of `source`, at the clock's now. The library has no one
/// to tell of a refusal: a full log has counted it, and with no log open there is nowhere to
/// write it.
fn library_event(source: u16, args: &[u64]) {
    let timestamp = now();
    let _ = with_log(|log| log.emit_at(LEVEL_LIBRARY, source, timestamp, args));
}

/// The time an event of the doors carries, read before the log is entered: the clock may be a
/// program's, and a release of the instruments waits for every door that is in, so no program's
/// code runs while one is.
fn now() -> u64 {
    stamp_from(&process_clock())
}
