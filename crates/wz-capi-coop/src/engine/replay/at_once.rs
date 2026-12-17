// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session that keeps nothing of what its peers were told tells them of its declarations
//! (`wz_told_at_once`): each change as it is made, to each face whose link is up, and the rows
//! that stand as a link comes up.
//!
//! A change is sent where it is made and waits there for its link's room, as zenoh-pico's send
//! waits in its socket's write, and a link that makes no room within the wait of a message that may
//! not be dropped ends. So the peer of a link that stands was told every row the tables hold that
//! it did not refuse, but for those the replay of that link has not reached ([`Replay::reaches`]),
//! and a link that comes up is told them all.
//!
//! Every send of a session whose reader waits (`wz_in_place`) is made so, the reader's among them.
//! One whose reader waits for no room (`reader-never-waits`) is told at once where it has one face
//! and one thread, so nothing stands behind a change that waits, and its reader does not wait: a
//! change it makes, or a callback on it, would wait for the read that makes the room, so a
//! change of the declarations it makes that the link has no room for ends the link at once
//! instead ([`LinkCauseKind::Resync`]), and the replay of the link dialled next tells the peer
//! what stands then, so the peer, which forgot every declaration of the link that ended, holds
//! them again: a change is kept nowhere but in the tables.

use core::cell::Cell;
use core::ops::Range;

use wz_capi_port::EngineCallbacks;
#[cfg(not(wz_in_place))]
use wz_runtime_coop::faces::FaceWire;
use wz_runtime_coop::faces::{FacePlaces, FaceRecord};
#[cfg(not(wz_in_place))]
use wz_runtime_coop::session_drive::WaitOn;
use wz_runtime_coop::ClockSource;
#[cfg(not(wz_in_place))]
use wz_session_core::link::{LinkCause, LinkCauseKind};
use wz_session_core::link_restriction::RowLinks;
use wz_session_core::replay_pacing::ReplayPacing;
use wz_session_core::session_tables::told::Telling;
use wz_session_core::session_tables::DeclaredRow;

#[cfg(not(wz_in_place))]
use super::super::{blocking_wait_us, LinkSessionOf, SinkOf, Timing};
use super::super::{link_sets, tables, CoopLinks, CoopTables, EngineState};
#[cfg(not(wz_in_place))]
use super::SendTo;
use super::{Delta, Legs, OwedSend, PushId, TurnEnd};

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

/// What a wait for room on the link of the face at `at` waits on, when its stack gives one.
#[cfg(not(wz_in_place))]
fn room_of<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    at: usize,
) -> Option<WaitOn> {
    core.faces.place(at)?.face.link.wire()?.room_wait()
}

/// End the link of the face at `at`, `wire`, for a change it has no room for where its sender may
/// not wait for it, the session's reader in its seat: whether it was ended. One thread calls the
/// session, so a reader in the seat is the sender, or the read whose callback it is, and would wait
/// for the read that makes the room. A turn of the link's replay, made on the reader too, waits instead: one
/// that ended its link would end each next one, each owing every row.
// Cold and out of line: a reader's change with no room is rare, and the send that meets it is the
// one that every change is sent by.
#[cfg(not(wz_in_place))]
#[cold]
#[inline(never)]
fn resynced<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    at: usize,
    wire: &LinkSessionOf<C, L>,
) -> bool {
    if !core.engine.seat.seated()
        || !core
            .faces
            .place(at)
            .is_some_and(|place| place.face.up.replay.finished())
    {
        return false;
    }
    wire.actions
        .note_end_cause(LinkCause::new(LinkCauseKind::Resync, 0));
    core.engine.transport.links.abort_link(&core.faces, at);
    true
}

