// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session of one face and one thread tells its peer of its declarations
//! (`wz_told_at_once`): each change as it is made, and the rows that stand as the link comes up.
//!
//! Such a session keeps nothing of what its peer was told. One thread makes every change, so
//! nothing stands behind a change that waits for its link's room: a change is sent where it is
//! made and waits there, as zenoh-pico's send waits in its socket's write, and a link that makes no
//! room within the wait of a message that may not be dropped ends. So the peer of a link that
//! stands was told every row the tables hold that it did not refuse, but for those the replay of
//! that link has not reached ([`Replay::reaches`]), and a link that comes up is told them all.
//!
//! The session's reader, and a callback on it, would wait for the read that makes the room: a
//! change of the declarations it makes that the link has no room for ends the link at once
//! instead ([`LinkCauseKind::Resync`]), and the replay of the link dialled next tells the peer
//! what stands then, so the peer, which forgot every declaration of the link that ended, holds
//! them again: a change is kept nowhere but in the tables.

use core::cell::Cell;
use core::ops::Range;

use wz_capi_port::EngineCallbacks;
use wz_runtime_coop::faces::{FacePlaces, FaceRecord, FaceWire};
use wz_runtime_coop::session_drive::{LinkWaits, WaitOn, LOOK_US};
use wz_runtime_coop::ClockSource;
use wz_session_core::link::{LinkCause, LinkCauseKind};
use wz_session_core::link_restriction::RowLinks;
use wz_session_core::session_tables::DeclaredRow;
#[cfg(feature = "liveliness")]
use wz_session_core::session_tables::DeclaredTable;
#[cfg(feature = "liveliness")]
use wz_session_core::WhatAmI;

use super::super::{
    blocking_wait_us, link_sets, sleep_us, tables, CoopLinks, CoopTables, EngineState,
    LinkSessionOf, LinkTxOf, SinkOf, Timing,
};
use super::{Delta, Legs, OwedSend, SendTo, TurnEnd};

/// The place of the one face in the face table.
const FACE: usize = 0;

/// What the link made of a change.
enum Sent {
    /// It took it, or the face has no link to take it, or the link was ended for it, for the
    /// replay of the next link to tell ([`resynced`]).
    Took,
    /// It refused it, or made no room for it within its wait.
    Refused,
    /// Its stream's sends had ended, which its receive ends the link by ([`super::ended_stream`]).
    SendsEnded,
}

/// How a walk of the rows that stand ended ([`tell_rows`]).
enum Walked {
    /// Every row of it was told.
    Whole,
    /// It told as many as it was given.
    Spent,
    /// The link refused the next one.
    Refused,
    /// The link's sends ended before the next one.
    SendsEnded,
}

/// What a wait for room on the face's link waits on, when its stack gives one.
fn room_of<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
) -> Option<WaitOn> {
    core.faces.place(FACE)?.face.link.wire()?.room_wait()
}

/// End the face's link, `wire`, for a change it has no room for where its sender may not wait for
/// it, the session's reader in its seat: whether it was ended. One thread calls the session, so a
/// reader in the seat is the sender, or the read whose callback it is, and would wait for the read
/// that makes the room. A turn of the link's replay, made on the reader too, waits instead: one
/// that ended its link would end each next one, each owing every row.
// Cold and out of line: a reader's change with no room is rare, and the send that meets it is the
// one that every change is sent by.
#[cold]
#[inline(never)]
fn resynced<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    wire: &LinkSessionOf<C, L>,
) -> bool {
    if !core.engine.seat.seated()
        || !core
            .faces
            .place(FACE)
            .is_some_and(|place| place.face.up.replay.finished())
    {
        return false;
    }
    wire.actions
        .note_end_cause(LinkCause::new(LinkCauseKind::Resync, 0));
    core.engine.transport.links.abort_link(&core.faces, FACE);
    true
}

/// Send `change` to the face's link through the hold `tx`, waiting for the link's room as a
/// message that may not be dropped does, with the hold kept: no one else is held up by it.
// Out of line: a row's declaration and a retraction are sent by this one body.
#[inline(never)]
fn send<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    tx: LinkTxOf<'_, C, L>,
    change: &Delta<'_>,
) -> Sent {
    let Some(wire) = tx.alone_wire() else {
        return Sent::Took;
    };
    let asked = OwedSend {
        delta: change,
        no_room: Cell::new(false),
        ended: Cell::new(false),
    };
    let mut due_us = None;
    loop {
        if SendTo::<C, SinkOf<L>>::send_to(&asked, &wire.actions) {
            return Sent::Took;
        }
        if !asked.no_room.get() {
            return if asked.ended.get() {
                Sent::SendsEnded
            } else {
                Sent::Refused
            };
        }
        if resynced(core, wire) {
            return Sent::Took;
        }
        let now_us = core.now_us();
        let config = &core.engine.config;
        let due_us = *due_us.get_or_insert_with(|| {
            #[cfg(feature = "link-settings")]
            if let Some(wait_us) = wire.actions.stated_send_wait_us() {
                return now_us.saturating_add(wait_us);
            }
            now_us.saturating_add(blocking_wait_us(
                config.tx_queue.wait_before_close_us,
                config.lease_ms,
            ))
        });
        let left_us = due_us.saturating_sub(now_us);
        if left_us == 0 {
            core.engine.transport.links.abort_link(&core.faces, FACE);
            return Sent::Refused;
        }
        // The send made after the wait writes what the link owes before it asks for room.
        match room_of(core) {
            Some(on) => {
                let _ = core.engine.rooms.waits().wait_room(on, left_us);
            }
            None => sleep_us(LOOK_US),
        }
        wire.actions.offer_kept();
    }
}

