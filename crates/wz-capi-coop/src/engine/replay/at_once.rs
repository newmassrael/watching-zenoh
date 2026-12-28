// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session that keeps nothing of what its peers were told tells them of its declarations
//! (`wz_told_at_once`): each change as it is made, to each face whose link is up, and the rows
//! that stand as a link comes up.
//!
//! A change is sent where it is made and waits there for its link's room, as zenoh-pico's send
//! waits in its socket's write. One its link makes no room for within the wait of a message that
//! may not be dropped is not sent on that link, and the link stands, as zenoh-pico's declaration
//! whose send fails leaves its link to its lease (`vendor/zenoh-pico/src/net/primitives.c` @
//! `z_result_t _z_send_declare(`): a client's declaration is refused whole and taken back, as
//! zenoh-pico's is (`_z_unregister_subscription(_Z_RC_IN_VAL(zn), _Z_SUBSCRIBER_KIND_SUBSCRIBER, &sp_s);`),
//! and a peer's stands for its other faces, as zenoh-pico's send to its peers answers no peer's
//! failure. What a change given up on costs is the session's expiry policy's, as it is for every
//! message that may not be dropped. A link that comes up is told every row that stands.
//!
//! Every send of a session whose reader waits (`wz_in_place`) is made so, the reader's among them.
//! One whose reader waits for no room (`reader-never-waits`) is told at once where it has one face
//! and one thread, so nothing stands behind a change that waits, and its reader does not wait: a
//! change it makes, or a callback on it, would wait for the read that makes the room, so a
//! change of the declarations it makes that the link has no room for ends the link at once
//! instead ([`LinkCauseKind::Resync`]), and the replay of the link dialled next tells the peer
//! what stands then, so the peer, which forgot every declaration of the link that ended, holds
//! them again: a change is kept nowhere but in the tables.

use wz_capi_port::EngineCallbacks;
#[cfg(not(wz_in_place))]
use wz_runtime_coop::faces::FaceWire;
#[cfg(any(not(wz_in_place), feature = "declaration-refusal-excludes"))]
use wz_runtime_coop::faces::LinkWire;
use wz_runtime_coop::faces::{FacePlaces, PeerLink};
#[cfg(not(wz_in_place))]
use wz_runtime_coop::session_drive::WaitOn;
use wz_runtime_coop::ClockSource;
#[cfg(not(wz_in_place))]
use wz_session_core::link::{LinkCause, LinkCauseKind};
use wz_session_core::session_tables::told::{Telling, ToldOn};
use wz_session_core::session_tables::DeclaredRow;

use super::super::{tables, CoopLinks, CoopTables, EngineState};
#[cfg(not(wz_in_place))]
use super::super::{LinkSessionOf, Timing};
#[cfg(not(wz_in_place))]
use super::RoomAsk;
use super::{Delta, Legs, PushId, TurnEnd, Wrote};

/// What the link made of a change.
enum Sent {
    /// It took it, or the face has no link to take it, or the link was ended for it, for the
    /// replay of the next link to tell ([`resynced`]).
    Took,
    /// It is told nothing of it, and holds it as told ([`super::tells_nothing`]).
    Untold,
    /// It refused it, or made no room for it within its wait.
    Refused,
    /// Its stream's sends had ended, which its receive ends the link by ([`super::ended_stream`]).
    SendsEnded,
}

/// The stream of the face at `at` ended under a change: the face is told no other, and its
/// receive ends the link.
#[cold]
fn sends_ended<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    at: usize,
) -> Sent {
    if let Some(place) = core.faces.face(at) {
        place.replay.sends_ended();
    }
    Sent::SendsEnded
}

/// How a walk of the rows that stand ended ([`walk_rows`]).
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
    core.faces.face(at)?.link.wire()?.room_wait()
}

