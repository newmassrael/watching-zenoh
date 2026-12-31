// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the library's log says of the messages of a peer the session dropped and went on
//! (`wz_session_core::dropped`): the drop, the link or the group it came by, and how many of its
//! kind came by it since it came up. Read and written under the session's lock, where the count
//! lies in the face's row, so a link that is lost starts its next count anew. The session's own count
//! of the messages it received and let go of (`SessionCounts::messages_dropped` and `unread_key_dropped`) is made in the same
//! place, whatever log is compiled in, and only grows. A build with neither asks none of it
//! ([`HEARD`]).

use super::*;
#[cfg(feature = "declare")]
use wz_session_core::declare::remote::DeclKind;
#[cfg(feature = "declare")]
use wz_session_core::driver_loop::LentDeclare;
use wz_session_core::dropped::{Dropped, DroppedLog};
#[cfg(wz_group_senders)]
use wz_session_core::session_zid::SessionZid;
use wz_session_core::text_out::hexadecimal;

/// A zid as zenoh prints it.
fn zid(bytes: &[u8]) -> u128 {
    u128::from_le_bytes(wz_session_core::zid_hex::zid_to_le_array(bytes))
}

/// Whether anything is told of a message dropped, the log or the session's own count: what a caller
/// asks before it looks for one.
pub(super) const HEARD: bool = DroppedLog::WRITES || COUNTED;

/// Whether the build counts the messages received and let go of ([`count`]).
pub(super) const COUNTED: bool = cfg!(any(feature = "session-counts", feature = "transport-stats"));

/// Count one message received and let go of (`EngineHalf::received_dropped`), saturating: the one
/// place each such message is counted, once, whatever let go of it. Nothing in a build that keeps
/// no such count.
#[inline(always)]
pub(super) fn count<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &mut EngineState<L, C, Abi>,
) {
    #[cfg(any(feature = "session-counts", feature = "transport-stats"))]
    {
        core.engine.received_dropped = core.engine.received_dropped.saturating_add(1);
    }
    #[cfg(not(any(feature = "session-counts", feature = "transport-stats")))]
    let _ = core;
}

/// The session dropped `what`, which the peer of face `face` sent, or `sender`, a member of the
/// group the face is of: counted where a message went with it ([`count`]), and told in the log
/// ([`log`]).
// Cold and out of line: no message a session takes comes here.
#[cold]
#[inline(never)]
pub(super) fn tell<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &mut EngineState<L, C, Abi>,
    face: HeldFace,
    #[cfg(wz_group_senders)] sender: Option<SessionZid>,
    what: Dropped,
) {
    if what.loses_a_message() {
        count(core);
    }
    if DroppedLog::WRITES {
        log(
            core,
            face,
            #[cfg(wz_group_senders)]
            sender,
            what,
        );
    }
}

/// Say in the log that the session dropped `what`, which the peer of face `face` sent, or
/// `sender`, a member of the group the face is of: at the first such message and at each doubling
/// of their count (`DroppedLog::count`). The count of a group is its members' together. Nothing for
/// a face the table no longer holds.
#[cold]
pub(super) fn log<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &mut EngineState<L, C, Abi>,
    face: HeldFace,
    #[cfg(wz_group_senders)] sender: Option<SessionZid>,
    what: Dropped,
) {
    // The Router a face's fragments rejoin in says the first message past its bound itself
    // (`ReassemblyDispatcher::capacity_refusals`).
    #[cfg(feature = "reassembly-router")]
    if what == Dropped::Overlong && core.engine.policy.reassembly_router() {
        return;
    }
    // A message whose id names no kind is told as an error, every other drop as a warning.
    let error = what.is_error();
    let at = face.at();
    let Some(so_far) = core
        .faces
        .get_mut(at)
        .filter(|place| place.id == face.id())
        .and_then(|place| place.row.dropped.count(&what))
    else {
        return;
    };
    // A zid in the digits the log's one hexadecimal writer gives, as `{:x}` prints it.
    let mut nibbles = [b'0'; 32];
    #[cfg(feature = "group")]
    if core.faces.kind(at) == Some(FaceKind::Group) {
        let plan =
            group::NthGroup::at_place(at).and_then(|nth| groups_of(&core.faces).plan(nth.row()));
        let endpoint = plan.map_or("", |plan| plan.locator().endpoint());
        #[cfg(wz_group_senders)]
        if let Some(member) = sender {
            let member = hexadecimal(zid(member.as_slice()), &mut nibbles);
            say(
                error,
                format_args!("group {endpoint}, member {member}"),
                what,
                so_far,
            );
            return;
        }
        say(error, format_args!("group {endpoint}"), what, so_far);
        return;
    }
    let Some(place) = core.faces.face(at) else {
        return;
    };
    let facts = place.facts.get();
    // Named by its peer's locator where the build keeps the link's row, as the link's end is told.
    #[cfg(feature = "connectivity")]
    if let Some(row) = facts.and_then(|facts| facts.row.as_ref()) {
        let locator = row.dst_locator(&place.up.names);
        say(error, format_args!("link to {locator}"), what, so_far);
        return;
    }
    match facts.and_then(|facts| facts.peer) {
        Some(peer) => {
            let node = hexadecimal(zid(&peer), &mut nibbles);
            say(error, format_args!("link to node {node}"), what, so_far);
        }
        // The text formatted, not a `&str` lent: a reference to one is a constant holding an address.
        None => say(error, format_args!("a link"), what, so_far),
    }
}