/// Send `change` to the link of the face at `at` through `legs`, which waits for the link's room
/// in the send as a message that may not be dropped does. An operation waited for it before its
/// take (`Session::wait_links_room`), so this one waits for a frame past the operation's first,
/// and for a replay's, and asks a link that wait was spent on once, as a send whose wait was
/// spent, which settles it by the session's expiry policy where it still finds no room. A link
/// that took no change ends whatever that policy, for its peer was not told what stands: the next
/// link is told it.
// Out of line: a row's declaration and a retraction are sent by this one body.
#[cfg(wz_in_place)]
#[inline(never)]
fn send<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    at: usize,
    legs: &Legs<'_, C, L, Abi>,
    change: &Delta<'_>,
    push_id: PushId,
) -> Sent {
    let Some(wire) = core
        .faces
        .place(at)
        .and_then(|place| place.face.up_wire(place.row))
    else {
        return Sent::Took;
    };
    // A link whose wait was spent before the take is settled by its send, once.
    #[cfg(all(feature = "push", wz_send_lock))]
    let ask = legs
        .spent
        .has(at)
        .then_some(wz_session_core::session_actions::RoomAsk::Spent);
    #[cfg(not(all(feature = "push", wz_send_lock)))]
    let ask = None;
    let asked = OwedSend {
        delta: change,
        push_id,
        ask,
        no_room: Cell::new(false),
        ended: Cell::new(false),
    };
    let took = super::super::send_through(&wire, legs.tx, &asked);
    if asked.no_room.get() {
        core.engine.transport.links.abort_link(&core.faces, at);
        return Sent::Refused;
    }
    // A link lent to no send here has ended, and the next one is told what stands.
    if took != Some(false) {
        Sent::Took
    } else if asked.ended.get() {
        Sent::SendsEnded
    } else {
        Sent::Refused
    }
}

/// Send `change` to the face's link through `legs`, waiting for the link's room as a
/// message that may not be dropped does, with the hold kept: no one else is held up by it.
// Out of line: a row's declaration and a retraction are sent by this one body.
#[cfg(not(wz_in_place))]
#[inline(never)]
fn send<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    at: usize,
    legs: &Legs<'_, C, L, Abi>,
    change: &Delta<'_>,
    push_id: PushId,
) -> Sent {
    let Some(wire) = legs.tx.alone_wire() else {
        return Sent::Took;
    };
    let asked = OwedSend {
        delta: change,
        push_id,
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
        if resynced(core, at, wire) {
            return Sent::Took;
        }
        let now_us = core.now_us();
        let config = &core.engine.config;
        let due_us = *due_us.get_or_insert_with(|| {
            #[cfg(feature = "link-times")]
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
            core.engine.transport.links.abort_link(&core.faces, at);
            return Sent::Refused;
        }
        // The send made after the wait writes what the link owes before it asks for room.
        super::super::wait_owed(core.engine.rooms.waits(), room_of(core, at), left_us);
        wire.actions.offer_kept();
    }
}

/// How a walk of the rows tells them ([`walk_rows`]): as a declaration is made, or in a turn of
/// the link's replay, which tells each row again, as zenoh-pico's push to a new peer does, in the
/// envelope of the push's interest id where the replay names one (`Replay::push_id`).
#[derive(Clone, Copy)]
enum Walk {
    AsMade,
    Replay(PushId),
}

impl Walk {
    fn telling(self) -> Telling {
        match self {
            Self::AsMade => Telling::AsMade,
            Self::Replay(_) => Telling::Again,
        }
    }

    fn push_id(self) -> PushId {
        match self {
            Self::AsMade => PushId::NONE,
            Self::Replay(push_id) => push_id,
        }
    }
}

/// Tell the peer of the face at `at`, through `legs`, the rows that stand at the places `rows` in
/// the order of the tables (`SessionTables::next_declared`), `most` of them at most, but none its
/// peer is not asked of (`Asks::asked`), each told as `walk` says: how the walk ended, the
/// place it goes on from, and how many changes the link took ([`tell_rows`] with the count).
#[inline(always)]
fn walk_rows<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    at: usize,
    legs: &Legs<'_, C, L, Abi>,
    rows: Range<usize>,
    most: usize,
    walk: Walk,
) -> (usize, Walked, usize) {
    let Some(place) = core.faces.place(at) else {
        return (rows.end, Walked::Whole, 0);
    };
    let link = link_sets::face_link(place.row);
    let mut from = rows.start;
    let mut left = most;
    loop {
        let mut past = from;
        // The walk writes each change here, where it is made, and the send reads it in place.
        let mut change: Option<Delta<'_>> = None;
        let next = tables(&core.app).next_declared(
            &mut past,
            link,
            walk.telling(),
            |_, _| true,
            &mut change,
        );
        let Some(row) = next.filter(|_| past <= rows.end) else {
            return (rows.end, Walked::Whole, most.saturating_sub(left));
        };
        let change = change
            .as_ref()
            .filter(|change| place.face.up.replay.asks().asked(row, change));
        if let Some(change) = change.filter(|change| !matches!(change, Delta::Unnamed)) {
            if left == 0 {
                return (from, Walked::Spent, most);
            }
            match send(core, at, legs, change, walk.push_id()) {
                Sent::Took => left = left.saturating_sub(1),
                Sent::Refused => return (from, Walked::Refused, most.saturating_sub(left)),
                Sent::SendsEnded => return (from, Walked::SendsEnded, most.saturating_sub(left)),
            }
        }
        from = past;
    }
}