/// Tell the face's peer, through `tx`, the rows that stand at the places `rows` in the order of
/// the tables (`SessionTables::next_declared`), `most` of them at most, but no liveliness
/// subscriber's ask unless `asks`: how the walk ended, and the place it goes on from.
// Out of line: an operation's row and a link's replay are told by this one walk.
#[inline(never)]
fn tell_rows<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    tx: LinkTxOf<'_, C, L>,
    rows: Range<usize>,
    most: usize,
    asks: bool,
) -> (usize, Walked) {
    #[cfg(not(feature = "liveliness"))]
    let _ = asks;
    let Some(place) = core.faces.place(FACE) else {
        return (rows.end, Walked::Whole);
    };
    let link = link_sets::face_link(place.row);
    let mut from = rows.start;
    let mut left = most;
    loop {
        let mut past = from;
        // The walk writes each change here, where it is made, and the send reads it in place.
        let mut change: Option<Delta<'_>> = None;
        let next = tables(&core.app).next_declared(&mut past, link, |_, _| true, &mut change);
        let Some(row) = next.filter(|_| past <= rows.end) else {
            return (rows.end, Walked::Whole);
        };
        #[cfg(not(feature = "liveliness"))]
        let _ = row;
        #[cfg(feature = "liveliness")]
        let change = change
            .as_ref()
            .filter(|_| asks || row.table != DeclaredTable::LivelinessSubscribers);
        #[cfg(not(feature = "liveliness"))]
        let change = change.as_ref();
        if let Some(change) = change.filter(|change| !matches!(change, Delta::Unnamed)) {
            if left == 0 {
                return (from, Walked::Spent);
            }
            match send(core, tx, change) {
                Sent::Took => left = left.saturating_sub(1),
                Sent::Refused => return (from, Walked::Refused),
                Sent::SendsEnded => return (from, Walked::SendsEnded),
            }
        }
        from = past;
    }
}

/// Whether the face's peer is told a change of the row at place `at` as it is made: where its link
/// is up and the link's replay is past that place.
fn told_now<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    at: usize,
) -> bool {
    core.faces
        .place(FACE)
        .is_some_and(|place| place.face.up(place.row).is_some() && place.face.up.replay.reaches(at))
}

/// Tell the face's peer the declaration `row` names, as it is made: whether the link refused it.
pub(super) fn declared<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &EngineState<L, C, Abi>,
    row: DeclaredRow,
    tx: LinkTxOf<'_, C, L>,
) -> bool {
    let Some(at) = CoopTables::<Abi>::told_place(row).filter(|at| told_now(core, *at)) else {
        return false;
    };
    let (_, walked) = tell_rows(core, tx, at..at.saturating_add(1), usize::MAX, true);
    !matches!(walked, Walked::Whole)
}

/// Tell the face's peer `gone`, the retraction of the declaration `row` named, which went, where
/// `links`, the declaration's, admit the face.
// Out of line: each operation that takes a row out tells its retraction by this one body.
#[inline(never)]
pub(super) fn retracted<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &EngineState<L, C, Abi>,
    row: DeclaredRow,
    links: RowLinks,
    gone: &Delta<'_>,
    tx: LinkTxOf<'_, C, L>,
) {
    // `told_now`, and the face admitted, read off one look at the face's place.
    let told = core.faces.place(FACE).is_some_and(|place| {
        place.face.up(place.row).is_some()
            && CoopTables::<Abi>::told_place(row).is_some_and(|at| place.face.up.replay.reaches(at))
            && links.admits(link_sets::face_link(place.row))
    });
    if told {
        // The row went: a retraction the link refuses is told by none.
        let _ = send(core, tx, gone);
    }
}

/// One turn of the replay the face is owed (`Replays::transfer`), through `legs`: the rows that
/// stand from the place its last turn left.
pub(super) fn transfer<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &mut EngineState<L, C, Abi>,
    at: usize,
    now_ms: u64,
    legs: &Legs<'_, C, L, Abi>,
) -> TurnEnd {
    let pacing = core.replay_pacing;
    let Some(replay) = core.faces.face(at).map(|face| &face.up.replay) else {
        return TurnEnd::Kept;
    };
    let Some(most) = replay.budget(now_ms, pacing).filter(|_| !replay.finished()) else {
        return TurnEnd::Kept;
    };
    let from = replay.next;
    #[cfg(feature = "liveliness")]
    let asks = {
        let config = &core.engine.config;
        config
            .wire_dialect
            .asks_each_new_link(config.whatami == WhatAmI::Client)
    };
    #[cfg(not(feature = "liveliness"))]
    let asks = true;
    let (next, walked) = tell_rows(core, legs.tx, from..usize::MAX, most, asks);
    let Some(face) = core.engine.transport.links.face_mut(&mut core.faces, at) else {
        return TurnEnd::Kept;
    };
    let replay = &mut face.up.replay;
    replay.next = next;
    let told = next != from;
    match walked {
        Walked::Whole => replay.finish(&mut core.engine.replays_under_way),
        Walked::Spent => replay.goes_on(told, now_ms, pacing),
        // Its receive ends the link.
        Walked::SendsEnded => replay.discard(&mut core.engine.replays_under_way),
        Walked::Refused => {
            let end = replay.refused(told, now_ms, pacing, &mut core.engine.replays_under_way);
            if end == TurnEnd::EndsLink {
                core.engine.transport.links.abort_link(&core.faces, at);
            }
            return end;
        }
    }
    TurnEnd::Kept
}