/// End the link of the face at `at`, `wire`, for a change it has no room for where its sender may
/// not wait for it, the session's reader in its seat (`seated`): whether it was ended. One thread calls the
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
    seated: bool,
) -> bool {
    if !seated
        || !core
            .faces
            .face(at)
            .is_some_and(|place| place.replay.finished())
    {
        return false;
    }
    wire.actions
        .note_end_cause(LinkCause::new(LinkCauseKind::Resync, 0));
    core.engine.transport.links.abort_link(&core.faces, at);
    true
}

/// Send `change`, or the end of its transfer where there is none, to the link of the face at `at`
/// through `legs`, which waits for the link's room in the send as a message that may not be dropped
/// does. An operation waited for it before its take (`Session::wait_links_room`), so this one waits
/// for a frame past the operation's first, and for a replay's, and sends nothing to a link that
/// wait was spent on. A link that took no change stands, as zenoh-pico's declaration whose send
/// fails leaves its link
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_send_declare(`): ending it would
/// end a link that carries every other send of the session for one change. What the change given
/// up on costs is the session's expiry policy's, settled where the wait was spent
/// (`room_waited`), as for every message that may not be dropped.
// Out of line: a row's declaration and a retraction are sent by this one body.
#[cfg(wz_in_place)]
#[inline(never)]
fn send<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    at: usize,
    legs: &Legs<'_, C, L, Abi>,
    change: Option<&Delta<'_>>,
    push_id: PushId,
) -> Sent {
    let Some(wire) = core
        .faces
        .face(at)
        .and_then(|place| super::super::FaceRec::up_wire(place))
    else {
        return Sent::Took;
    };
    #[cfg(all(feature = "push", wz_send_lock))]
    if legs.spent.has(at) {
        wz_session_core::diag_warn!(
            target: wz_session_core::diag::LINK_TARGET,
            "a change of the declarations met face {at}'s link with its wait spent: not sent"
        );
        return Sent::Refused;
    }
    let mut ended = false;
    let wrote = super::super::with_link(&wire, legs.tx, |actions| {
        super::send_change(change, push_id, None, &mut ended, actions)
    });
    match wrote {
        // A link lent to no send here has ended, and the next one is told what stands.
        None | Some(Wrote::Took) => Sent::Took,
        // The tables of a build that tells at once hold no key back, so no send answers `Held`.
        Some(Wrote::Untold | Wrote::Held) => Sent::Untold,
        Some(Wrote::NoRoom) => {
            wz_session_core::diag_warn!(
                target: wz_session_core::diag::LINK_TARGET,
                "a change of the declarations found no room on face {at}'s link: not sent"
            );
            Sent::Refused
        }
        Some(Wrote::Refused) if ended => sends_ended(core, at),
        Some(Wrote::Refused | Wrote::Apart) => Sent::Refused,
    }
}

/// Send `change`, or the end of its transfer where there is none, to the face's link through
/// `legs`, waiting for the link's room as a message that may not be dropped does, with the hold
/// kept: no one else is held up by it.
// Out of line: a row's declaration and a retraction are sent by this one body.
#[cfg(not(wz_in_place))]
#[inline(never)]
fn send<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    at: usize,
    legs: &Legs<'_, C, L, Abi>,
    change: Option<&Delta<'_>>,
    push_id: PushId,
) -> Sent {
    let Some(wire) = legs.tx.alone_wire() else {
        return Sent::Took;
    };
    let mut ended = false;
    let mut due_us = None;
    loop {
        // It asks for room once and waits for it here.
        let ask = Some(RoomAsk::Tries);
        match super::send_change(change, push_id, ask, &mut ended, &wire.actions) {
            Wrote::Took => return Sent::Took,
            // The tables of a build that tells at once hold no key back, so no send answers `Held`.
            Wrote::Untold | Wrote::Held => return Sent::Untold,
            Wrote::Refused if ended => return sends_ended(core, at),
            Wrote::Refused | Wrote::Apart => return Sent::Refused,
            Wrote::NoRoom => {}
        }
        if resynced(core, at, wire, legs.seated) {
            return Sent::Took;
        }
        let now_us = core.now_us();
        let due_us =
            *due_us.get_or_insert_with(|| now_us.saturating_add(wire.actions.blocking_wait_us()));
        let left_us = due_us.saturating_sub(now_us);
        // A link that made no room within the wait is told no change, and what the change given up
        // on costs is settled by the session's expiry policy, as in the form whose sends end in
        // their call (`room_waited`): the link stands, or the session closes.
        if left_us == 0 {
            let _ = wire.actions.settle_blocking_expiry();
            return Sent::Refused;
        }
        // The send made after the wait writes what the link owes before it asks for room.
        super::super::wait_owed(core.engine.rooms.waits(), room_of(core, at), left_us);
        wire.actions.offer_kept();
    }
}

/// Tell the peer of the face at `at`, through `legs`, the rows that stand from the place `from` on
/// in the order of the tables (`SessionTables::next_declared`), `most` of them at most, but none
/// its peer is not asked of (`Asks::asked`), each told again in the envelope `push_id` names,
/// as zenoh-pico's push to a new peer does: how the walk ended, the place it goes on from, and how
/// many changes the link took.
fn walk_rows<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &EngineState<L, C, Abi>,
    at: usize,
    legs: &Legs<'_, C, L, Abi>,
    mut from: usize,
    most: usize,
    push_id: PushId,
) -> (usize, Walked, usize) {
    let Some(place) = core.faces.face(at) else {
        return (usize::MAX, Walked::Whole, 0);
    };
    let told_face = super::super::FaceRec::told_face(place);
    let mut left = most;
    loop {
        let mut past = from;
        // The walk writes each change here, where it is made, and the send reads it in place.
        let mut change: Option<Delta<'_>> = None;
        let Some(row) = tables(&core.app).next_declared(
            &mut past,
            wz_session_core::session_tables::told::ToldPasses::EVERY,
            |on| told_face.hears(on),
            Telling::Again,
            |_, _| true,
            &mut change,
        ) else {
            return (usize::MAX, Walked::Whole, most.saturating_sub(left));
        };
        let change = change
            .as_ref()
            .filter(|change| place.replay.asks().asked(row, change));
        if let Some(change) = change.filter(|change| !matches!(change, Delta::Unnamed)) {
            if left == 0 {
                return (from, Walked::Spent, most);
            }
            match send(core, at, legs, Some(change), push_id) {
                Sent::Took => left = left.saturating_sub(1),
                Sent::Untold => {}
                Sent::Refused => return (from, Walked::Refused, most.saturating_sub(left)),
                Sent::SendsEnded => return (from, Walked::SendsEnded, most.saturating_sub(left)),
            }
        }
        from = past;
    }
}

/// Tell the faces' peers `change`, the declaration of `row` as it is made or the retraction of the
/// one that went, where the declaration, told on `on`, is told to the face, its link is up and in the view
/// ([`super::Replay::admits_changes`]) and the link's replay is past the row's place: whether a
/// link refused it.
// Out of line: each declaration and each retraction is told by this one body.
#[inline(never)]
pub(super) fn tell<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &EngineState<L, C, Abi>,
    row: DeclaredRow,
    on: ToldOn,
    change: &Delta<'_>,
    legs: &Legs<'_, C, L, Abi>,
) -> bool {
    let Some(told_at) = CoopTables::<Abi>::told_place(row) else {
        return false;
    };
    if matches!(change, Delta::Unnamed) {
        return false;
    }
    #[cfg(feature = "group")]
    if !change.tells_links() {
        return false;
    }
    let mut refused = false;
    for at in 0..core.faces.places() {
        let told = core.faces.face(at).is_some_and(|place| {
            super::super::FaceRec::up(place).is_some()
                && place.replay.reaches(told_at)
                && place.replay.admits_changes()
                && super::super::FaceRec::told_face(place).hears(on)
                && place.replay.asks().asked(row, change)
        });
        if told {
            let sent = send(core, at, legs, Some(change), PushId::NONE);
            #[cfg(feature = "declaration-refusal-excludes")]
            if matches!(sent, Sent::Refused)
                // A client's one link refusing fails the declaration whole, which takes it back.
                && (change.is_retraction() || !super::fails_whole(true, core.engine.config.whatami))
            {
                if let Some(place) = core.faces.face(at) {
                    if let Some(wire) = place.link.wire() {
                        super::exclude_refusing(&place.replay, &wire);
                    }
                }
            }
            refused |= !matches!(sent, Sent::Took | Sent::Untold);
        }
    }
    refused
}

/// Tell each face whose link's replay has not reached the entity `row` names its declaration now,
/// after that of the key expression its key is named by, as a turn of the replay tells them
/// (`Replays::tell_ahead`). The replay keeps no place but its next, so its walk tells both again
/// where they stand, which a peer takes as the same declaration. An entity goes after its key
/// expression alone: where the link refused that one, both wait for the replay's turn.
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
    let tables = tables(&core.app);
    // A replay tells each row again, and so names it.
    let key = tables.key_told_by(row, Telling::Again);
    let changes = [key, Some(row)].map(|row| {
        let row = row?;
        let change = tables
            .declared_as::<Delta<'_>>(row, Telling::Again)
            .filter(|change| !matches!(change, Delta::Unnamed))?;
        let told_at = CoopTables::<Abi>::told_place(row)?;
        Some((row, told_at, tables.told_on(row)?, change))
    });
    for at in 0..core.faces.places() {
        for (row, told_at, on, change) in changes.iter().flatten() {
            let push_id = core
                .faces
                .face(at)
                .filter(|place| {
                    super::super::FaceRec::up(place).is_some()
                        && !place.replay.reaches(*told_at)
                        && place.replay.admits_changes()
                        && super::super::FaceRec::told_face(place).hears(*on)
                        && place.replay.asks().asked(*row, change)
                })
                .map(|place| place.replay.push_id());
            let Some(push_id) = push_id else {
                continue;
            };
            // The entity is named by a key expression its peer was not told.
            if !matches!(
                send(core, at, legs, Some(change), push_id),
                Sent::Took | Sent::Untold
            ) {
                break;
            }
        }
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
    let Some(replay) = core.faces.face(at).map(|face| &face.replay) else {
        return TurnEnd::Kept;
    };
    let Some(most) = replay.budget(now_ms, pacing).filter(|_| !replay.finished()) else {
        return TurnEnd::Kept;
    };
    let from = replay.next;
    let push_id = replay.push_id();
    let (next, walked, sent) = walk_rows(core, at, legs, from, most, push_id);
    let Some(face) = core.engine.transport.links.face_mut(&mut core.faces, at) else {
        return TurnEnd::Kept;
    };
    #[cfg(feature = "link-loss-detail")]
    face.facts.declare_to();
    let replay = &mut face.replay;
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
            replay.finish();
            // The end of the transfer, its `DeclareFinal` where the link is owed one.
            #[cfg(wz_initial_final)]
            if replay.take_end() {
                let _ = send(core, at, legs, None, push_id);
            }
        }
        Walked::Spent => replay.goes_on(told, now_ms, pacing),
        // Its receive ends the link.
        Walked::SendsEnded => {
            replay.discard();
            replay.sends_ended();
        }
        Walked::Refused => {
            let end = replay.refused(told, now_ms, pacing);
            #[cfg(feature = "declaration-refusal-excludes")]
            if let Some(wire) = face.link.wire() {
                super::exclude_refusing(&face.replay, &wire);
            }
            if end == TurnEnd::EndsLink {
                core.engine.transport.links.abort_link(&core.faces, at);
            }
            return end;
        }
    }
    TurnEnd::Kept
}
