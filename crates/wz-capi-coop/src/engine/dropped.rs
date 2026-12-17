// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the library's log says of the messages of a peer the session dropped and went on
//! (`wz_session_core::dropped`): the drop, the link or the group it came by, and how many of its
//! kind came by it since it came up. Read and written under the session's lock, where the count
//! lies in the face's row, so a link that is lost starts its next count anew. A build whose log is
//! not compiled in asks none of it (`DroppedLog::WRITES`).

use super::*;
use wz_session_core::dropped::Dropped;
#[cfg(wz_group_senders)]
use wz_session_core::multicast_peer_lost::MulticastPeerId;

/// A zid as zenoh prints it.
fn zid(bytes: &[u8]) -> u128 {
    u128::from_le_bytes(wz_session_core::zid_hex::zid_to_le_array(bytes))
}

/// Say in the log that the session dropped `what`, which the peer of face `face` sent, or
/// `sender`, a member of the group the face is of: at the first such message and at each doubling
/// of their count (`DroppedLog::count`). The count of a group is its members' together. Nothing for
/// a face the table no longer holds.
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
    #[cfg(wz_group_senders)] sender: Option<MulticastPeerId>,
    what: Dropped,
) {
    // A message whose id names no kind is told as an error, every other drop as a warning.
    let error = what.is_error();
    let at = face.at();
    let Some(so_far) = core
        .faces
        .get_mut(at)
        .filter(|place| place.row.id == face.id())
        .and_then(|place| place.row.dropped.count(&what))
    else {
        return;
    };
    #[cfg(feature = "group")]
    if core.faces.kind(at) == Some(FaceKind::Group) {
        let plan = group::group_row(at).and_then(|row| core.engine.groups.plan(row));
        let endpoint = plan.map_or("", |plan| plan.locator().endpoint());
        #[cfg(wz_group_senders)]
        if let Some(member) = sender {
            wz_session_core::diag_error_or_warn!(
                error,
                "group {endpoint}, member {:x}: {what}; {so_far} so far",
                zid(member.as_slice())
            );
            return;
        }
        wz_session_core::diag_error_or_warn!(error, "group {endpoint}: {what}; {so_far} so far");
        return;
    }
    let Some(place) = core.faces.place(at) else {
        return;
    };
    let facts = place.face.up.facts.get();
    // Named by its peer's locator where the build keeps the link's row, as the link's end is told.
    #[cfg(feature = "connectivity")]
    if let Some(row) = facts.and_then(|facts| facts.row.as_ref()) {
        wz_session_core::diag_error_or_warn!(
            error,
            "link to {}: {what}; {so_far} so far",
            row.dst_locator(&place.up.names)
        );
        return;
    }
    match facts.and_then(|facts| facts.peer) {
        Some(peer) => {
            wz_session_core::diag_error_or_warn!(
                error,
                "link to node {:x}: {what}; {so_far} so far",
                zid(&peer)
            )
        }
        None => wz_session_core::diag_error_or_warn!(error, "a link: {what}; {so_far} so far"),
    }
}

/// [`tell`] of `record`, a Response or a ResponseFinal of face `face`, where no query of the
/// session waits for an answer to its request from that face: the gets' rows are then asked in
/// vain, and drop it. Asked before the record is handed to them, so one whose key does not resolve
/// is told of too. Nothing in a build that writes no log.
#[cfg(feature = "query")]
#[inline(always)]
pub(super) fn tell_unasked<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &mut EngineState<L, C, Abi>,
    face: HeldFace,
    #[cfg(wz_group_senders)] sender: Option<MulticastPeerId>,
    record: &wz_session_core::driver_loop::InPlaceRecord<'_, '_>,
) {
    if !wz_session_core::dropped::DroppedLog::WRITES {
        return;
    }
    let (request, what) = if let Some(end) = record.response_final() {
        (end.request_id, Dropped::RepliesEnd(end.request_id))
    } else if let Some(reply) = record.response() {
        (reply.request_id, Dropped::Reply(reply.request_id))
    } else {
        return;
    };
    if !core.app.tables.awaits_answer(request, face.at()) {
        tell(
            core,
            face,
            #[cfg(wz_group_senders)]
            sender,
            what,
        );
    }
}