/// The one line of the log [`tell`] writes, `via` naming what the message came by: one body
/// whatever that was, so the formatting is linked once.
#[cold]
#[inline(never)]
fn say(error: bool, via: core::fmt::Arguments<'_>, what: Dropped, so_far: u32) {
    wz_session_core::diag_error_or_warn!(error, "{via}: {what}; {so_far} so far");
}

/// Say in the log what became of the link to the node `peer`.
#[cold]
#[inline(never)]
pub(super) fn tell_of_link_to(peer: &[u8], what: core::fmt::Arguments<'_>) {
    let mut nibbles = [b'0'; 32];
    let node = hexadecimal(zid(peer), &mut nibbles);
    wz_session_core::diag_warn!("link to node {node}: {what}");
}

/// Say in the log which nodes left owing an answer the gets of an owner's own that run out of their
/// time by `now_us` and wait on for no answer that came since, asked for replies on any key: an advanced subscriber's, of what the publishers
/// hold. A line for each face that owes one its Final, read before the get ends, as the subscriber is
/// told no more than that it did. A node behind a router is named by the router. A node that comes by
/// a new link after that is asked again (`SessionApi::node_after`), and the program is told of nothing
/// else that what one that stays silent holds may be missing.
#[cfg(all(feature = "advanced", feature = "query"))]
// Cold and out of line: only a get no node ended in its time comes here.
#[cold]
#[inline(never)]
pub(super) fn tell_unanswered<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &EngineState<L, C, Abi>,
    now_us: u64,
) {
    let Some(gets) = core.app.tables.kept_pending_gets() else {
        return;
    };
    let late = gets.iter().filter(|(_, row)| {
        row.fate() == GetFate::Standing
            && row.deadline() <= now_us
            && row.gate().is_none()
            && row.owner().is_some_and(|owner| !owner.is_querier())
            && core.app.tables.waits_on(row, now_us).is_none()
    });
    for (_, row) in late {
        let mut from = 0;
        while let Some(at) = row.owed().next_owed(from) {
            from = at.saturating_add(1);
            #[cfg(feature = "group")]
            if core.faces.kind(at) == Some(FaceKind::Group) {
                let plan = group::NthGroup::at_place(at)
                    .and_then(|nth| groups_of(&core.faces).plan(nth.row()));
                let endpoint = plan.map_or("", |plan| plan.locator().endpoint());
                say_unanswered(format_args!("a node of group {endpoint}"));
                continue;
            }
            // The session's own queryables have a place past the faces', and are no node's.
            let peer = (core.faces.face(at))
                .and_then(|place| place.facts.get())
                .and_then(|facts| facts.peer.as_ref());
            if let Some(peer) = peer {
                let mut nibbles = [b'0'; 32];
                let node = hexadecimal(zid(peer), &mut nibbles);
                say_unanswered(format_args!("node {node}"));
            }
        }
    }
}

/// The one line of the log [`tell_unanswered`] writes of `node`.
#[cfg(all(feature = "advanced", feature = "query"))]
#[cold]
#[inline(never)]
fn say_unanswered(node: core::fmt::Arguments<'_>) {
    wz_session_core::diag_warn!(
        "advanced subscriber: {node} was not done answering as its query timeout ran out: values it \
         holds may be missing"
    );
}

/// [`tell`] of `declare`, which the rows of face `face` refused.
#[cfg(feature = "declare")]
// Cold and out of line: no declaration the rows hold comes here.
#[cold]
#[inline(never)]
pub(super) fn tell_refused<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &mut EngineState<L, C, Abi>,
    face: HeldFace,
    #[cfg(wz_group_senders)] sender: Option<SessionZid>,
    declare: LentDeclare<'_, '_, '_>,
) {
    let what = match DeclKind::named_by(&declare.view().body) {
        Some(kind) => Dropped::Declaration(kind),
        // The one other declaration that is refused.
        None => Dropped::KeyId,
    };
    tell(
        core,
        face,
        #[cfg(wz_group_senders)]
        sender,
        what,
    );
}

/// [`tell`] of `record`, a Response or a ResponseFinal of face `face`, where no query of the
/// session waits for an answer to its request from that face: whether that is so, the gets' rows
/// then having nothing to do with it. Asked before the record is handed to them, so one whose key
/// does not resolve is told of too, once and as this. Nothing, and `false`, in a build that hears of
/// no drop ([`HEARD`]), where the rows drop it.
#[cfg(feature = "query")]
#[inline(always)]
pub(super) fn tell_unasked<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &mut EngineState<L, C, Abi>,
    face: HeldFace,
    #[cfg(wz_group_senders)] sender: Option<SessionZid>,
    #[cfg(feature = "group")] names: wz_session_core::wire_id::RequestNames,
    record: &wz_session_core::driver_loop::InPlaceRecord<'_, '_>,
) -> bool {
    if !HEARD {
        return false;
    }
    let (request, what) = if let Some(end) = record.response_final() {
        (end.request_id, Dropped::RepliesEnd(end.request_id))
    } else if let Some(request) = record.response_id() {
        (request, Dropped::Reply(request))
    } else {
        return false;
    };
    #[cfg(feature = "group")]
    let request = names.turned(request);
    let unasked = !core.app.tables.awaits_answer(request, face.at());
    if unasked {
        tell(
            core,
            face,
            #[cfg(wz_group_senders)]
            sender,
            what,
        );
    }
    unasked
}