/// [`walk_rows`] with no count: how the walk ended, and the place it goes on from.
// Out of line: an operation's row and a link's replay are told by this one walk. The count is
// dropped here, so a build in which no pace counts the end in a burst computes none.
#[inline(never)]
fn tell_rows<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    at: usize,
    legs: &Legs<'_, C, L, Abi>,
    rows: Range<usize>,
    most: usize,
    walk: Walk,
) -> (usize, Walked) {
    let (next, walked, _) = walk_rows(core, at, legs, rows, most, walk);
    (next, walked)
}

/// [`walk_rows`] of a link's replay, with its count: called only where the build sends the end
/// and a pace of it can count the end in its burst (`ReplayPacing::FINAL_IN_BURST_REACHABLE`), so
/// every other build holds the one walk out of line, [`tell_rows`].
#[inline(never)]
fn tell_rows_counted<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &EngineState<L, C, Abi>,
    at: usize,
    legs: &Legs<'_, C, L, Abi>,
    rows: Range<usize>,
    most: usize,
    walk: Walk,
) -> (usize, Walked, usize) {
    walk_rows(core, at, legs, rows, most, walk)
}

/// End the link of the face at `at`, which refused a change: its peer, which holds not what the
/// others do, leaves the view, and its return is a join whose transfer repairs what it missed.
#[cfg(feature = "declaration-refusal-excludes")]
fn excluded<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    at: usize,
) {
    core.engine.transport.links.abort_link(&core.faces, at);
}

/// Whether the peer of the face at `at` is told a change of the row at place `row` as it is made:
/// where its link's session stands and the link's replay is past that place. A session that ended
/// while its link is still held, as a client's closing one, takes no change, and refuses none.
fn told_now<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    at: usize,
    row: usize,
) -> bool {
    core.faces.place(at).is_some_and(|place| {
        place.face.facts(place.row).is_some() && place.face.up.replay.reaches(row)
    })
}

/// Tell the faces' peers the declaration `row` names, as it is made: whether a link refused it.
pub(super) fn declared<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &EngineState<L, C, Abi>,
    row: DeclaredRow,
    legs: &Legs<'_, C, L, Abi>,
) -> bool {
    let Some(row) = CoopTables::<Abi>::told_place(row) else {
        return false;
    };
    let mut refused = false;
    for at in 0..core.faces.places() {
        if told_now(core, at, row) {
            let rows = row..row.saturating_add(1);
            let (_, walked) = tell_rows(core, at, legs, rows, usize::MAX, Walk::AsMade);
            #[cfg(feature = "declaration-refusal-excludes")]
            if matches!(walked, Walked::Refused)
                // A client's one link refusing fails the declaration whole, which takes it back.
                && !super::fails_whole(true, core.engine.config.whatami)
            {
                excluded(core, at);
            }
            refused |= !matches!(walked, Walked::Whole);
        }
    }
    refused
}

/// Tell each face whose link's replay has not reached the entity `row` names its declaration now,
/// after that of the key expression its key is named by, as a turn of the replay tells them
/// (`Replays::tell_ahead`). The replay keeps no place but its next, so its walk tells both again
/// where they stand, which a peer takes as the same declaration; one the link refuses here is met
/// there.
#[cfg(feature = "replay-cache")]
pub(super) fn ahead<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &EngineState<L, C, Abi>,
    row: DeclaredRow,
    legs: &Legs<'_, C, L, Abi>,
) {
    // A replay's walk tells each row again ([`Walk::Replay`]), and so names it.
    let key = tables(&core.app).key_told_by(row, Telling::Again);
    for at in 0..core.faces.places() {
        for row in [key, Some(row)].into_iter().flatten() {
            let Some(first) = CoopTables::<Abi>::told_place(row) else {
                continue;
            };
            let walk = core.faces.place(at).and_then(|place| {
                let replay = &place.face.up.replay;
                let owed = place.face.up(place.row).is_some() && !replay.reaches(first);
                owed.then(|| Walk::Replay(replay.push_id()))
            });
            if let Some(walk) = walk {
                let rows = first..first.saturating_add(1);
                let _ = tell_rows(core, at, legs, rows, usize::MAX, true, walk);
            }
        }
    }
}

/// Tell the faces' peers `gone`, the retraction of the declaration `row` named, which went, where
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
    legs: &Legs<'_, C, L, Abi>,
) {
    let Some(told_at) = CoopTables::<Abi>::told_place(row) else {
        return;
    };
    for at in 0..core.faces.places() {
        // `told_now`, the face admitted and its peer asked, read off one look at the face's place.
        let told = core.faces.place(at).is_some_and(|place| {
            place.face.facts(place.row).is_some()
                && place.face.up.replay.reaches(told_at)
                && links.admits(link_sets::face_link(place.row))
                && place.face.up.replay.asks().asked(row, gone)
        });
        if told {
            // The row went: a retraction the link refuses is told by none.
            let _sent = send(core, at, legs, gone, PushId::NONE);
            #[cfg(feature = "declaration-refusal-excludes")]
            if matches!(_sent, Sent::Refused) {
                excluded(core, at);
            }
        }
    }
}

/// The face at `at` was told what its link took at `now_ms` and owes the rest: its replay given up,
/// and the link ended, once it moved not for `bound_ms` (`Replay::stalled`).
fn stalled<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &mut EngineState<L, C, Abi>,
    at: usize,
    now_ms: u64,
    bound_ms: u64,
) -> TurnEnd {
    let Some(face) = core.engine.transport.links.face_mut(&mut core.faces, at) else {
        return TurnEnd::Kept;
    };
    let end = face
        .up
        .replay
        .stalled(now_ms, bound_ms, &mut core.engine.replays_under_way);
    if end == TurnEnd::EndsLink {
        core.engine.transport.links.abort_link(&core.faces, at);
    }
    end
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
    let bound_ms = core.engine.give_up_ms();
    let Some(replay) = core.faces.face(at).map(|face| &face.up.replay) else {
        return TurnEnd::Kept;
    };
    let Some(most) = replay.budget(now_ms, pacing).filter(|_| !replay.finished()) else {
        // A paced turn not due tells nothing: a replay past its give-up ends here.
        return stalled(core, at, now_ms, bound_ms);
    };
    let from = replay.next;
    let walk = Walk::Replay(replay.push_id());
    let (next, walked, sent) = if cfg!(wz_initial_final) && ReplayPacing::FINAL_IN_BURST_REACHABLE {
        tell_rows_counted(core, at, legs, from..usize::MAX, most, walk)
    } else {
        let (next, walked) = tell_rows(core, at, legs, from..usize::MAX, most, walk);
        (next, walked, 0)
    };
    let Some(face) = core.engine.transport.links.face_mut(&mut core.faces, at) else {
        return TurnEnd::Kept;
    };
    #[cfg(feature = "link-loss-detail")]
    face.up.facts.declare_to();
    let replay = &mut face.up.replay;
    replay.next = next;
    let told = next != from;
    #[cfg(not(wz_initial_final))]
    let _ = sent;
    match walked {
        // The last declaration's turn spent the burst the end takes room in: the next sends it.
        #[cfg(wz_initial_final)]
        Walked::Whole if replay.end_waits_a_turn(sent, pacing) => {
            replay.goes_on(told, now_ms, pacing);
        }
        Walked::Whole => {
            replay.finish(&mut core.engine.replays_under_way);
            // The end of the transfer, its `DeclareFinal` where the link is owed one.
            #[cfg(wz_initial_final)]
            if let Some(end) = replay.take_end() {
                let _ = send(core, at, legs, &end, walk.push_id());
            }
        }
        Walked::Spent => {
            replay.goes_on(told, now_ms, pacing);
            return stalled(core, at, now_ms, bound_ms);
        }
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
